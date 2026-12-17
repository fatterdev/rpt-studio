// Redacted diagnostics bundle (PR10 support surface).
//
// The host collects versions, the active reportset path (never its contents),
// the loss summary, the last import report and the log locations. This module
// is pure and `vscode`-free: it owns the redaction, the loss/import summaries
// and the Markdown block, so `scripts/test-diagnostics.mjs` can pin every rule
// without an editor host.
//
// Hard rules:
// - No report bytes, no sample data, no image payloads, no loss `payload`.
// - Every dynamic value passes through the shared `redactSecrets` before
//   serialization (PR8: one implementation for diagnostics, logs and MCP).
// - No network access, no telemetry.

import { createHash } from "node:crypto";
import { REDACTED, redactForLog, redactSecrets } from "./redaction";

export { redactSecrets } from "./redaction";

export interface DiagnosticsLoss {
  catalogId: string;
  status: string;
  sourceRef?: string;
  message?: string;
}

export interface DiagnosticsReportset {
  id: string;
  form: string;
  path: string;
  schemaVersion?: string;
  layout?: string;
  migrated?: boolean;
}

export interface DiagnosticsImport {
  path: string;
  available: boolean;
  reason?: string;
  entries: DiagnosticsLoss[];
  total?: number;
}

export interface DiagnosticsLogs {
  outputChannel: string;
  logFolder?: string;
  storageFolder?: string;
  developerTools: string;
}

export interface DiagnosticsInput {
  generatedAt: string;
  extension: { name: string; version: string };
  vscode: { version: string; language: string };
  os: { platform: string; release: string; arch: string };
  toolchain: Record<string, string | undefined>;
  workspace: { folders: number; name?: string };
  reportset?: DiagnosticsReportset;
  reportsetError?: string;
  losses?: DiagnosticsLoss[];
  decisions?: number;
  lastImport?: DiagnosticsImport;
  logs: DiagnosticsLogs;
}

export interface LossSummary {
  total: number;
  open: number;
  outOfScope: number;
  byCatalog: Array<{ catalogId: string; open: number; outOfScope: number }>;
}

export interface ImportReportParse {
  entries: DiagnosticsLoss[];
  total: number;
  error?: string;
}

function safe(value: string | undefined): string {
  return value === undefined ? "" : redactSecrets(value);
}

/** A table cell: redacted, with backslashes, pipes and line breaks flattened. */
function cell(value: string | undefined): string {
  return safe(value)
    .replace(/\\/g, "\\\\")
    .replace(/\|/g, "\\|")
    .replace(/\r?\n/g, " ");
}

/** Counts by status and by catalog id (the loss summary in the bundle). */
export function summarizeLosses(losses: DiagnosticsLoss[]): LossSummary {
  const byCatalog = new Map<string, { open: number; outOfScope: number }>();
  let open = 0;
  let outOfScope = 0;
  for (const loss of losses) {
    const bucket = byCatalog.get(loss.catalogId) ?? { open: 0, outOfScope: 0 };
    if (loss.status === "open") {
      open++;
      bucket.open++;
    } else if (loss.status === "outOfScope") {
      outOfScope++;
      bucket.outOfScope++;
    }
    byCatalog.set(loss.catalogId, bucket);
  }
  return {
    total: losses.length,
    open,
    outOfScope,
    byCatalog: [...byCatalog.entries()]
      .map(([catalogId, counts]) => ({ catalogId, ...counts }))
      .sort((a, b) => (a.catalogId < b.catalogId ? -1 : a.catalogId > b.catalogId ? 1 : 0)),
  };
}

/**
 * Parses `import-report.json` (the loss ledger written by an import). Only the
 * audit fields survive: `payload`, node ids, assets and source text never
 * enter the diagnostics bundle. A malformed file is reported, never thrown.
 */
export function parseImportReport(text: string, limit = 100): ImportReportParse {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text) as unknown;
  } catch (err) {
    return {
      entries: [],
      total: 0,
      error: err instanceof Error ? err.message : String(err),
    };
  }
  if (!Array.isArray(parsed)) {
    return { entries: [], total: 0, error: "import-report.json is not a loss array" };
  }
  const entries: DiagnosticsLoss[] = [];
  for (const raw of parsed) {
    if (!raw || typeof raw !== "object") {
      continue;
    }
    const record = raw as Record<string, unknown>;
    if (typeof record.catalogId !== "string" || typeof record.status !== "string") {
      continue;
    }
    const entry: DiagnosticsLoss = {
      catalogId: record.catalogId,
      status: record.status,
    };
    if (typeof record.sourceRef === "string") {
      entry.sourceRef = record.sourceRef;
    }
    if (typeof record.message === "string") {
      entry.message = record.message;
    }
    entries.push(entry);
    if (entries.length >= limit) {
      break;
    }
  }
  return { entries, total: parsed.length };
}

