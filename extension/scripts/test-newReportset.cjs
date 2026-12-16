// D020 / WP35: the starter reportset writer — the file form (no sample) and
// the container form (manifest + sample-data.json), canonical text, ledger.
const fs = require("fs");
const os = require("os");
const path = require("path");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");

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
  return require(out);
}

const corePath = path.join(os.tmpdir(), "rpt-d020-newreportset-core.js");
esbuild.buildSync({
  stdin: {
    contents:
      'export * from "./starterReportset"; export * as coreWasm from "./coreWasm"; export * as ir from "./ir";',
    resolveDir: path.join(extRoot, "src"),
    sourcefile: "new-reportset-entry.ts",
    loader: "ts",
  },
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: corePath,
  logLevel: "silent",
});
const starter = require(corePath);
const core = starter.coreWasm;
const irMod = starter.ir;
core.initCoreWasm(extRoot);
const nodeFs = bundle("reportsetNodeFs.ts", "rpt-d020-newreportset-fs.js");
const fsApi = nodeFs.nodeReportsetFs();

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

const run = async () => {
  const ws = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-d020-newreportset-")).replace(/\\/g, "/");

  console.log("file form:");
  const ir = irMod.blankIr();
  ir.meta.name = "Orders";
  const file = await starter.writeStarterReportsetCore(fsApi, ws, "orders", ir);
  check("file form ref", file.ref.form === "file" && file.ref.id === "orders");
  check("manifest path", file.manifestPath === `${ws}/orders.rpts`);
  check("manifest written", fs.existsSync(file.manifestPath));
  check("no container folder", !fs.existsSync(`${ws}/orders.rpts/orders.rpts`));
  const text = fs.readFileSync(file.manifestPath, "utf8");
  check("manifest is canonical (schema first)", text.trimStart().startsWith('{\n  "$schema"'));
  check("manifest is valid v2", core.migrateReport(text).ir.schemaVersion === "2");
  check("ledger written beside the manifest", fs.existsSync(`${ws}/loss-ledger.md`));

  console.log("container form:");
  const sample = { data: { id: 1, lines: [] } };
  const container = await starter.writeStarterReportsetCore(
    fsApi,
    ws,
    "sample-report",
    ir,
    sample
  );
  check(
    "container ref",
    container.ref.form === "container" &&
      container.ref.rootPath === `${ws}/sample-report.rpts`
  );
  check(
    "container manifest",
    fs.existsSync(`${ws}/sample-report.rpts/sample-report.rpts`)
  );
  check(
    "container sample-data.json",
    fs.existsSync(`${ws}/sample-report.rpts/sample-data.json`)
  );
  check(
    "sample text is canonical (2-space + newline)",
    fs.readFileSync(`${ws}/sample-report.rpts/sample-data.json`, "utf8") ===
      `${JSON.stringify(sample, null, 2)}\n`
  );
  check(
    "container ledger",
    fs.existsSync(`${ws}/sample-report.rpts/loss-ledger.md`)
  );

  console.log("invalid IR:");
  const invalid = irMod.blankIr();
  invalid.document = { id: "bad", kind: "field" };
  let refused = false;
  try {
    await starter.writeStarterReportsetCore(fsApi, ws, "invalid", invalid);
  } catch {
    refused = true;
  }
  check("an invalid starter is refused before writing", refused);
  check("no invalid manifest exists", !fs.existsSync(`${ws}/invalid.rpts`));

  fs.rmSync(ws, { recursive: true, force: true });
};

run()
  .then(() => {
    if (failures > 0) {
      console.error(`\n${failures} failure(s)`);
      process.exit(1);
    }
    console.log("\nstarter reportset checks passed");
  })
  .catch((err) => {
    console.error(err);
    process.exit(1);
  });
