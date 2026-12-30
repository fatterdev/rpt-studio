// Batch workflow smoke tests: drive the vendored wasm facades the same way the
// extension's batchImport/batchConvert commands do (route by extension, import,
// write imports/<stem>/<stem>.rpts + import-report.json, export targets, batch
// report, sealed pack/unpack).
// Fixtures: committed neutral samples under samples/ (missing ones are skipped).
const fs = require("fs");
const os = require("os");
const path = require("path");
const esbuild = require("esbuild");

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

  console.log("batch run model (W3):");
  const batchRunBundle = path.join(workspace, "batchRun.cjs");
  esbuild.buildSync({
    entryPoints: [path.join(__dirname, "..", "src", "batchRun.ts")],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: batchRunBundle,
    logLevel: "silent",
  });
  const batchRun = require(batchRunBundle);
  const uniqueStem = batchRun.assignOutputStems([
    { key: "0", name: "order-summary.rdl", path: path.join(repoRoot, "samples/rdl/order-summary.rdl") },
  ])["0"];
  check(
    uniqueStem === "order-summary",
    "unique source keeps imports/<stem>/<stem>.rpts layout"
  );
  const dupStems = batchRun.assignOutputStems([
    { key: "0", name: "order-summary.rdl", path: path.join(repoRoot, "samples/rdl/order-summary.rdl") },
    { key: "1", name: "order-summary.rdl", path: path.join(repoRoot, "samples/rdl/copy/order-summary.rdl") },
  ]);
  check(
    dupStems["0"] !== dupStems["1"] &&
      /^order-summary-[0-9a-f]{8}$/.test(dupStems["0"]) &&
      /^order-summary-[0-9a-f]{8}$/.test(dupStems["1"]),
    `duplicate stems disambiguated: ${dupStems["0"]} / ${dupStems["1"]}`
  );
  for (const key of ["0", "1"]) {
    const projectDir = path.join(importsDir, dupStems[key]);
    fs.mkdirSync(projectDir, { recursive: true });
    fs.writeFileSync(path.join(projectDir, `${dupStems[key]}.rpts`), rdlManifest);
  }
  check(
    fs.existsSync(path.join(importsDir, dupStems["0"], `${dupStems["0"]}.rpts`)) &&
      fs.existsSync(path.join(importsDir, dupStems["1"], `${dupStems["1"]}.rpts`)),
    "duplicate basenames write two distinct projects (no overwrite)"
  );

  const crystalLedgerPath = path.join(importsDir, stemOf("report.rpt"), "import-report.json");
  const ledger = fs.existsSync(crystalLedgerPath) && JSON.parse(fs.readFileSync(crystalLedgerPath, "utf8")).length > 0
    ? JSON.parse(fs.readFileSync(crystalLedgerPath, "utf8"))
    : JSON.parse(fs.readFileSync(path.join(rdlProject, "import-report.json"), "utf8"));
  const w3SourceName = ledger.length > 0 && fs.existsSync(crystalLedgerPath) && JSON.parse(fs.readFileSync(crystalLedgerPath, "utf8")).length > 0 ? "report.rpt" : "order-summary.rdl";
  const w3SourcePath = w3SourceName === "report.rpt" ? "samples/crystal/report.rpt" : "samples/rdl/order-summary.rdl";
  const breakdown = batchRun.lossBreakdown(ledger);
  const w3RunId = batchRun.makeRunId("convert", new Date("2026-12-23T12:00:00.000Z"), "t001");
  const w3RunDir = path.join(importsDir, "runs", w3RunId);
  const w3StartedAt = "2026-12-23T12:00:00.000Z";
  batchRun.writeRunJsonFile(w3RunDir, {
    schemaVersion: 1,
    id: w3RunId,
    kind: "convert",
    status: "running",
    startedAt: w3StartedAt,
    planned: 2,
    counts: batchRun.emptyRunCounts(),
  });
  const w3Entries = [
    {
      source: w3SourceName,
      sourcePath: w3SourcePath,
      kind: "convert",
      importer: w3SourceName === "report.rpt" ? "crystal" : "rdl",
      exporter: "handlebars",
      ok: true,
      target: `imports/${dupStems["0"]}/export/handlebars/`,
      lossCount: ledger.length,
      losses: breakdown,
      elapsedMs: 12,
    },
    {
      source: w3SourceName,
      sourcePath: w3SourcePath,
      kind: "convert",
      importer: w3SourceName === "report.rpt" ? "crystal" : "rdl",
      exporter: "liquid",
      ok: true,
      target: `imports/${dupStems["1"]}/export/liquid/`,
      lossCount: ledger.length,
      losses: breakdown,
      elapsedMs: 9,
    },
    {
      source: "broken.rpt",
      sourcePath: "legacy/broken.rpt",
      kind: "convert",
      importer: "crystal",
      ok: false,
      error: "not a crystal report",
      elapsedMs: 3,
    },
  ];
  for (const entry of w3Entries) {
    batchRun.appendEntryFile(w3RunDir, entry);
  }
  fs.appendFileSync(path.join(w3RunDir, "entries.jsonl"), '{"source":"cut', "utf8");
  const w3Loaded = batchRun.readRunDir(w3RunDir);
  check(
    w3Loaded.entries.length === 3 && w3Loaded.run && w3Loaded.run.status === "running",
    "incremental JSONL survives a partial run (truncated last line ignored)"
  );
  check(
    w3Loaded.summary.files === 2 &&
      w3Loaded.summary.entries === 3 &&
      w3Loaded.summary.succeeded === 1 &&
      w3Loaded.summary.failed === 1 &&
      w3Loaded.summary.losses === ledger.length &&
      w3Loaded.summary.lossCatalog.reduce((sum, item) => sum + item.count, 0) === ledger.length,
    `summary counts distinct files (${w3Loaded.summary.files}) vs entries (${w3Loaded.summary.entries}) and losses (${w3Loaded.summary.losses})`
  );
  const w3Completed = batchRun.withRunCounts(
    { ...w3Loaded.run, status: "completed", finishedAt: "2026-12-23T12:01:00.000Z" },
    w3Loaded.entries
  );
  batchRun.writeRunJsonFile(w3RunDir, w3Completed);
  const w3Legacy = batchRun.legacyBatchReport(w3Completed, w3Loaded.entries);
  check(
    w3Legacy.startedAt === w3StartedAt &&
      w3Legacy.finishedAt === "2026-12-23T12:01:00.000Z" &&
      w3Legacy.entries.length === 3 &&
      w3Legacy.entries.every((entry) => typeof entry.source === "string" && typeof entry.ok === "boolean"),
    "legacy batch-*-report.json projection stays compatible"
  );
  const w3Resume = batchRun.resumeFromDir(w3RunDir);
  check(
    w3Resume.sources.length === 1 &&
      w3Resume.sources[0] === w3SourcePath &&
      w3Resume.entries.length === 2 &&
      w3Resume.targets.includes(`imports/${dupStems["0"]}/export/handlebars/`),
    "resume skip list exposes completed source/target/entry keys"
  );
  check(
    w3Loaded.summary.lossCatalog.length === breakdown.length &&
      w3Loaded.summary.lossCatalog.every(
        (bucket) => bucket.count === breakdown.find((item) => item.catalogId === bucket.catalogId && item.status === bucket.status).count
      ),
    "loss catalog aggregation matches the imported ledger breakdown"
  );

  console.log("rejection path:");
  const html = new Uint8Array(Buffer.from("<html><body/></html>", "utf8"));
  const wrong = JSON.parse(importWasm.probe_rdl(html));
  check(wrong.isReport === false && typeof wrong.reason === "string", "probe rejects non-report with reason (batch entry would carry the error)");
} finally {
  fs.rmSync(workspace, { recursive: true, force: true });
}