function table(rows: string[][]): string[] {
  if (rows.length === 0) {
    return [];
  }
  const header = rows[0];
  const lines = [
    `| ${header.join(" | ")} |`,
    `| ${header.map(() => "---").join(" | ")} |`,
  ];
  for (const row of rows.slice(1)) {
    lines.push(`| ${row.join(" | ")} |`);
  }
  return lines;
}

/**
 * The Markdown block the diagnostics command copies to the clipboard and opens
 * in an untitled document. Redaction is applied here, once, to every value.
 */
export function diagnosticsMarkdown(input: DiagnosticsInput): string {
  const lines: string[] = [];
  lines.push("# rpt-studio diagnostics");
  lines.push("");
  lines.push(`Generated: ${safe(input.generatedAt)}`);
  lines.push("");
  lines.push("## Versions");
  lines.push("");
  lines.push(`- Extension: ${safe(input.extension.name)} ${safe(input.extension.version)}`);
  lines.push(`- VS Code: ${safe(input.vscode.version)} (${safe(input.vscode.language)})`);
  lines.push(
    `- OS: ${safe(input.os.platform)} ${safe(input.os.release)} (${safe(input.os.arch)})`
  );
  const toolchain = Object.entries(input.toolchain)
    .filter(([, value]) => value !== undefined && value !== "")
    .map(([name, value]) => `${name}=${safe(value)}`);
  lines.push(`- Toolchain: ${toolchain.length > 0 ? toolchain.join(", ") : "(not available)"}`);
  lines.push("");

  lines.push("## Workspace and reportset");
  lines.push("");
  const folderName = input.workspace.name ? ` (${safe(input.workspace.name)})` : "";
  lines.push(`- Workspace folders: ${input.workspace.folders}${folderName}`);
  if (input.reportset) {
    lines.push(
      `- Reportset: ${safe(input.reportset.id)} — ${safe(input.reportset.form)} at ${safe(
        input.reportset.path
      )}`
    );
    const version = [
      input.reportset.schemaVersion ? `schemaVersion ${safe(input.reportset.schemaVersion)}` : undefined,
      input.reportset.layout ? `layout ${safe(input.reportset.layout)}` : undefined,
      input.reportset.migrated ? "migrated in memory" : undefined,
    ].filter(Boolean);
    lines.push(`- Document: ${version.length > 0 ? version.join(", ") : "(not read)"}`);
  } else {
    lines.push("- Reportset: (none)");
  }
  if (input.reportsetError) {
    lines.push(`- Reportset note: ${safe(input.reportsetError)}`);
  }
  lines.push("");

  const summary = summarizeLosses(input.losses ?? []);
  lines.push("## Loss summary");
  lines.push("");
  lines.push(`- Total: ${summary.total}`);
  lines.push(`- Open (a defect): ${summary.open}`);
  lines.push(`- OutOfScope: ${summary.outOfScope}`);
  if (input.decisions !== undefined) {
    lines.push(`- Recorded decisions: ${input.decisions}`);
  }
  if (summary.byCatalog.length > 0) {
    lines.push("");
    const rows: string[][] = [["catalog id", "open", "outOfScope"]];
    for (const entry of summary.byCatalog.slice(0, 40)) {
      rows.push([cell(entry.catalogId), String(entry.open), String(entry.outOfScope)]);
    }
    lines.push(...table(rows));
    if (summary.byCatalog.length > 40) {
      lines.push("");
      lines.push(`(${summary.byCatalog.length - 40} more catalog id(s) omitted)`);
    }
  }
  lines.push("");

  lines.push("## Last import");
  lines.push("");
  if (!input.lastImport) {
    lines.push("- No import report was read.");
  } else if (!input.lastImport.available) {
    lines.push(`- ${safe(input.lastImport.path)}: ${safe(input.lastImport.reason ?? "not available")}`);
  } else {
    lines.push(`- File: ${safe(input.lastImport.path)}`);
    lines.push(`- Entries: ${input.lastImport.total ?? input.lastImport.entries.length}`);
    const entries = input.lastImport.entries.slice(0, 20);
    if (entries.length > 0) {
      lines.push("");
      const rows: string[][] = [["catalog id", "status", "source", "note"]];
      for (const entry of entries) {
        rows.push([
          cell(entry.catalogId),
          cell(entry.status),
          cell(entry.sourceRef),
          cell(entry.message),
        ]);
      }
      lines.push(...table(rows));
      if ((input.lastImport.total ?? entries.length) > entries.length) {
        lines.push("");
        lines.push(`(${(input.lastImport.total ?? entries.length) - entries.length} more entry/entries omitted)`);
      }
    }
  }
  lines.push("");

  lines.push("## Logs");
  lines.push("");
  lines.push(`- Output channel: ${safe(input.logs.outputChannel)} (View → Output)`);
  if (input.logs.logFolder) {
    lines.push(`- Log folder: ${safe(input.logs.logFolder)}`);
  }
  if (input.logs.storageFolder) {
    lines.push(`- Extension storage: ${safe(input.logs.storageFolder)}`);
  }
  lines.push(`- Developer tools: ${safe(input.logs.developerTools)}`);
  lines.push("");
  lines.push(
    "This bundle contains versions, paths and counts only. It has no report contents, sample data or secrets; credentials are replaced with [REDACTED]."
  );
  lines.push("");
  return lines.join("\n");
}

