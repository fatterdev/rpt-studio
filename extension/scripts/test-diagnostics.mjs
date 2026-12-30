// Diagnostics bundle gate (PR10): redaction, loss/import summaries, the
// Markdown block and the no-report-content rule. Pure module, no editor host.
import esbuild from "esbuild";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-diagnostics-"));
const bundle = path.join(tmp, "diagnostics.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "diagnostics.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});
const diagnostics = await import(url.pathToFileURL(bundle).href);

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const redact = diagnostics.redactSecrets;

// ── redaction ───────────────────────────────────────────────────────────────
const secrets = {
  password: "Password=hunter2;",
  pwd: "Pwd=s3cr3t",
  userId: "User ID=sa;Password=s3cr3t;",
  connection:
    "Data Source=db.internal;Initial Catalog=production;Integrated Security=false;",
  authorization: "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.signature",
  bearer: "Bearer abc.def-123_456",
  url: "postgres://reporter:pa55w0rd@db.internal:5432/reports",
  json: '{"user": "reporter", "password": "s3cr3t", "token": "abc123"}',
  pem: "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----",
};
for (const [name, text] of Object.entries(secrets)) {
  const result = redact(text);
  check(`${name}: secret is gone`, !/hunter2|s3cr3t|pa55w0rd|abc123|MIIEowIBAAKCAQEA|payload\.signature|abc\.def-123_456/.test(result), result);
  check(`${name}: marker is present`, result.includes("[REDACTED]"), result);
}
check(
  "plain text is unchanged",
  redact("the report failed with import.no-body") === "the report failed with import.no-body"
);
check(
  "redaction is idempotent",
  redact(redact("Password=hunter2;")) === redact("Password=hunter2;")
);

// ── loss summary ────────────────────────────────────────────────────────────
const losses = [
  { catalogId: "loss.kind.chart", status: "outOfScope", sourceRef: "Chart1" },
  { catalogId: "loss.kind.chart", status: "outOfScope", sourceRef: "Chart2" },
  { catalogId: "loss.style.map", status: "open", sourceRef: "Text1" },
];
const summary = diagnostics.summarizeLosses(losses);
check("loss total", summary.total === 3, String(summary.total));
check("loss open", summary.open === 1, String(summary.open));
check("loss outOfScope", summary.outOfScope === 2, String(summary.outOfScope));
check(
  "loss by catalog is sorted",
  summary.byCatalog.map((entry) => entry.catalogId).join(",") ===
    "loss.kind.chart,loss.style.map"
);
check(
  "loss by catalog counts",
  summary.byCatalog[0].outOfScope === 2 && summary.byCatalog[1].open === 1
);

// ── import report parsing ───────────────────────────────────────────────────
const importReport = JSON.stringify([
  {
    catalogId: "loss.style.map",
    status: "open",
    sourceRef: "Text1",
    message: "Password=hunter2",
    payload: "SECRET SOURCE PAYLOAD",
    nodeIds: ["n1"],
  },
  {
    catalogId: "loss.kind.chart",
    status: "outOfScope",
    sourceRef: "Chart1",
    message: "foreign runtime",
  },
  { not: "a loss" },
]);
const parsed = diagnostics.parseImportReport(importReport);
check("import entries are kept", parsed.entries.length === 2, String(parsed.entries.length));
check("import total counts the array", parsed.total === 3, String(parsed.total));
check(
  "import payload never survives",
  !JSON.stringify(parsed).includes("SECRET SOURCE PAYLOAD") &&
    !JSON.stringify(parsed).includes("payload")
);
check(
  "import node ids never survive",
  !JSON.stringify(parsed).includes("nodeIds") && !JSON.stringify(parsed).includes("n1")
);
const bad = diagnostics.parseImportReport("{not json");
check("malformed import report is reported, not thrown", !!bad.error && bad.entries.length === 0);

