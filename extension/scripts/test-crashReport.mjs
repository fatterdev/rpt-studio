// Opt-in crash-file gate (PR12).
//
// Pins the default-off setting, the local-only file, the exact collection
// policy in the header, the redaction and the path scrub. The host wiring is
// checked structurally: the process handlers are installed only when
// `crashReportEnabled` returns true. Pure module, no editor host.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-crash-"));
const bundle = path.join(tmp, "crashReport.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "crashReport.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});
const crash = await import(url.pathToFileURL(bundle).href);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

// ── default off ────────────────────────────────────────────────────────────
check("the default is off", crash.CRASH_REPORTING_DEFAULT === false);
for (const value of [undefined, null, false, "true", 1, {}, []]) {
  check(`crashReportEnabled(${JSON.stringify(value)}) is off`, crash.crashReportEnabled(value) === false);
}
check("an explicit true is on", crash.crashReportEnabled(true) === true);

// ── the local file name ────────────────────────────────────────────────────
const name = crash.crashFileName("2026-11-20T12:00:00.000Z");
check("the file name is stable", name === "rpt-studio-crash-2026-11-20T12-00-00-000Z.md", name);
check("the file name has no separator", !/[\\/:*?"<>|]/.test(name));
check("an empty time still yields a name", crash.crashFileName("").endsWith(".md"));

// ── the local-only file ────────────────────────────────────────────────────
const home = path.join(path.sep === "\\" ? "C:\\Users" : "/home", "alice");
const workspace = path.join(home, "reports");
const stack = [
  `Error: boom`,
  `    at save (${path.join(workspace, "extension", "src", "designerEditor.ts")}:42:7)`,
  `    at ${path.join(home, "node_modules", "lib", "index.js")}:1:1`,
].join("\n");
const text = crash.crashReportText({
  at: "2026-11-20T12:00:00.000Z",
  kind: "uncaughtException",
  message: "Password=hunter2; Data Source=db.internal;",
  stack,
  extension: { name: "fatterdev.rpt-studio", version: "0.0.1" },
  vscode: { version: "1.146.0", language: "en" },
  os: { platform: "win32", release: "10.0.22631", arch: "x64" },
  logLines: [
    '2026-11-20T11:59:59.000Z info save reportset="orders"',
    "2026-11-20T11:59:59.500Z warn import.failed error=\"Authorization: Bearer abc.def\"",
  ],
  pathsToScrub: [home, workspace],
  maxLogLines: 10,
});

check("the file states that nothing was sent", text.includes("Nothing in this file was sent anywhere"));
check("the file states the no-telemetry policy", text.includes("no telemetry"));
check("the file states sharing is an explicit action", text.includes("explicit user action"));
check("the file lists what it contains", text.includes("## What this file contains"));
check("the file lists what it does not contain", text.includes("## What this file does not contain"));
check("the file excludes report contents", text.includes("report contents"));
check("the file excludes sample data", text.includes("sample data"));
check("the file excludes image bytes", text.includes("image bytes"));
check("the file excludes loss payloads", text.includes("loss payloads"));
check("the file names the extension version", text.includes("0.0.1"));
check("the file names the VS Code version", text.includes("1.146.0"));
check("the file names the crash kind", text.includes("uncaughtException"));

check("the message secret is gone", !text.includes("hunter2"));
check("the connection value is gone", !text.includes("db.internal"));
check("the bearer token is gone", !text.includes("abc.def"));
check("the redaction marker is present", text.includes("[REDACTED]"));
check("the home path is scrubbed", !text.includes(home));
check("the workspace path is scrubbed", !text.includes(workspace));
check("the stack keeps a useful frame", text.includes("designerEditor.ts"));
check("the scrubbed path marker is present", text.includes("<path>"));
check("the log line survives", text.includes("reportset="));
check(
  "the file never carries IR or loss fields",
  !/"schemaVersion"|"losses"|"payload"|data:image/.test(text)
);

const noLogs = crash.crashReportText({
  at: "2026-11-20T12:00:00.000Z",
  kind: "unhandledRejection",
  message: "plain failure",
  extension: { name: "rpt-studio", version: "0.0.1" },
  vscode: { version: "1.146.0" },
  os: { platform: "linux", release: "6.0", arch: "x64" },
});
check("a missing log is explicit", noLogs.includes("(no structured log lines captured)"));

// ── the setting default in the manifest ────────────────────────────────────
const pkg = JSON.parse(fs.readFileSync(path.join(extRoot, "package.json"), "utf8"));
const setting = pkg.contributes?.configuration?.properties?.["rpt-studio.crashReporting"];
check("the setting is contributed", !!setting);
check("the setting default is false", setting?.default === false);
check(
  "the setting description is localized",
  typeof setting?.description === "string" && setting.description.startsWith("%") && setting.description.endsWith("%")
);
const nlsEn = JSON.parse(fs.readFileSync(path.join(extRoot, "package.nls.json"), "utf8"));
const nlsIt = JSON.parse(fs.readFileSync(path.join(extRoot, "package.nls.it.json"), "utf8"));
const descriptionKey = String(setting?.description ?? "").replaceAll("%", "");
check("the description key exists in English", typeof nlsEn[descriptionKey] === "string");
check("the description key exists in Italian", typeof nlsIt[descriptionKey] === "string");

// ── the host wiring ────────────────────────────────────────────────────────
const extension = fs.readFileSync(path.join(extRoot, "src", "extension.ts"), "utf8");
check("the host calls syncCrashHandlers", extension.includes("syncCrashHandlers(context)"));
check("the host checks the setting", extension.includes("crashReportEnabled(setting<boolean>(\"crashReporting\"))"));
const syncStart = extension.indexOf("function syncCrashHandlers");
const syncEnd = extension.indexOf("export function activate", syncStart);
const syncBody = extension.slice(syncStart, syncEnd);
const gate = syncBody.indexOf("crashReportEnabled");
const uncaught = syncBody.indexOf('process.on("uncaughtException"');
check("the setting gate precedes the handlers", gate >= 0 && uncaught > gate);
check(
  "the setting gate returns before installing",
  syncBody.includes("if (!crashReportEnabled(") &&
    syncBody.slice(gate, uncaught).includes("return;")
);
check("the host writes the local file synchronously", extension.includes("fs.writeFileSync(file, text, \"utf8\")"));
check("the host logs the crash event", extension.includes('logEvent("error", "crash.local"'));

// ── source rules ───────────────────────────────────────────────────────────
const source = fs.readFileSync(path.join(extRoot, "src", "crashReport.ts"), "utf8");
check("crashReport.ts has no vscode import", !/from ["']vscode["']/.test(source));
check("crashReport.ts imports the shared redaction", /from ["'][^"']*redaction["']/.test(source));
check(
  "crashReport.ts has no network call",
  !/\bfetch\s*\(|node:https?|node:net|XMLHttpRequest|WebSocket/.test(source)
);
check(
  "crashReport.ts has no local redaction regex",
  !/const\s+SECRET_PATTERN\b/.test(source) && !/const\s+REDACTIONS\b/.test(source)
);

// ── the repository ships no crash file or report bytes ─────────────────────
check("the crash folder is under extension storage", crash.CRASH_FOLDER === "crashes");
check(
  "the crash folder helper appends the subfolder",
  crash.crashFolder(path.join(repoRoot, "storage")) === path.join(repoRoot, "storage", "crashes")
);

fs.rmSync(tmp, { recursive: true, force: true });
if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\ncrash-file checks passed");