// ── PR12: the reviewable bundle folder ──────────────────────────────────────
//
// The command writes a folder (not a zip): every file is plain UTF-8, so the
// user can read each one before attaching it to an issue. The manifest lists
// the hashes of the other files and states the exclusions; it is written last
// and does not hash itself.

export interface DiagnosticsBinding {
  severity: string;
  code: string;
  message: string;
  path?: string;
}

export interface DiagnosticsBundleInput extends DiagnosticsInput {
  /** The structured host log ring buffer (`hostLog.snapshot()`). */
  logLines?: string[];
  /** Validation/binding findings for the active reportset (Problems view). */
  bindings?: DiagnosticsBinding[];
}

export interface DiagnosticsBundleFile {
  name: string;
  text: string;
}

export interface DiagnosticsBundleManifestFile {
  name: string;
  bytes: number;
  sha256: string;
}

export interface DiagnosticsBundleManifest {
  schemaVersion: 1;
  generatedBy: string;
  generatedAt: string;
  extension: { name: string; version: string };
  redacted: true;
  containsReport: false;
  containsData: false;
  excludes: string[];
  redaction: string;
  logLines: number;
  files: DiagnosticsBundleManifestFile[];
}

export interface DiagnosticsBundle {
  folderName: string;
  /** Sorted by name; includes `manifest.json` as the last entry. */
  files: DiagnosticsBundleFile[];
  manifest: DiagnosticsBundleManifest;
}

const BUNDLE_EXCLUDES = [
  "report contents",
  "sample data",
  "image bytes",
  "loss payloads",
];

const BUNDLE_REDACTION =
  "credentials and connection-string values are replaced with [REDACTED]";

/** `rpt-studio-diagnostics-2026-11-20T12-00-00-000Z` (filesystem-safe). */
export function bundleFolderName(generatedAt: string): string {
  const stamp =
    generatedAt
      .replace(/[^0-9A-Za-z]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 64) || "unknown";
  return `rpt-studio-diagnostics-${stamp}`;
}

function sha256Text(text: string): string {
  return createHash("sha256").update(text, "utf8").digest("hex");
}

/** Locale-independent ordering: the bundle must be byte-stable on every host. */
function compareText(left: string, right: string): number {
  return left < right ? -1 : left > right ? 1 : 0;
}

function versionsDocument(input: DiagnosticsInput): Record<string, unknown> {
  const toolchain = Object.fromEntries(
    Object.entries(input.toolchain)
      .filter(([, value]) => value !== undefined && value !== "")
      .sort(([left], [right]) => compareText(left, right))
      .map(([name, value]) => [name, safe(value)])
  );
  return {
    extension: { name: safe(input.extension.name), version: safe(input.extension.version) },
    vscode: { version: safe(input.vscode.version), language: safe(input.vscode.language) },
    os: {
      platform: safe(input.os.platform),
      release: safe(input.os.release),
      arch: safe(input.os.arch),
    },
    toolchain,
  };
}