// ── Markdown bundle ─────────────────────────────────────────────────────────
const report = diagnostics.diagnosticsMarkdown({
  generatedAt: "2026-11-19T00:00:00.000Z",
  extension: { name: "fatterdev.rpt-studio", version: "0.0.1" },
  vscode: { version: "1.146.0", language: "it" },
  os: { platform: "win32", release: "10.0.22631", arch: "x64" },
  toolchain: {
    node: "22.0.0",
    electron: "37.0.0",
    chrome: "138.0.0",
    wasmFormatVersions: '["0","1","2"]',
  },
  workspace: { folders: 1, name: "reports" },
  reportset: {
    id: "orders",
    form: "file",
    path: "orders/orders.rpts",
    schemaVersion: "2",
    layout: "positioned",
    migrated: false,
  },
  losses,
  decisions: 1,
  lastImport: {
    path: "orders/import-report.json",
    available: true,
    entries: parsed.entries,
    total: parsed.total,
  },
  logs: {
    outputChannel: "rpt-studio",
    logFolder: "C:\\Users\\me\\AppData\\Roaming\\Code\\logs\\20261119",
    storageFolder: "C:\\Users\\me\\AppData\\Roaming\\Code\\User\\globalStorage",
    developerTools: "Help → Toggle Developer Tools → Console",
  },
});
for (const section of [
  "# rpt-studio diagnostics",
  "## Versions",
  "## Workspace and reportset",
  "## Loss summary",
  "## Last import",
  "## Logs",
]) {
  check(`bundle has ${section}`, report.includes(section));
}
check("bundle names the reportset path", report.includes("orders/orders.rpts"));
check("bundle names the form", report.includes("file"));
check("bundle names the loss counts", report.includes("Open (a defect): 1"));
check("bundle names the import file", report.includes("orders/import-report.json"));
check("bundle names the output channel", report.includes("rpt-studio"));
check("bundle says credentials are redacted", report.includes("[REDACTED]"));
check(
  "bundle never carries the import payload",
  !report.includes("SECRET SOURCE PAYLOAD")
);
check("bundle redacts the import message secret", !report.includes("hunter2"));
check(
  "bundle never carries report bytes",
  !report.includes("schemaVersion \"2\"") && !report.includes("data:image")
);

// Table-cell escaping: a backslash immediately before a pipe must not split the
// Markdown column; multiple/trailing backslashes survive; line breaks flatten.
const escapingReport = diagnostics.diagnosticsMarkdown({
  generatedAt: "2026-11-19T00:00:00.000Z",
  extension: { name: "rpt-studio", version: "0.0.1" },
  vscode: { version: "1.146.0", language: "en" },
  os: { platform: "linux", release: "6.0", arch: "x64" },
  toolchain: {},
  workspace: { folders: 0 },
  losses: [
    {
      catalogId: "loss\\|kind",
      status: "open",
      sourceRef: "tail\\\\",
      message: "a\\|b\nc",
    },
  ],
  lastImport: {
    path: "import.json",
    available: true,
    total: 1,
    entries: [
      {
        catalogId: "loss\\|kind",
        status: "open",
        sourceRef: "tail\\\\",
        message: "a\\|b\nc",
      },
    ],
  },
  logs: { outputChannel: "rpt-studio", developerTools: "DevTools" },
});
const bs = "\\";
check(
  "diagnostics: backslash before a pipe is escaped",
  escapingReport.includes("loss" + bs.repeat(3) + "|kind")
);
check(
  "diagnostics: trailing backslashes are doubled",
  escapingReport.includes("tail" + bs.repeat(4))
);
check(
  "diagnostics: line breaks are flattened in table cells",
  escapingReport.includes("a" + bs.repeat(3) + "|b c") &&
    !escapingReport.includes("a" + bs.repeat(3) + "|b\nc")
);

// A secret in the free-text reportset error is redacted too.
const errorReport = diagnostics.diagnosticsMarkdown({
  generatedAt: "2026-11-19T00:00:00.000Z",
  extension: { name: "rpt-studio", version: "0.0.1" },
  vscode: { version: "1.146.0", language: "en" },
  os: { platform: "linux", release: "6.0", arch: "x64" },
  toolchain: {},
  workspace: { folders: 0 },
  reportsetError: "cannot open Server=db;Password=hunter2;",
  logs: { outputChannel: "rpt-studio", developerTools: "DevTools" },
});
check("free-text reportset errors are redacted", !errorReport.includes("hunter2"));
check(
  "free-text connection values are redacted",
  !errorReport.includes("Server=db") && errorReport.includes("Server=[REDACTED]")
);

