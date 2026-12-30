// WP28a custom-document tests: the document model owns one IR snapshot per
// canvas op, fires one edit event with before/after undo/redo closures,
// broadcasts to every attached view, and delegates save/reload/backup to the
// injected reportset I/O. `vscode` is aliased to a tiny EventEmitter stub.
const path = require("path");
const os = require("os");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");
const stub = path.join(__dirname, "vscode-stub.cjs");

function bundle() {
  const out = path.join(os.tmpdir(), "rpt-designer-document.js");
  esbuild.buildSync({
    stdin: {
      contents: 'export * as document from "./designerDocument";',
      resolveDir: path.join(extRoot, "src"),
      sourcefile: "test-designer-document-entry.ts",
      loader: "ts",
    },
    bundle: true,
    format: "cjs",
    platform: "node",
    alias: { vscode: stub },
    outfile: out,
    logLevel: "silent",
  });
  return require(out);
}

const { document: docModule } = bundle();

let failures = 0;
const check = (name, cond) => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}`);
  if (!cond) failures++;
};
const clone = (value) => JSON.parse(JSON.stringify(value));

async function main() {
const irA = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "A" },
  fields: [],
  document: { id: "root", kind: "section", children: [] },
  losses: [],
  decisions: [],
  totals: [],
};
const irB = { ...clone(irA), meta: { name: "B" } };

const loaded = {
  ref: { id: "orders", form: "container", root: "root/orders.rpts", manifest: "root/orders.rpts/orders.rpts" },
  ir: clone(irA),
  assets: { "assets/logo.png": "AA==" },
  sampleData: { customer: { name: "Ada" } },
  manifestText: '{"loaded":true}',
  warnings: [],
  migrated: false,
};

let savedCall;
let loadedCall;
let packedCall;
const io = {
  load: async (ref) => {
    loadedCall = ref;
    return {
      ...loaded,
      ref,
      ir: clone(irA),
      manifestText: '{"reloaded":true}',
    };
  },
  save: async (ref, ir, assets, sampleData, manifestText) => {
    savedCall = { ref, ir: clone(ir), assets, sampleData, manifestText };
    return { ref: { ...ref, id: "orders-saved" }, written: { fsPath: "written" } };
  },
  pack: async (ref, ir, assets, sampleData, manifestText) => {
    packedCall = { ref, ir: clone(ir), assets, sampleData, manifestText };
    return new Uint8Array([82, 80, 84, 90]);
  },
  canonical: (ir) => JSON.stringify(ir),
};

const uri = { fsPath: "root/orders.rpts/orders.rpts", toString: () => "file:///root/orders.rpts/orders.rpts" };
const document = new docModule.DesignerDocument(uri, loaded.ref, loaded, io);

console.log("document state:");
check("initial IR comes from the load", document.ir.meta.name === "A");
check("initial assets/sample data come from the load", document.assets["assets/logo.png"] === "AA==" && document.sampleData.customer.name === "Ada");
check("initial manifest text is preserved", document.manifestText === '{"loaded":true}');
check("new document is clean", document.dirty === false);

const events = [];
const view = {
  acceptDocumentIr: (ir) => events.push({ type: "ir", name: ir.meta.name }),
  acceptDocumentState: (state) =>
    events.push({ type: "state", name: state.ir.meta.name, ref: state.reportset.id }),
  acceptSampleData: (sample, projectSample) =>
    events.push({ type: "sample", name: sample?.customer?.name, project: projectSample?.project }),
};
document.attach(view);
check("attach counts the view", document.viewCount() === 1);

console.log("edit events:");
const edits = [];
const subscription = document.onDidChangeCustomDocument((event) => edits.push(event));
document.applyEdit(clone(irA), clone(irB), "Insert Field");
check("the document takes the new snapshot", document.ir.meta.name === "B");
check("the edit marks the document dirty", document.dirty === true);
check("every view receives the new IR", events.some((e) => e.type === "ir" && e.name === "B"));
check("one edit event fires", edits.length === 1);
check("the edit carries a label and the document", edits[0].label === "Insert Field" && edits[0].document === document);

edits[0].undo();
check("undo restores the before snapshot", document.ir.meta.name === "A");
check("undo broadcasts to the views", events.filter((e) => e.type === "ir").some((e) => e.name === "A"));
check("undo back to the save point clears the host dirty flag", document.dirty === false);
edits[0].redo();
check("redo restores the after snapshot", document.ir.meta.name === "B");
check("redo marks the document dirty again", document.dirty === true);

console.log("sample data / state:");
document.setSampleData({ customer: { name: "Globex" } });
check("sample data updates the document", document.sampleData.customer.name === "Globex");
check("sample data broadcasts to the views", events.some((e) => e.type === "sample" && e.name === "Globex"));

document.applyState(
  {
    reportset: { ...loaded.ref, id: "orders2" },
    ir: clone(irA),
    assets: {},
    sampleData: undefined,
    manifestText: '{"converted":true}',
  },
  false
);
check("applyState replaces the ref/IR/assets", document.reportset.id === "orders2" && document.ir.meta.name === "A");
check("applyState clears dirty by default", document.dirty === false);
check("applyState broadcasts the whole state", events.some((e) => e.type === "state" && e.ref === "orders2"));
check("applyState keeps the new manifest text", document.manifestText === '{"converted":true}');

console.log("save / reload / backup:");
document.applyEdit(clone(irA), clone(irB), "Edit");
const dirtyBytes = await document.backup();
check(
  "a dirty backup packs the live IR JSON (draft-safe)",
  JSON.parse(packedCall.manifestText).meta.name === "B"
);
check("the dirty backup returns bytes", dirtyBytes.length === 4);
const saved = await document.save();
check("save delegates to the reportset I/O", savedCall.ir.meta.name === "B" && savedCall.ref.id === "orders2");
check("save clears dirty", document.dirty === false);
check("save updates the ref from the I/O result", document.reportset.id === "orders-saved");
check("save stores the canonical manifest text", document.manifestText === JSON.stringify(irB));
check("save returns the written result", saved.ref.id === "orders-saved");

await document.reload();
check("reload delegates to the reportset I/O", loadedCall.id === "orders-saved");
check("reload replaces the IR", document.ir.meta.name === "A");
check("reload restores the manifest text", document.manifestText === '{"reloaded":true}');
check("reload clears dirty", document.dirty === false);

const bytes = await document.backup();
check("backup delegates to the packer", packedCall.ref.id === "orders-saved" && packedCall.ir.meta.name === "A");
check("a clean backup keeps the exact manifest text", packedCall.manifestText === '{"reloaded":true}');
check("backup returns the packed bytes", bytes.length === 4 && bytes[0] === 82);

// A migrated legacy document must never write its v1 text into the promoted
// canonical file, even when the user saves without edits.
const legacyDoc = new docModule.DesignerDocument(
  uri,
  loaded.ref,
  { ...loaded, migrated: true, manifestText: '{"schemaVersion":"1"}' },
  io
);
await legacyDoc.save();
check("a migrated clean save canonicalizes the legacy text", savedCall.manifestText === undefined);
legacyDoc.dispose();

// A clean v2 save preserves the exact bytes, including a second save with no
// edits (the packer's byte-exactness contract).
const cleanDoc = new docModule.DesignerDocument(
  uri,
  loaded.ref,
  { ...loaded, manifestText: '{"raw":true}' },
  io
);
await cleanDoc.save();
check(
  "a clean save preserves the exact manifest text",
  savedCall.manifestText === '{"raw":true}' && cleanDoc.manifestText === '{"raw":true}'
);
cleanDoc.dispose();

console.log("linked project models (D021):");
const linkedModel = {
  version: 1,
  root: { name: "ReportDataSet", kind: "object", children: [{ name: "id", kind: "number" }] },
};
const linkedSourceIr = {
  ...clone(irA),
  dataSources: [{ id: "s1", kind: "sql", modelRef: "shared" }],
};
const materializedIr = {
  ...clone(irA),
  dataSources: [{ id: "s1", kind: "sql", model: linkedModel }],
};
const linkedLoaded = {
  ...loaded,
  ir: clone(materializedIr),
  sourceIr: clone(linkedSourceIr),
  projectSample: { project: true },
  manifestText: '{"linked":true}',
};
const linkedDoc = new docModule.DesignerDocument(uri, loaded.ref, linkedLoaded, io);
check("linked document knows its source is linked", linkedDoc.hasLinkedModelRefs() === true);
check(
  "workspaceIr restores modelRef and drops the materialized inline model",
  linkedDoc.workspaceIr().dataSources[0].modelRef === "shared" &&
    linkedDoc.workspaceIr().dataSources[0].model === undefined &&
    linkedDoc.ir.dataSources[0].model?.version === 1
);
const linkedEdited = clone(materializedIr);
linkedEdited.meta.name = "Linked edited";
linkedDoc.applyEdit(clone(materializedIr), linkedEdited, "Edit linked");
await linkedDoc.save();
check(
  "saving a linked report keeps modelRef and drops the inline model",
  savedCall.ir.meta.name === "Linked edited" &&
    savedCall.ir.dataSources[0].modelRef === "shared" &&
    savedCall.ir.dataSources[0].model === undefined
);
check(
  "linked save canonical manifest text is the workspace linked form",
  JSON.parse(linkedDoc.manifestText).dataSources[0].modelRef === "shared" &&
    JSON.parse(linkedDoc.manifestText).dataSources[0].model === undefined
);
check("linked save clears dirty and keeps the materialized view IR", linkedDoc.dirty === false && linkedDoc.ir.dataSources[0].model?.version === 1);
await linkedDoc.backup();
check(
  "hot-exit backup of a linked report packs the materialized inline model",
  packedCall.ir.dataSources[0].model?.version === 1 &&
    packedCall.manifestText !== undefined &&
    JSON.parse(packedCall.manifestText).dataSources[0].modelRef === undefined &&
    JSON.parse(packedCall.manifestText).dataSources[0].model?.version === 1
);
linkedDoc.attach(view);
linkedDoc.setProjectSample({ project: "fallback" });
check(
  "project sample changes broadcast to views",
  events.some((e) => e.type === "sample" && e.project === "fallback")
);
linkedDoc.applyState(
  {
    reportset: loaded.ref,
    ir: clone(materializedIr),
    sourceIr: clone(linkedSourceIr),
    assets: {},
    sampleData: undefined,
    projectSample: { project: true },
    manifestText: '{"linked":true}',
  },
  false
);
check(
  "applyState keeps the linked topology and project sample",
  linkedDoc.hasLinkedModelRefs() === true &&
    linkedDoc.projectSample?.project === true &&
    linkedDoc.workspaceIr().dataSources[0].modelRef === "shared"
);
linkedDoc.dispose();

document.detach(view);
check("detach removes the view", document.viewCount() === 0);
subscription.dispose();
document.dispose();
}

main().then(
  () => {
    if (failures > 0) {
      console.error(`\n${failures} check(s) failed.`);
      process.exit(1);
    }
    console.log("\nAll designer-document checks passed.");
  },
  (err) => {
    console.error(err);
    process.exit(1);
  }
);
