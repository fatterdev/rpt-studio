// PR11 save/load matrix (D018): folder (file), container and sealed `.rptz`
// forms × open / save / revert / undo / redo × clean / dirty / external change.
//
// The test drives the real `reportsetCore` + `designerDocument` modules over
// the real Node filesystem adapter (`reportsetNodeFs`), with a fault-injecting
// wrapper for the atomic-write and crash-recovery rows. Assertions:
// - no data loss (the previous document survives every failed write);
// - no partial write (every reportset file is temp + rename);
// - byte-stable round-trips (manifest preserved, `.rptz` reproducible);
// - external changes are explicit (clean reload / dirty ask / revert / keep);
// - a killed process leaves the canonical file intact and only an inert temp.
const fs = require("fs");
const os = require("os");
const path = require("path");
const { spawnSync } = require("child_process");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");

function bundle(entry, name, options = {}) {
  const out = path.join(os.tmpdir(), name);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, "src", entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: out,
    logLevel: "silent",
    ...options,
  });
  return out;
}

const pathsPath = bundle("reportsetPaths.ts", "rpt-pr11-reportset-paths.js");
const irPath = bundle("ir.ts", "rpt-pr11-ir.js");
const fsPath = bundle("reportsetNodeFs.ts", "rpt-pr11-node-fs.js");
const corePath = path.join(os.tmpdir(), "rpt-pr11-reportset-core.js");
esbuild.buildSync({
  stdin: {
    contents:
      'export * from "./reportsetCore"; export * as coreWasm from "./coreWasm";',
    resolveDir: path.join(extRoot, "src"),
    sourcefile: "pr11-core-entry.ts",
    loader: "ts",
  },
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: corePath,
  logLevel: "silent",
});
const documentPath = bundle(
  "designerDocument.ts",
  "rpt-pr11-designer-document.js",
  { alias: { vscode: path.join(__dirname, "vscode-stub.cjs") } }
);

const core = require(corePath);
const paths = require(pathsPath);
const irMod = require(irPath);
const nodeFs = require(fsPath);
const coreWasm = core.coreWasm;
const { DesignerDocument, reconcileAction } = require(documentPath);

coreWasm.initCoreWasm(extRoot);
const wasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};
const clone = (value) => JSON.parse(JSON.stringify(value));

const PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const PNG_BYTES = Buffer.from(PNG_BASE64, "base64");

// ── helpers ──────────────────────────────────────────────────────────────────
function reportsetRef(form, ws) {
  if (form === "file") {
    return { id: "orders", form: "file", rootPath: ws, manifestPath: `${ws}/orders.rpts` };
  }
  if (form === "container") {
    return {
      id: "orders",
      form: "container",
      rootPath: `${ws}/orders.rpts`,
      manifestPath: `${ws}/orders.rpts/orders.rpts`,
    };
  }
  return { id: "orders", form: "sealed", rootPath: ws, sealedPath: `${ws}/orders.rptz` };
}

function documentIr(name, withImage) {
  const ir = irMod.blankIr();
  ir.meta.name = name;
  ir.document.children.push({
    id: "title",
    kind: "text",
    text: "Order summary",
    frame: { x: 0, y: 0, width: 100, height: 10 },
  });
  if (withImage) {
    ir.document.children.push({
      id: "logo",
      kind: "image",
      label: "Company Logo.PNG",
      image: { source: "assets/logo.png", fit: "contain" },
      frame: { x: 0, y: 12, width: 40, height: 20 },
    });
  }
  return ir;
}

function canonicalPath(ref) {
  return ref.sealedPath ?? ref.manifestPath;
}

function readCanonical(ref) {
  return fs.readFileSync(canonicalPath(ref));
}

function tempFiles(dir) {
  if (!fs.existsSync(dir)) return [];
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return tempFiles(full);
    return entry.name.includes(".tmp-") ? [full] : [];
  });
}

