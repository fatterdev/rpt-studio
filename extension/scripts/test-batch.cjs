// Batch workflow smoke tests: drive the vendored wasm facades the same way the
// extension's batchImport/batchConvert commands do (route by extension, import,
// write imports/<stem>/<stem>.rpts + import-report.json, export targets, batch
// report, sealed pack/unpack).
// Fixtures: committed neutral samples under samples/ (missing ones are skipped).
const fs = require("fs");
const os = require("os");
const path = require("path");

const importWasm = require(path.join(__dirname, "..", "vendor", "rpt-import", "rpt-import.js"));
const exportWasm = require(path.join(__dirname, "..", "vendor", "rpt-export", "rpt-export.js"));
const runtimeWasm = require(path.join(__dirname, "..", "vendor", "rpt-runtime", "rpt-runtime.js"));

let failures = 0;
const check = (ok, label) => {
  console.log(`  ${ok ? "ok" : "FAIL"}  ${label}`);
  if (!ok) failures += 1;
};

const IMPORTERS = [
  { id: "crystal", ext: "rpt", probeFn: "probe", fn: "import_report", fixture: "samples/crystal/report.rpt" },
  { id: "rdl", ext: "rdl", probeFn: "probe_rdl", fn: "import_rdl", fixture: "samples/rdl/order-summary.rdl" },
  { id: "jrxml", ext: "jrxml", probeFn: "probe_jrxml", fn: "import_jrxml", fixture: "samples/jrxml/order-summary.jrxml" },
  { id: "birt", ext: "rptdesign", probeFn: "probe_birt", fn: "import_birt", fixture: "samples/birt/order-summary.rptdesign" },
  { id: "frx", ext: "frx", probeFn: "probe_frx", fn: "import_frx", fixture: "samples/frx/order-summary.frx" },
  { id: "mrt", ext: "mrt", probeFn: "probe_mrt", fn: "import_mrt", fixture: "samples/mrt/order-summary.mrt" },
  { id: "repx", ext: "repx", probeFn: "probe_repx", fn: "import_repx", fixture: "samples/repx/employee-list.repx" },
];

const repoRoot = path.join(__dirname, "..", "..");
const workspace = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-batch-smoke-"));
const importsDir = path.join(workspace, "imports");
fs.mkdirSync(importsDir);

const stemOf = (name) => {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot) : name;
};

const isUnsafePath = (p) => !p || p.includes("..") || p.startsWith("/") || p.includes("\\");

const assertProjectIr = (ir, label) => {
  // WP18: batch imports are v2 producers — schemaVersion "2" with an explicit
  // layout (docs/formats/rpts-v2.md §3); the v1 registries never appear.
  check(ir.schemaVersion === "2", `${label}: v2 producer (schemaVersion "2")`);
  check(typeof ir.meta.name === "string" && ir.meta.name.length > 0, `${label}: meta.name non-empty`);
  check(ir.document && ir.document.kind === "section", `${label}: section root`);
  check(
    Array.isArray(ir.fields) && !("bindings" in ir) && !("repeats" in ir),
    `${label}: fields array, registries inlined on nodes`
  );
};

