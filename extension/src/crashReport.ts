// Opt-in local crash file (PR12).
//
// Crash reporting is off by default (`rpt-studio.crashReporting`). When the
// user enables it, the host installs `uncaughtException` / `unhandledRejection`
// handlers that write one Markdown file under the extension storage folder.
// Nothing is ever sent: there is no telemetry, no upload and no network code
// here or in the runtime. Sharing the file is an explicit user action (attach
// it to an issue after reviewing it).
//
// The file carries the error message and stack (known paths scrubbed), the
// extension/VS Code/OS versions and the last structured log lines. It never
// carries the report, sample data, image bytes, loss payloads or credentials.
// Pure and `vscode`-free so `scripts/test-crashReport.mjs` can pin the policy.

import * as path from "node:path";
import { pathToFileURL } from "node:url";
import { redactForLog, redactSecrets } from "./redaction";

export const CRASH_REPORTING_SETTING = "rpt-studio.crashReporting";
/** The setting is opt-in: only an explicit `true` enables it. */
export const CRASH_REPORTING_DEFAULT = false;

export type CrashKind = "uncaughtException" | "unhandledRejection" | "command";

export interface CrashReportInput {
  /** ISO-8601 time the handler observed the failure. */
  at: string;
  kind: CrashKind;
  message: string;
  stack?: string;
  extension: { name: string; version: string };
  vscode: { version: string; language?: string };
  os: { platform: string; release: string; arch: string };
  /** The bounded, already-redacted host log ring buffer. */
  logLines?: string[];
  /** Absolute paths replaced with `<path>` (home, workspace root, install). */
  pathsToScrub?: string[];
  maxLogLines?: number;
}

/** The setting is opt-in: `undefined`, `false`, `"true"` and `1` stay off. */
export function crashReportEnabled(value: unknown): boolean {
  return value === true;
}

/** A stable, filesystem-safe file name for one crash observation. */
export function crashFileName(at: string): string {
  const stamp =
    at
      .replace(/[^0-9A-Za-z]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 64) || "unknown";
  return `rpt-studio-crash-${stamp}.md`;
}

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * Replaces the caller's private roots (home, workspace, install folder) in a
 * stack trace. Both native and `file://` forms are covered, case-insensitively
 * because the Windows filesystem is.
 */
export function scrubPaths(text: string, paths: string[] | undefined): string {
  if (!paths || paths.length === 0) {
    return text;
  }
  let result = text;
  for (const raw of paths) {
    if (!raw) {
      continue;
    }
    const variants = new Set<string>([
      raw,
      raw.replaceAll("\\", "/"),
      raw.replaceAll("/", "\\"),
    ]);
    try {
      const url = pathToFileURL(raw).href;
      variants.add(url);
      variants.add(decodeURI(url));
      variants.add(url.replace(/^file:\/\//, ""));
    } catch {
      // A non-absolute path cannot be turned into a file URL; the raw form
      // above is still replaced.
    }
    for (const variant of variants) {
      if (variant.length < 2) {
        continue;
      }
      result = result.replace(new RegExp(escapeRegExp(variant), "gi"), "<path>");
    }
  }
  return result;
}

function bounded(text: string | undefined, maxLength: number): string {
  // The message and stack keep their line breaks (a crash file is read, not
  // parsed); the caller already scrubbed the known private roots.
  if (text === undefined) {
    return "";
  }
  const redacted = redactSecrets(text);
  return redacted.length > maxLength ? `${redacted.slice(0, maxLength)}…` : redacted;
}

function line(value: string | undefined): string {
  return value === undefined ? "(not available)" : value;
}

/**
 * The local crash file. The header states the collection policy before the
 * error, so a reader can review the file without reading the code.
 */
export function crashReportText(input: CrashReportInput): string {
  const maxLogLines = Math.max(0, input.maxLogLines ?? 200);
  const scrub = (text: string | undefined): string =>
    scrubPaths(redactSecrets(text ?? ""), input.pathsToScrub);
  const message = bounded(scrub(input.message), 2000);
  const stack = bounded(scrub(input.stack), 8000);
  const logLines = (input.logLines ?? [])
    .slice(-maxLogLines)
    .map((entry) => redactForLog(scrubPaths(entry, input.pathsToScrub), 2000));

  const lines: string[] = [];
  lines.push("# rpt-studio local crash file");
  lines.push("");
  lines.push("Nothing in this file was sent anywhere. rpt-studio has no telemetry");
  lines.push("and no network code; sharing this file is an explicit user action.");
  lines.push("");
  lines.push("## What this file contains");
  lines.push("");
  lines.push("- the error message and stack, with known local paths replaced by `<path>`;");
  lines.push("- the extension, VS Code and OS versions;");
  lines.push(`- the last ${maxLogLines} structured log line(s), redacted.`);
  lines.push("");
  lines.push("## What this file does not contain");
  lines.push("");
  lines.push("- report contents, sample data, image bytes or loss payloads;");
  lines.push("- credentials or connection strings (replaced with `[REDACTED]`).");
  lines.push("");
  lines.push("Review the file before attaching it to an issue.");
  lines.push("");
  lines.push("## Crash");
  lines.push("");
  lines.push(`- Time: ${line(redactForLog(input.at, 64))}`);
  lines.push(`- Kind: ${line(input.kind)}`);
  lines.push(
    `- Extension: ${line(redactForLog(input.extension.name, 200))} ${line(
      redactForLog(input.extension.version, 64)
    )}`
  );
  lines.push(
    `- VS Code: ${line(redactForLog(input.vscode.version, 64))}${
      input.vscode.language ? ` (${redactForLog(input.vscode.language, 32)})` : ""
    }`
  );
  lines.push(
    `- OS: ${line(redactForLog(input.os.platform, 32))} ${line(
      redactForLog(input.os.release, 64)
    )} (${line(redactForLog(input.os.arch, 32))})`
  );
  lines.push("");
  lines.push("## Error");
  lines.push("");
  lines.push("```text");
  lines.push(message);
  lines.push("```");
  if (stack) {
    lines.push("");
    lines.push("```text");
    lines.push(stack);
    lines.push("```");
  }
  lines.push("");
  lines.push("## Recent log");
  lines.push("");
  if (logLines.length === 0) {
    lines.push("(no structured log lines captured)");
  } else {
    lines.push("```text");
    lines.push(...logLines);
    lines.push("```");
  }
  lines.push("");
  return lines.join("\n");
}

/** The extension storage subfolder the crash files live in. */
export const CRASH_FOLDER = "crashes";

/** The absolute folder for a crash file, given the extension storage root. */
export function crashFolder(storageRoot: string): string {
  return path.join(storageRoot, CRASH_FOLDER);
}