function lossSummaryDocument(input: DiagnosticsInput): Record<string, unknown> {
  const summary = summarizeLosses(input.losses ?? []);
  return {
    total: summary.total,
    open: summary.open,
    outOfScope: summary.outOfScope,
    decisions: input.decisions ?? null,
    byCatalog: summary.byCatalog.map((entry) => ({
      catalogId: safe(entry.catalogId),
      open: entry.open,
      outOfScope: entry.outOfScope,
    })),
  };
}

function bindingsDocument(input: DiagnosticsBundleInput): Record<string, unknown> {
  const all = input.bindings ?? [];
  const findings = all
    .slice(0, 200)
    .map((binding) => ({
      severity: safe(binding.severity),
      code: safe(binding.code),
      message: safe(binding.message),
      ...(binding.path ? { path: safe(binding.path) } : {}),
    }))
    .sort(
      (left, right) =>
        compareText(left.code, right.code) ||
        compareText(left.path ?? "", right.path ?? "") ||
        compareText(left.message, right.message)
    );
  return {
    count: all.length,
    errors: findings.filter((finding) => finding.severity === "error").length,
    warnings: findings.filter((finding) => finding.severity === "warning").length,
    findings,
  };
}

function hostLogText(input: DiagnosticsBundleInput): string {
  const lines = (input.logLines ?? [])
    .slice(-400)
    .map((entry) => redactForLog(entry, 2000));
  return lines.length > 0
    ? `${lines.join("\n")}\n`
    : "(no structured host log lines captured)\n";
}

function bundleReadme(input: DiagnosticsBundleInput): string {
  return [
    "rpt-studio diagnostics bundle",
    "",
    `Generated: ${safe(input.generatedAt)}`,
    "",
    "This folder is meant to be reviewed before it is shared. It contains:",
    "",
    "- diagnostics.md        the human-readable summary (versions, reportset path,",
    "                        loss summary, last import, log locations);",
    "- versions.json         the same versions in machine-readable form;",
    "- loss-summary.json     counts by status and catalog id;",
    "- binding-diagnostics.json  the validation/binding findings (Problems view);",
    "- host.log              the structured host log ring buffer (redacted);",
    "- manifest.json         the file list with sizes and sha256 hashes.",
    "",
    "It does not contain the report, sample data, image bytes or loss payloads.",
    `It is redacted: ${BUNDLE_REDACTION}.`,
    "",
    "Nothing was sent anywhere. Attaching this folder to an issue is an explicit",
    "user action; rpt-studio has no telemetry and no network code.",
    "",
  ].join("\n");
}

/**
 * Builds the bundle in memory. The same input always produces byte-identical
 * files (stable ordering, no clock read); the host decides where to write it.
 */
export function diagnosticsBundle(input: DiagnosticsBundleInput): DiagnosticsBundle {
  const texts: Array<[string, string]> = [
    ["README.txt", bundleReadme(input)],
    ["binding-diagnostics.json", `${JSON.stringify(bindingsDocument(input), null, 2)}\n`],
    ["diagnostics.md", diagnosticsMarkdown(input)],
    ["host.log", hostLogText(input)],
    ["loss-summary.json", `${JSON.stringify(lossSummaryDocument(input), null, 2)}\n`],
    ["versions.json", `${JSON.stringify(versionsDocument(input), null, 2)}\n`],
  ];
  texts.sort(([left], [right]) => compareText(left, right));

  const manifest: DiagnosticsBundleManifest = {
    schemaVersion: 1,
    generatedBy: "rpt-studio.diagnostics",
    generatedAt: safe(input.generatedAt),
    extension: {
      name: safe(input.extension.name),
      version: safe(input.extension.version),
    },
    redacted: true,
    containsReport: false,
    containsData: false,
    excludes: [...BUNDLE_EXCLUDES],
    redaction: BUNDLE_REDACTION,
    logLines: input.logLines?.length ?? 0,
    files: texts.map(([name, text]) => ({
      name,
      bytes: Buffer.byteLength(text, "utf8"),
      sha256: sha256Text(text),
    })),
  };
  const manifestText = `${JSON.stringify(manifest, null, 2)}\n`;
  return {
    folderName: bundleFolderName(input.generatedAt),
    files: [
      ...texts.map(([name, text]) => ({ name, text })),
      { name: "manifest.json", text: manifestText },
    ],
    manifest,
  };
}