try {
  console.log("batch import:");
  const report = { startedAt: new Date().toISOString(), finishedAt: "", entries: [] };
  const present = IMPORTERS.filter((imp) => fs.existsSync(path.join(repoRoot, imp.fixture)));
  check(present.length >= 5, `routing: ${present.length}/7 committed fixtures present`);

  for (const imp of present) {
    const sourceName = path.basename(imp.fixture);
    const bytes = new Uint8Array(fs.readFileSync(path.join(repoRoot, imp.fixture)));

    const probe = JSON.parse(importWasm[imp.probeFn](bytes));
    check(probe.isReport === true, `${imp.id}: probe routes the fixture`);

    const projectDir = path.join(importsDir, stemOf(sourceName));
    fs.mkdirSync(projectDir, { recursive: true });
    const out = JSON.parse(importWasm[imp.fn](bytes, sourceName));
    assertProjectIr(out.ir, `${imp.id} ir`);
    fs.writeFileSync(
      path.join(projectDir, `${stemOf(sourceName)}.rpts`),
      JSON.stringify(out.ir, null, 2) + "\n"
    );
    fs.writeFileSync(path.join(projectDir, "import-report.json"), JSON.stringify(out.ir.losses ?? [], null, 2) + "\n");

    const saved = JSON.parse(fs.readFileSync(path.join(projectDir, `${stemOf(sourceName)}.rpts`), "utf8"));
    assertProjectIr(saved, `${imp.id} saved <stem>.rpts`);
    // WP2: import-report.json is the import's loss ledger (docs/FORMAT.md).
    const ledger = JSON.parse(fs.readFileSync(path.join(projectDir, "import-report.json"), "utf8"));
    check(
      Array.isArray(ledger) &&
        ledger.every(
          (l) =>
            typeof l.catalogId === "string" &&
            typeof l.occurrenceId === "string" &&
            typeof l.sourceRef === "string" &&
            (l.status === "open" || l.status === "outOfScope")
        ),
      `${imp.id}: import-report.json loss ledger`
    );
    report.entries.push({ source: sourceName, kind: "import", importer: imp.id, ok: true, target: `imports/${stemOf(sourceName)}/`, lossCount: ledger.length });
  }
  report.finishedAt = new Date().toISOString();
  fs.writeFileSync(path.join(importsDir, "batch-import-report.json"), JSON.stringify(report, null, 2) + "\n");

  const savedReport = JSON.parse(fs.readFileSync(path.join(importsDir, "batch-import-report.json"), "utf8"));
  check(
    typeof savedReport.startedAt === "string" && typeof savedReport.finishedAt === "string" &&
      Array.isArray(savedReport.entries) && savedReport.entries.length === present.length,
    "batch-import-report.json envelope shape"
  );
  check(
    savedReport.entries.every((e) => e.ok && e.kind === "import" && typeof e.importer === "string" && typeof e.lossCount === "number"),
    "batch-import-report.json: all entries ok with importer + lossCount"
  );
  check(
    new Set(savedReport.entries.map((e) => e.importer)).size === savedReport.entries.length,
    "batch-import-report.json: each fixture routed to a distinct importer"
  );

  console.log("batch convert (import → export):");
  const rdlProject = path.join(importsDir, stemOf("order-summary.rdl"));
  const ir = JSON.parse(
    fs.readFileSync(path.join(rdlProject, `${stemOf("order-summary.rdl")}.rpts`), "utf8")
  );
  const exporterIds = JSON.parse(exportWasm.exporters()).map((e) => e.id);
  check(
    ["handlebars", "liquid", "razor", "vue"].every((id) => exporterIds.includes(id)),
    "exporters registry exposes handlebars/liquid/razor/vue"
  );
  const convertReport = { startedAt: new Date().toISOString(), finishedAt: "", entries: [] };
  for (const exporterId of ["handlebars", "liquid"]) {
    const result = JSON.parse(exportWasm.export_report(JSON.stringify(ir), exporterId, "{}"));
    const files = result.files;
    check(result.ok === true && Array.isArray(files) && files.length > 0, `${exporterId}: export returned files`);
    check(files.every((f) => !isUnsafePath(f.path)), `${exporterId}: no unsafe paths`);
    check(files.every((f) => typeof f.content === "string" && f.content.length > 0), `${exporterId}: files have content`);
    const outDir = path.join(rdlProject, "export", exporterId);
    for (const f of files) {
      fs.mkdirSync(path.dirname(path.join(outDir, f.path)), { recursive: true });
      fs.writeFileSync(path.join(outDir, f.path), f.content);
    }
    const written = fs.readdirSync(outDir);
    check(written.length === files.length, `${exporterId}: ${files.length} file(s) written under imports/<stem>/export/${exporterId}/`);
    convertReport.entries.push({ source: "order-summary.rdl", kind: "convert", importer: "rdl", exporter: exporterId, ok: true, target: `imports/${stemOf("order-summary.rdl")}/export/${exporterId}/` });
  }
  convertReport.finishedAt = new Date().toISOString();
  fs.writeFileSync(path.join(importsDir, "batch-convert-report.json"), JSON.stringify(convertReport, null, 2) + "\n");
  const savedConvert = JSON.parse(fs.readFileSync(path.join(importsDir, "batch-convert-report.json"), "utf8"));
  check(
    savedConvert.entries.length === 2 && savedConvert.entries.every((e) => e.ok && e.kind === "convert"),
    "batch-convert-report.json envelope shape"
  );

  console.log("sealed reportset (WP21):");
  const rdlStem = stemOf("order-summary.rdl");
  const rdlManifest = fs.readFileSync(
    path.join(rdlProject, `${rdlStem}.rpts`),
    "utf8"
  );
  const sealed = runtimeWasm.pack_reportset(rdlManifest, "{}");
  check(sealed instanceof Uint8Array && sealed.length > 0, "pack_reportset emits .rptz bytes");
  check(runtimeWasm.probe_container(sealed) === true, "probe_container accepts the sealed file");
  const sealedLoaded = JSON.parse(runtimeWasm.load_bytes(sealed));
  check(sealedLoaded.manifest === rdlManifest, "load_bytes keeps the manifest byte-exact");
  const sealedEntries = JSON.parse(runtimeWasm.unpack_container(sealed));
  check(
    sealedEntries.length === 1 && sealedEntries[0].name === "report.rpts",
    "manifest-only sealed file unpacks to the file form"
  );

  console.log("rejection path:");
  const html = new Uint8Array(Buffer.from("<html><body/></html>", "utf8"));
  const wrong = JSON.parse(importWasm.probe_rdl(html));
  check(wrong.isReport === false && typeof wrong.reason === "string", "probe rejects non-report with reason (batch entry would carry the error)");
} finally {
  fs.rmSync(workspace, { recursive: true, force: true });
}

if (failures > 0) {
  console.error(`${failures} check(s) failed`);
  process.exit(1);
}
console.log("All batch checks passed.");