async function testBatchWorker() {
  console.log("batch worker isolation (W3 hardening):");
  const extRoot = path.join(__dirname, "..");
  const workerBundle = path.join(os.tmpdir(), `rpt-batch-worker-${process.pid}-${Date.now()}.cjs`);
  try {
    esbuild.buildSync({
      entryPoints: [path.join(extRoot, "src", "batchWorker.ts")],
      bundle: true,
      format: "cjs",
      platform: "node",
      outfile: workerBundle,
      logLevel: "silent",
    });
    const batchWorker = require(workerBundle);

    check(
      batchWorker.DEFAULT_BATCH_TIMEOUT_MS === 30000 &&
        batchWorker.resolveBatchTimeoutMs(undefined, {}) === 30000,
      "default per-file timeout is 30000 ms"
    );
    check(
      batchWorker.resolveBatchTimeoutMs(5000, {}) === 5000 &&
        batchWorker.resolveBatchTimeoutMs(undefined, { RPT_STUDIO_BATCH_TIMEOUT_MS: "1234" }) === 1234 &&
        batchWorker.resolveBatchTimeoutMs(5000, { RPT_STUDIO_BATCH_TIMEOUT_MS: "1234" }) === 1234 &&
        batchWorker.resolveBatchTimeoutMs("bad", {}) === 30000 &&
        batchWorker.resolveBatchTimeoutMs(undefined, { RPT_STUDIO_BATCH_TIMEOUT_MS: "nope" }) === 30000,
      "timeout resolves env override, config value and invalid fallback"
    );
    check(
      batchWorker.isBatchWorkerSupported(extRoot, {}) === true &&
        batchWorker.isBatchWorkerSupported(path.join(os.tmpdir(), "missing-ext-root"), {}) === false &&
        batchWorker.isBatchWorkerSupported(extRoot, { RPT_STUDIO_BATCH_WORKER: "0" }) === false,
      "worker availability checks vendored wasm path and opt-out env"
    );
    check(
      JSON.stringify(
        batchWorker.workerExecArgv([
          "--inspect-brk=127.0.0.1:55643",
          "--inspect=9229",
          "--inspect-port=0",
          "--max-old-space-size=4096",
          "--trace-warnings",
        ])
      ) === JSON.stringify(["--max-old-space-size=4096", "--trace-warnings"]),
      "worker execArgv strips inherited inspector flags (F5 --inspect-brk) but keeps other flags"
    );

    const fixture = path.join(repoRoot, "samples/rdl/order-summary.rdl");
    if (fs.existsSync(fixture)) {
      const bytes = new Uint8Array(fs.readFileSync(fixture));
      const worker = new batchWorker.BatchImportWorker({ extensionPath: extRoot });
      try {
        const response = await worker.importFile({
          importerId: "rdl",
          bytes,
          sourceName: "order-summary.rdl",
          timeoutMs: 30000,
        });
        check(
          response.ok === true && response.importerId === "rdl" && typeof response.resultJson === "string",
          "worker loads vendored rpt-import wasm and returns import result JSON"
        );
        const parsed = JSON.parse(response.resultJson);
        assertProjectIr(parsed.ir, "worker rdl ir");
        const direct = JSON.parse(importWasm.import_rdl(bytes, "order-summary.rdl"));
        check(
          JSON.stringify(parsed) === JSON.stringify(direct),
          "worker import result matches direct wasm import"
        );
        const probed = await worker.probeImporters({
          importerIds: ["crystal", "rdl", "jrxml", "birt", "frx", "mrt", "repx"],
          bytes,
          timeoutMs: 30000,
        });
        check(
          probed.ok === true && probed.importerId === "rdl",
          "worker probe routing selects the RDL importer"
        );
        const htmlBytes = new Uint8Array(Buffer.from("<html><body/></html>", "utf8"));
        const rejected = await worker.importFile({
          importerId: "rdl",
          bytes: htmlBytes,
          sourceName: "not-a-report.rdl",
          timeoutMs: 30000,
        });
        check(
          rejected.ok === false &&
            rejected.kind === "not-report" &&
            typeof rejected.probe?.reason === "string",
          "worker reports a non-report input with its probe reason"
        );
      } finally {
        worker.dispose();
      }
    } else {
      console.log("  skip  worker fixture import (samples/rdl/order-summary.rdl missing)");
    }

    // Synthetic hanging importer: worker sends ready then blocks forever on
    // the first job. The per-file timeout must terminate it and reject with a
    // clear timeout error without hanging the test process.
    const hanging = new batchWorker.BatchImportWorker({
      extensionPath: extRoot,
      workerScript:
        'const { parentPort } = require("node:worker_threads");' +
        'parentPort.postMessage({ type: "ready" });' +
        'parentPort.on("message", () => { while (true) {} });',
    });
    const startedAt = Date.now();
    let timeoutError;
    try {
      await hanging.importFile({
        importerId: "rdl",
        bytes: new Uint8Array([1, 2, 3]),
        sourceName: "hang.rdl",
        timeoutMs: 150,
      });
    } catch (err) {
      timeoutError = err;
    }
    const elapsed = Date.now() - startedAt;
    check(
      timeoutError instanceof batchWorker.BatchWorkerTimeoutError &&
        /timed out after 150 ms/.test(timeoutError.message),
      `hanging worker rejects with a clear timeout error (${timeoutError?.message ?? "no error"})`
    );
    check(
      elapsed >= 100 && elapsed < 5000,
      `timeout terminates the hanging worker promptly (${elapsed} ms)`
    );
    hanging.dispose();

    // Worker that cannot load the wasm: surfaced as unavailable so batch.ts
    // can fall back to the in-process importer.
    const broken = new batchWorker.BatchImportWorker({
      extensionPath: extRoot,
      workerScript:
        'const { parentPort } = require("node:worker_threads");' +
        'parentPort.postMessage({ type: "init-error", error: "synthetic load failure" });',
    });
    let unavailableError;
    try {
      await broken.importFile({
        importerId: "rdl",
        bytes: new Uint8Array([1]),
        sourceName: "broken.rdl",
        timeoutMs: 2000,
      });
    } catch (err) {
      unavailableError = err;
    }
    check(
      unavailableError instanceof batchWorker.BatchWorkerUnavailableError &&
        /synthetic load failure/.test(unavailableError.message),
      "worker init failure is reported as unavailable for fallback"
    );
    broken.dispose();

    // Cancellation aborts an in-flight request immediately.
    const abortable = new batchWorker.BatchImportWorker({
      extensionPath: extRoot,
      workerScript:
        'const { parentPort } = require("node:worker_threads");' +
        'parentPort.postMessage({ type: "ready" });' +
        'parentPort.on("message", () => {});',
    });
    const pending = abortable.importFile({
      importerId: "rdl",
      bytes: new Uint8Array([1]),
      sourceName: "cancel.rdl",
      timeoutMs: 5000,
    });
    setTimeout(() => abortable.abortPending(), 25);
    let abortError;
    try {
      await pending;
    } catch (err) {
      abortError = err;
    }
    check(
      abortError instanceof batchWorker.BatchWorkerAbortedError,
      "abortPending rejects the active request and terminates the worker"
    );
    abortable.dispose();
    let disposedError;
    try {
      await abortable.importFile({
        importerId: "rdl",
        bytes: new Uint8Array([1]),
        sourceName: "after-dispose.rdl",
        timeoutMs: 100,
      });
    } catch (err) {
      disposedError = err;
    }
    check(
      disposedError instanceof batchWorker.BatchWorkerUnavailableError,
      "a disposed worker refuses further requests"
    );
  } finally {
    fs.rmSync(workerBundle, { force: true });
  }
}

testBatchWorker().then(
  () => {
    if (failures > 0) {
      console.error(`${failures} check(s) failed`);
      process.exit(1);
    }
    console.log("All batch checks passed.");
  },
  (err) => {
    console.error(err);
    process.exit(1);
  }
);