// ── the PR12 reviewable bundle folder ──────────────────────────────────────
const bundleInput = {
  generatedAt: "2026-11-20T00:00:00.000Z",
  extension: { name: "fatterdev.rpt-studio", version: "0.0.1" },
  vscode: { version: "1.146.0", language: "it" },
  os: { platform: "win32", release: "10.0.22631", arch: "x64" },
  toolchain: { node: "22.0.0", wasmFormatVersions: '["0","1","2"]' },
  workspace: { folders: 1, name: "reports" },
  reportset: {
    id: "orders",
    form: "file",
    path: "orders/orders.rpts",
    schemaVersion: "2",
    layout: "positioned",
    migrated: false,
  },
  reportsetError: "cannot open Server=db.internal;Password=hunter2;",
  losses,
  decisions: 1,
  lastImport: {
    path: "orders/import-report.json",
    available: true,
    entries: parsed.entries,
    total: parsed.total,
  },
  logs: {
    outputChannel: "rpt-studio",
    logFolder: "C:\\Users\\me\\AppData\\Roaming\\Code\\logs\\20261119",
    storageFolder: "C:\\Users\\me\\AppData\\Roaming\\Code\\User\\globalStorage",
    developerTools: "Help → Toggle Developer Tools → Console",
  },
  logLines: [
    '2026-11-20T00:00:00.000Z info import.started importer="crystal" source="orders.rpt"',
    "2026-11-20T00:00:01.000Z warn import.failed error=\"Authorization: Bearer abc.def-123\"",
  ],
  bindings: [
    {
      severity: "error",
      code: "model.path",
      message: "Password=hunter2; unknown path",
      path: "orders.items.name",
    },
    { severity: "warning", code: "field.unused", message: "unused field" },
  ],
};
const bundleResult = diagnostics.diagnosticsBundle(bundleInput);
const names = bundleResult.files.map((file) => file.name);
check(
  "bundle files are stable and sorted",
  names.join(",") ===
    "README.txt,binding-diagnostics.json,diagnostics.md,host.log,loss-summary.json,versions.json,manifest.json",
  names.join(",")
);
check(
  "bundle folder name is filesystem-safe",
  bundleResult.folderName === "rpt-studio-diagnostics-2026-11-20T00-00-00-000Z" &&
    !/[\\/:*?"<>|]/.test(bundleResult.folderName),
  bundleResult.folderName
);
const manifestFile = bundleResult.files.find((file) => file.name === "manifest.json");
check("bundle has a manifest", !!manifestFile);
const bundleManifest = JSON.parse(manifestFile.text);
check("manifest schema is pinned", bundleManifest.schemaVersion === 1);
check("manifest says it is redacted", bundleManifest.redacted === true);
check("manifest excludes the report", bundleManifest.containsReport === false);
check("manifest excludes the data", bundleManifest.containsData === false);
check(
  "manifest lists every non-manifest file",
  bundleManifest.files.map((file) => file.name).join(",") ===
    names.filter((name) => name !== "manifest.json").join(","),
  bundleManifest.files.map((file) => file.name).join(",")
);
check(
  "manifest hashes match the files",
  bundleManifest.files.every((entry) => {
    const file = bundleResult.files.find((candidate) => candidate.name === entry.name);
    return (
      !!file &&
      entry.bytes === Buffer.byteLength(file.text, "utf8") &&
      entry.sha256 === crypto.createHash("sha256").update(file.text, "utf8").digest("hex")
    );
  })
);
check(
  "manifest names the exclusions",
  ["report contents", "sample data", "image bytes", "loss payloads"].every((token) =>
    bundleManifest.excludes.includes(token)
  )
);
check(
  "manifest states the redaction rule",
  bundleManifest.redaction.includes("[REDACTED]")
);
check(
  "the bundle is deterministic",
  JSON.stringify(diagnostics.diagnosticsBundle(bundleInput)) === JSON.stringify(bundleResult)
);

const allText = bundleResult.files.map((file) => file.text).join("\n");
check("bundle: connection secret is gone", !allText.includes("hunter2"));
check("bundle: connection value is gone", !allText.includes("db.internal"));
check("bundle: bearer token is gone", !allText.includes("abc.def-123"));
check("bundle: binding secret is gone", !allText.includes("hunter2"));
check("bundle: redaction marker is present", allText.includes("[REDACTED]"));
check("bundle: the host log is present", allText.includes("import.started"));
check("bundle: the binding findings are present", allText.includes("model.path"));
check("bundle: the versions are present", allText.includes("1.146.0"));
check("bundle: the loss summary is present", allText.includes('"open": 1'));
check("bundle: no report payload", !allText.includes("SECRET SOURCE PAYLOAD"));
check("bundle: no image bytes", !allText.includes("data:image"));
check("bundle: no loss payload key", !allText.includes('"payload"'));
check(
  "bundle README states nothing was sent",
  allText.includes("Nothing was sent anywhere")
);
check(
  "bundle README tells the user to review",
  allText.includes("reviewed before it is shared")
);
check(
  "bundle diagnostics.md keeps the PR10 sections",
  allText.includes("## Loss summary") && allText.includes("## Last import")
);

// ── no network surface ──────────────────────────────────────────────────────
const source = fs.readFileSync(path.join(extRoot, "src", "diagnostics.ts"), "utf8");
check(
  "diagnostics module has no network call",
  !/\bfetch\s*\(|https?\.request|node:https?|node:net/.test(source)
);

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\ndiagnostics checks passed");
