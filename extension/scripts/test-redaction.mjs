// PR8 — secret redaction across every serialized surface the extension owns.
//
// One shared helper (`src/redaction.ts`) backs the diagnostics bundle, the
// loss ledger, host/MCP logs and MCP responses. This test pins the helper, the
// ledger projection, the diagnostics bundle and the structural fact that the
// surfaces import the shared implementation instead of keeping a local copy.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

function bundle(entry, name) {
  const out = path.join(os.tmpdir(), name);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, "src", entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: out,
    logLevel: "silent",
  });
  return import(url.pathToFileURL(out).href);
}

const redaction = await bundle("redaction.ts", "rpt-redaction.js");
const ledger = await bundle("lossLedger.ts", "rpt-redaction-ledger.js");
const diagnostics = await bundle("diagnostics.ts", "rpt-redaction-diagnostics.js");
const irMod = await bundle("ir.ts", "rpt-redaction-ir.js");

const redact = redaction.redactSecrets;

// ── the shared helper ──────────────────────────────────────────────────────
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
  check(
    `${name}: secret is gone`,
    !/hunter2|s3cr3t|pa55w0rd|abc123|MIIEowIBAAKCAQEA|payload\.signature|abc\.def-123_456/.test(
      result
    ),
    result
  );
  check(`${name}: marker is present`, result.includes("[REDACTED]"), result);
}
check(
  "plain text is unchanged",
  redact("the report failed with import.no-body") ===
    "the report failed with import.no-body"
);
check("redaction is idempotent", redact(redact("Password=hunter2;")) === redact("Password=hunter2;"));

// The log helper never carries a raw line break and is bounded.
const logLine = redaction.redactForLog("Password=hunter2\nsecond line", 24);
check("log: secret is gone", !logLine.includes("hunter2"), logLine);
check("log: line breaks are flattened", !logLine.includes("\n"), logLine);
check("log: bounded", logLine.length <= 25, `${logLine.length}`);

// ── the loss ledger projection ─────────────────────────────────────────────
const ir = irMod.blankIr();
ir.meta = { name: "orders.rdl", importer: "rdl" };
ir.losses = [
  {
    catalogId: "loss.style.map",
    status: "open",
    sourceRef: "Pwd=secret-ref",
    occurrenceId: "0000000000000001",
    message: "connection Password=hunter2;User=sa",
    payload: "Connection: Password=hunter2;User=sa",
    nodeIds: ["n1"],
  },
];
const markdown = ledger.renderLossLedger(ir, () => "0".repeat(64));
check("ledger: payload secret is gone", !markdown.includes("hunter2"), markdown);
check("ledger: sourceRef secret is gone", !markdown.includes("secret-ref"), markdown);
check("ledger: Password= fragment is gone", !markdown.includes("Password="), markdown);
check("ledger: Pwd= fragment is gone", !markdown.includes("Pwd="), markdown);
check("ledger: marker is present", markdown.includes("[REDACTED]"), markdown);

// ── the diagnostics bundle ─────────────────────────────────────────────────
const report = diagnostics.diagnosticsMarkdown({
  generatedAt: "2026-11-20T00:00:00.000Z",
  extension: { name: "rpt-studio", version: "0.0.1" },
  vscode: { version: "1.146.0", language: "en" },
  os: { platform: "win32", release: "10.0", arch: "x64" },
  toolchain: {},
  workspace: { folders: 1, name: "reports" },
  reportsetError: "cannot open Server=db;Password=hunter2;",
  lastImport: {
    path: "orders/import-report.json",
    available: true,
    total: 1,
    entries: [
      {
        catalogId: "loss.style.map",
        status: "open",
        sourceRef: "Pwd=secret-ref",
        message: "Authorization: Bearer abc.def-123_456",
      },
    ],
  },
  logs: { outputChannel: "rpt-studio", developerTools: "DevTools" },
});
check("diagnostics: connection secret is gone", !report.includes("hunter2"), report);
check("diagnostics: bearer token is gone", !report.includes("abc.def-123_456"), report);
check("diagnostics: sourceRef secret is gone", !report.includes("secret-ref"), report);
check("diagnostics: marker is present", report.includes("[REDACTED]"), report);

// ── structural: one implementation, imported everywhere ───────────────────
const surfaces = [
  "src/diagnostics.ts",
  "src/hostLog.ts",
  "src/crashReport.ts",
  "src/lossLedger.ts",
  "src/designerPanel.ts",
  "src/previewPanel.ts",
  "src/batch.ts",
  "src/irStore.ts",
  "src/sidebar/workspaceScan.ts",
  "src/mcp/server.ts",
  "src/mcp/tools.ts",
  "src/mcp/resources.ts",
];
for (const file of surfaces) {
  const source = fs.readFileSync(path.join(extRoot, file), "utf8");
  check(
    `${file}: imports the shared redaction`,
    /from ["'][^"']*redaction["']/.test(source),
    ""
  );
  check(
    `${file}: no local redaction regex`,
    !/const\s+SECRET_PATTERN\b/.test(source) && !/const\s+REDACTIONS\b/.test(source),
    ""
  );
}

// The helper is pure: no network, no editor host.
const helper = fs.readFileSync(path.join(extRoot, "src", "redaction.ts"), "utf8");
check("redaction.ts: no vscode import", !/from ["']vscode["']/.test(helper));
check(
  "redaction.ts: no network call",
  !/\bfetch\s*\(|node:https?|node:net|XMLHttpRequest|WebSocket/.test(helper)
);

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nredaction checks passed");