/** The real Node adapter with deterministic injected failures. */
function makeFs(inject = {}) {
  const base = nodeFs.nodeReportsetFs();
  const calls = [];
  return {
    calls,
    readFile: (p) => base.readFile(p),
    mkdir: (p) => base.mkdir(p),
    readdir: (p) => base.readdir(p),
    stat: (p) => base.stat(p),
    delete: (p, o) => base.delete(p, o),
    async writeFile(p, bytes) {
      calls.push({ op: "write", path: p });
      if (inject.write && inject.write(p)) {
        throw new Error("injected write failure");
      }
      return base.writeFile(p, bytes);
    },
    async rename(from, to) {
      calls.push({ op: "rename", from, to });
      if (inject.rename && inject.rename(from, to)) {
        throw new Error("injected rename failure");
      }
      return base.rename(from, to);
    },
  };
}

function createFixture(fsAdapter, ref, manifestText, ir, options = {}) {
  const ws = ref.rootPath;
  if (ref.form === "file") {
    fs.mkdirSync(ws, { recursive: true });
    fs.writeFileSync(ref.manifestPath, manifestText);
    return;
  }
  if (ref.form === "container") {
    fs.mkdirSync(path.join(ref.rootPath, "assets"), { recursive: true });
    fs.writeFileSync(ref.manifestPath, manifestText);
    fs.writeFileSync(path.join(ref.rootPath, "assets", "logo.png"), PNG_BYTES);
    fs.writeFileSync(
      path.join(ref.rootPath, "sample-data.json"),
      `${JSON.stringify({ customer: { name: "Ada" } }, null, 2)}\n`
    );
    return;
  }
  const files = {
    "sample-data.json": Buffer.from(
      `${JSON.stringify({ customer: { name: "Ada" } }, null, 2)}\n`,
      "utf8"
    ).toString("base64"),
    "assets/logo.png": PNG_BASE64,
  };
  const bytes = wasm.pack_reportset(manifestText, JSON.stringify(files));
  fs.mkdirSync(ws, { recursive: true });
  fs.writeFileSync(ref.sealedPath, bytes);
}

/** Writes a whole external reportset (the sealed form needs real container
 * bytes, never a raw manifest). */
function writeExternal(ref, manifestText) {
  if (ref.form === "sealed") {
    const files = {
      "sample-data.json": Buffer.from(
        `${JSON.stringify({ customer: { name: "Ada" } }, null, 2)}\n`,
        "utf8"
      ).toString("base64"),
      "assets/logo.png": PNG_BASE64,
    };
    fs.writeFileSync(ref.sealedPath, wasm.pack_reportset(manifestText, JSON.stringify(files)));
    return;
  }
  fs.writeFileSync(ref.manifestPath, manifestText);
}

function documentIo(fsAdapter) {
  return {
    load: (ref) => core.loadReportsetCore(fsAdapter, ref),
    save: (ref, ir, assets, sampleData, manifestText) =>
      core.saveReportsetCore(fsAdapter, ref, ir, assets, sampleData, manifestText),
    pack: (ref, ir, assets, sampleData, manifestText) =>
      core.packReportsetCore(fsAdapter, ref, ir, assets, sampleData, manifestText),
    canonical: (ir) => wasm.write_report(JSON.stringify(ir)),
  };
}

function thrown(fn) {
  try {
    fn();
    return undefined;
  } catch (err) {
    return err;
  }
}

async function thrownAsync(promise) {
  try {
    await promise;
    return undefined;
  } catch (err) {
    return err;
  }
}

// ── the matrix ───────────────────────────────────────────────────────────────
async function runForm(form) {
  console.log(`\n${form} form:`);
  const ws = fs.mkdtempSync(path.join(os.tmpdir(), `rpt-pr11-${form}-`));
  try {
    const ref = reportsetRef(form, ws);
    const withImage = form !== "file";
    const ir = documentIr(`${form} fixture`, withImage);
    const manifestText = wasm.write_report(JSON.stringify(ir));
    const disk = makeFs();
    createFixture(disk, ref, manifestText, ir);

    // open
    const loaded = await core.loadReportsetCore(disk, ref);
    check("open: IR name", loaded.ir.meta.name === `${form} fixture`);
    check("open: manifest text is byte-exact", loaded.manifestText === manifestText);
    check("open: not migrated", loaded.migrated === false);
    if (withImage) {
      check(
        "open: image bytes",
        loaded.assets["assets/logo.png"] === PNG_BASE64
      );
      check("open: sample data", loaded.sampleData?.customer?.name === "Ada");
    }

    // clean save is byte-stable and idempotent
    const original = readCanonical(ref);
    await core.saveReportsetCore(
      disk,
      ref,
      loaded.ir,
      loaded.assets,
      loaded.sampleData,
      loaded.manifestText
    );
    check("clean save: canonical bytes unchanged", readCanonical(ref).equals(original));
    await core.saveReportsetCore(
      disk,
      ref,
      loaded.ir,
      loaded.assets,
      loaded.sampleData,
      loaded.manifestText
    );
    check("clean save: second save is byte-identical", readCanonical(ref).equals(original));
    const reloaded = await core.loadReportsetCore(disk, ref);
    check("clean save: reload manifest is exact", reloaded.manifestText === manifestText);

    // the document model: edit, undo, redo, save
    const document = new DesignerDocument(
      { fsPath: canonicalPath(ref), toString: () => `file:///${canonicalPath(ref)}` },
      ref,
      loaded,
      documentIo(disk)
    );
    const before = clone(document.ir);
    const after = clone(document.ir);
    after.meta.name = "Edited";
    const undoEvents = [];
    document.onDidChangeCustomDocument((event) => undoEvents.push(event));
    document.applyEdit(before, after, "Rename");
    check("dirty: edit marks dirty", document.dirty === true);
    check("undo/redo: one edit event", undoEvents.length === 1);
    undoEvents[0].undo();
    check("undo: IR restored", document.ir.meta.name === `${form} fixture`);
    check("undo: dirty clears at the save point", document.dirty === false);
    undoEvents[0].redo();
    check("redo: IR re-applied", document.ir.meta.name === "Edited");
    check("redo: dirty returns", document.dirty === true);

    // save the dirty document: the canonical writer, then a reload
    await document.save();
    check("save: dirty clears", document.dirty === false);
    const saved = await core.loadReportsetCore(disk, ref);
    check("save: edited IR is on disk", saved.ir.meta.name === "Edited");
    check(
      "save: manifest is canonical",
      saved.manifestText === wasm.write_report(JSON.stringify(saved.ir))
    );

    // revert: a dirty edit is discarded by an explicit reload
    const draft = clone(document.ir);
    draft.meta.name = "Draft";
    document.applyEdit(clone(document.ir), draft, "Draft");
    await document.reload();
    check("revert: disk IR restored", document.ir.meta.name === "Edited");
    check("revert: dirty clears", document.dirty === false);

    // external change, clean document: reload follows the disk
    const external = documentIr("External", withImage);
    const externalText = wasm.write_report(JSON.stringify(external));
    writeExternal(ref, externalText);
    await document.reload();
    check("external/clean: reload follows the disk", document.ir.meta.name === "External");

    // external change, dirty document + keep: the in-memory edit wins only on
    // an explicit save (never silently).
    const mine = clone(document.ir);
    mine.meta.name = "Mine";
    document.applyEdit(clone(document.ir), mine, "Mine");
    const external2 = wasm.write_report(JSON.stringify(documentIr("External2", withImage)));
    writeExternal(ref, external2);
    check(
      "external/dirty keep: in-memory edits stay",
      document.ir.meta.name === "Mine" && document.dirty === true
    );
    await document.save();
    const kept = await core.loadReportsetCore(disk, ref);
    check("external/dirty keep: explicit save overwrites", kept.ir.meta.name === "Mine");

    // external change, dirty document + revert: the disk version replaces the
    // draft (the provider prompt is pinned by reconcileAction below).
    const draft2 = clone(document.ir);
    draft2.meta.name = "Draft2";
    document.applyEdit(clone(document.ir), draft2, "Draft2");
    const external3 = wasm.write_report(JSON.stringify(documentIr("External3", withImage)));
    writeExternal(ref, external3);
    await document.reload();
    check("external/dirty revert: disk version wins", document.ir.meta.name === "External3");
    check("external/dirty revert: dirty clears", document.dirty === false);

    // a corrupt external change must fail loudly and keep the live document
    fs.writeFileSync(canonicalPath(ref), "{ not a report");
    const corrupt = await thrownAsync(document.reload());
    check("external/corrupt: reload throws", corrupt !== undefined);
    check(
      "external/corrupt: the live document is untouched",
      document.ir.meta.name === "External3" && document.dirty === false
    );
    writeExternal(ref, external3);

    // ── unknown properties (D020 / WP40) ─────────────────────────────────────
    // The reader warns, the document exposes the paths, and the save gate is an
    // explicit acknowledgement (the writer emits the closed v2 shape).
    const withUnknown = JSON.parse(external3);
    withUnknown.future = { feature: true };
    writeExternal(ref, JSON.stringify(withUnknown));
    const unknownLoaded = await core.loadReportsetCore(disk, ref);
    check(
      "unknown: the reader warns (property.unknown)",
      unknownLoaded.warnings.some((finding) => finding.code === "property.unknown")
    );
    const unknownDocument = new DesignerDocument(
      { fsPath: canonicalPath(ref), toString: () => `file:///${canonicalPath(ref)}` },
      ref,
      unknownLoaded,
      documentIo(disk)
    );
    check(
      "unknown: the document exposes the property paths",
      unknownDocument.unknownProperties.length === 1 &&
        unknownDocument.unknownProperties[0] === "/future",
      JSON.stringify(unknownDocument.unknownProperties)
    );
    unknownDocument.acknowledgeUnknownProperties();
    check(
      "unknown: the acknowledgement clears the save gate",
      unknownDocument.unknownProperties.length === 0
    );
    writeExternal(ref, external3);

    // ── atomicity: an injected temp write failure ────────────────────────────
    const snapshot = readCanonical(ref);
    const failWrite = makeFs({ write: (p) => p.includes(".tmp-") });
    const writeError = await thrownAsync(
      core.saveReportsetCore(failWrite, ref, document.ir, document.assets, document.sampleData)
    );
    check(
      "atomic: a failed temp write is a typed ReportsetWriteError",
      writeError instanceof core.ReportsetWriteError && writeError.stage === "write"
    );
    check("atomic: the previous document survives", readCanonical(ref).equals(snapshot));
    check("atomic: no temp is left after a failed write", tempFiles(ws).length === 0);

    // ── atomicity: an injected rename failure ────────────────────────────────
    const failRename = makeFs({ rename: () => true });
    const renameError = await thrownAsync(
      core.saveReportsetCore(failRename, ref, document.ir, document.assets, document.sampleData)
    );
    check(
      "atomic: a failed rename is a typed ReportsetWriteError",
      renameError instanceof core.ReportsetWriteError && renameError.stage === "rename"
    );
    check("atomic: the previous document survives a rename failure", readCanonical(ref).equals(snapshot));
    check("atomic: no temp is left after a failed rename", tempFiles(ws).length === 0);

    // ── container commit point: companions first, manifest last ──────────────
    if (form === "container") {
      const newer = documentIr("Newer", true);
      const newerManifest = wasm.write_report(JSON.stringify(newer));
      const failManifestRename = makeFs({
        rename: (from, to) => to === ref.manifestPath && from.includes(".tmp-"),
      });
      const error = await thrownAsync(
        core.saveReportsetCore(
          failManifestRename,
          ref,
          newer,
          { "assets/logo.png": PNG_BASE64 },
          { customer: { name: "Globex" } },
          newerManifest
        )
      );
      check("container: manifest commit failure is loud", error !== undefined);
      check(
        "container: the previous manifest is intact",
        fs.readFileSync(ref.manifestPath, "utf8") === external3
      );
      check(
        "container: companions are complete, never partial",
        fs.readFileSync(path.join(ref.rootPath, "assets", "logo.png")).equals(PNG_BYTES) &&
          JSON.parse(fs.readFileSync(path.join(ref.rootPath, "sample-data.json"), "utf8")).customer
            .name === "Globex"
      );
      check("container: no temp is left", tempFiles(ws).length === 0);
    }

    // ── the file form refuses external assets without touching the disk ──────
    if (form === "file") {
      const withAsset = clone(document.ir);
      withAsset.document.children.push({
        id: "logo",
        kind: "image",
        image: { source: "assets/logo.png" },
        frame: { x: 0, y: 20, width: 40, height: 20 },
      });
      const before = readCanonical(ref);
      const error = await thrownAsync(
        core.saveReportsetCore(disk, ref, withAsset, {}, undefined)
      );
      check("file form: a path asset fails loudly", error !== undefined);
      check("file form: the manifest is untouched", readCanonical(ref).equals(before));
    }

    // ── crash recovery: kill the process between the temp write and rename ──
    const crashIr = documentIr("Crash", withImage);
    const crashText = wasm.write_report(JSON.stringify(crashIr));
    const beforeCrash = readCanonical(ref);
    const input = path.join(ws, ".pr11-crash-input.json");
    fs.writeFileSync(
      input,
      JSON.stringify({
        ref,
        ir: crashIr,
        manifestText: crashText,
        assets: withImage ? { "assets/logo.png": PNG_BASE64 } : {},
      })
    );
    const child = path.join(ws, ".pr11-crash-child.js");
    fs.writeFileSync(
      child,
      `const core = require(${JSON.stringify(corePath)});
const nodeFs = require(${JSON.stringify(fsPath)});
core.coreWasm.initCoreWasm(${JSON.stringify(extRoot)});
const input = JSON.parse(require("fs").readFileSync(process.argv[2], "utf8"));
const base = nodeFs.nodeReportsetFs();
const failing = Object.assign({}, base, {
  rename: async () => { process.exit(9); },
});
core
  .saveReportsetCore(failing, input.ref, input.ir, input.assets, undefined, input.manifestText)
  .then(() => process.exit(0), (err) => { console.error(err); process.exit(1); });
`
    );
    const result = spawnSync(process.execPath, [child, input], { encoding: "utf8" });
    check(
      "crash: the child was killed mid-save",
      result.status === 9,
      `status ${result.status}${result.stderr ? `: ${result.stderr.trim()}` : ""}`
    );
    check("crash: the previous document is intact", readCanonical(ref).equals(beforeCrash));
    const leftovers = tempFiles(ws);
    check("crash: the temp file is the only leftover", leftovers.length === 1);
    check(
      "crash: the temp name is the documented hidden sibling",
      leftovers.length === 1 && /\.tmp-\d+-\d+$/.test(leftovers[0])
    );
    const scanned = await core.scanReportsetPathsCore(disk, ws);
    check(
      "crash: the scanner ignores the leftover temp",
      scanned.length === 1 && scanned[0].form === form
    );
    // An unpack/promote backup folder is also inert: hidden directories are
    // never reportset roots, so a crash leftover cannot become a phantom.
    const backupDir = path.join(ws, ".orders.rpts.backup-999-1");
    fs.mkdirSync(backupDir, { recursive: true });
    fs.writeFileSync(path.join(backupDir, "orders.rpts"), manifestText);
    const scannedWithBackup = await core.scanReportsetPathsCore(disk, ws);
    check(
      "crash: a leftover backup folder is not a phantom reportset",
      scannedWithBackup.length === 1,
      `${scannedWithBackup.length} candidates`
    );
    fs.rmSync(backupDir, { recursive: true, force: true });
    const recovered = await core.saveReportsetCore(
      disk,
      ref,
      document.ir,
      document.assets,
      document.sampleData
    );
    check("crash: a later save succeeds", recovered.writtenPath === canonicalPath(ref));
    if (leftovers.length > 0) {
      fs.rmSync(leftovers[0], { force: true });
    }
    check("crash: the stale temp is removable without touching the document", readCanonical(ref).length > 0);

    document.dispose();
  } finally {
    fs.rmSync(ws, { recursive: true, force: true });
  }
}

// ── the conflict policy is pure and pinned ───────────────────────────────────
function conflictPolicy() {
  console.log("\nexternal-change policy:");
  check("clean document reloads silently", reconcileAction(false) === "reload");
  check("dirty document asks", reconcileAction(true) === "ask");
  check("dirty + revert reloads", reconcileAction(true, "revert") === "reload");
  check("dirty + keep keeps the edits", reconcileAction(true, "keep") === "keep");
  check(
    "a clean document never asks, even with a choice",
    reconcileAction(false, "keep") === "reload"
  );
}

async function main() {
  await runForm("file");
  await runForm("container");
  await runForm("sealed");
  conflictPolicy();
}

main().then(
  () => {
    if (failures > 0) {
      console.error(`\n${failures} check(s) failed.`);
      process.exit(1);
    }
    console.log("\nAll save/load matrix checks passed.");
  },
  (err) => {
    console.error(err);
    process.exit(1);
  }
);
