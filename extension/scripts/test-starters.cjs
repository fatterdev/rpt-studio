// D020 / WP35: the model-driven starter builders — the JSON sample/model
// projection, the root array and root object layouts, the static header table
// outside the repeat, the scalar/nested notes, the blank and template kinds.
const path = require("path");
const os = require("os");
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

const core = bundle("coreWasm.ts", "rpt-d020-starters-core.js");
const importWasmMod = bundle("importers/wasm.ts", "rpt-d020-starters-import.js");
const starters = bundle("starters.ts", "rpt-d020-starters.js");
const modelTree = bundle("modelTree.ts", "rpt-d020-starters-model.js");
const irMod = bundle("ir.ts", "rpt-d020-starters-ir.js");

core.initCoreWasm(extRoot);
importWasmMod.initImportWasm(extRoot);
const wasm = require(path.join(extRoot, "vendor", "rpt-import", "rpt-import.js"));

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

function modelOf(sample) {
  return JSON.parse(
    wasm.import_data_model("json-sample", Buffer.from(JSON.stringify(sample), "utf8"))
  );
}

function allNodes(ir) {
  const out = [];
  irMod.walkNodes(ir, (node) => out.push(node));
  return out;
}

function findRepeat(ir, collectionPath) {
  return allNodes(ir).find(
    (node) => node.kind === "repeat" && node.repeat?.collectionPath === collectionPath
  );
}

function bodyIds(ir) {
  return (ir.document.children ?? []).map((node) => node.id);
}

const sample = {
  id: 1,
  customer: { name: "Ada" },
  lines: [
    { sku: "A", qty: 2 },
    { sku: "B", qty: 1 },
  ],
  tags: ["x", "y"],
};
const model = modelOf(sample);
const built = starters.buildStarter({
  kind: "sample",
  title: "Orders",
  model: { sourceId: "orders", kind: "json", model },
  sample,
  defaults: {
    pageSize: "Letter",
    margins: { top: 10, right: 10, bottom: 10, left: 10 },
    grid: 5,
  },
});

console.log("sample starter:");
check("layout is flow", built.ir.layout === "flow");
check("the title is the report name", built.ir.meta.name === "Orders");
check("the page size applies", built.ir.pageSetup.size === "Letter");
check("the margins apply", built.ir.pageSetup.margins.top === 10);
check("the sample is the picked file", built.sampleData === sample);
check("the model source is declared", built.ir.dataSources.length === 1 && built.ir.dataSources[0].id === "orders");
check(
  "the title block is first",
  allNodes(built.ir).some((node) => node.kind === "text" && node.text === "Orders")
);

const fields = built.ir.fields.map((field) => field.path);
check("root leaves are absolute fields", fields.includes("data.id") && fields.includes("data.customer.name"), fields.join(","));
check(
  "repeat leaves are alias-relative fields",
  fields.includes("line.sku") && fields.includes("line.qty"),
  fields.join(",")
);
check(
  "the model paths are absolute",
  built.ir.fields.find((field) => field.path === "line.sku")?.modelPath === "data.lines.sku"
);
check(
  "the source id rides every field",
  built.ir.fields.every((field) => field.sourceId === "orders")
);
check(
  "the declared type follows the model",
  built.ir.fields.find((field) => field.path === "line.qty")?.type === "number"
);

const lines = findRepeat(built.ir, "data.lines");
check("the repeat over the array exists", !!lines);
check("the repeat alias is the default alias", lines?.repeat?.alias === "line");
const children = lines?.children ?? [];
check("the repeat carries one data table", children.length === 1 && children[0].kind === "table");
const row = children[0]?.table?.rows?.[0];
check("the data table has one row", !!row);
check(
  "the data cells are alias-relative fields",
  row?.cells.map((cell) => cell.children[0]?.data?.fieldPath).join(",") ===
    "line.sku,line.qty"
);
const ids = bodyIds(built.ir);
const repeatIndex = ids.indexOf(lines.id);
const headerIndex = ids.findIndex((id) => {
  const node = allNodes(built.ir).find((entry) => entry.id === id);
  return node?.kind === "table" && node.table?.rows?.[0]?.cells[0]?.children[0]?.kind === "text";
});
check("the header table is outside the repeat", headerIndex >= 0 && headerIndex < repeatIndex);
check(
  "the header labels are humanized",
  allNodes(built.ir)
    .filter((node) => node.kind === "text" && node.styleHints?.bold)
    .map((node) => node.text)
    .join(",")
    .includes("Sku")
);

const diagnostics = modelTree.bindingDiagnostics(built.ir);
check(
  "the generated document has no binding diagnostics",
  diagnostics.length === 0,
  JSON.stringify(diagnostics)
);
let validated = true;
try {
  core.canonicalIrText(built.ir);
} catch (err) {
  validated = false;
  console.log("    canonical failed:", err.message);
}
check("the generated document validates through the v2 core", validated);

console.log("root array:");
const rowSample = [
  { sku: "A", qty: 2 },
  { sku: "B", qty: 1 },
];
const rowModel = modelOf(rowSample);
const rootArray = starters.buildStarter({
  kind: "model",
  title: "Rows",
  model: { sourceId: "rows", kind: "json", model: rowModel },
  modelSample: () => ({ data: [] }),
});
check("the root array repeat is on the root", !!findRepeat(rootArray.ir, "data"));
check(
  "the root array alias is the default alias",
  findRepeat(rootArray.ir, "data")?.repeat?.alias === "data"
);
check(
  "the root array fields are alias-relative",
  rootArray.ir.fields.map((field) => field.path).join(",") === "data.sku,data.qty"
);
check(
  "the root array model paths are absolute",
  rootArray.ir.fields[0].modelPath === "data.sku"
);
check(
  "the root array document has no binding diagnostics",
  modelTree.bindingDiagnostics(rootArray.ir).length === 0,
  JSON.stringify(modelTree.bindingDiagnostics(rootArray.ir))
);
check("the model sample is generated", rootArray.sampleData !== undefined);

console.log("scalar and nested arrays:");
const scalarModel = modelOf({ tags: ["x", "y"] });
const scalar = starters.buildStarter({
  kind: "model",
  title: "Tags",
  model: { sourceId: "tags", kind: "json", model: scalarModel },
  modelSample: () => ({ data: { tags: [] } }),
});
check(
  "a scalar array gets an explicit note",
  scalar.notes.some((note) => note.includes("list of values")),
  scalar.notes.join(" | ")
);
check(
  "a scalar array repeat is empty",
  (findRepeat(scalar.ir, "data.tags")?.children ?? []).length === 0
);
check(
  "a scalar array declares no fake leaf field",
  !scalar.ir.fields.some((field) => field.path === "tag" || field.path === "tag.tag")
);

const nestedModel = modelOf({ lines: [{ sku: "A", options: [{ code: "X" }] }] });
const nested = starters.buildStarter({
  kind: "model",
  title: "Nested",
  model: { sourceId: "nested", kind: "json", model: nestedModel },
  modelSample: () => ({ data: { lines: [] } }),
});
check(
  "a nested array gets an explicit note",
  nested.notes.some((note) => note.includes("nested arrays")),
  nested.notes.join(" | ")
);
check(
  "the first level still generates its table",
  (findRepeat(nested.ir, "data.lines")?.children ?? []).length === 1
);
check(
  "the nested array is not a cell field",
  !nested.ir.fields.some((field) => field.path.includes("options"))
);

console.log("blank and template:");
const blank = starters.buildStarter({
  kind: "blank",
  title: "Blank",
  defaults: { pageSize: "A5", margins: { top: 5, right: 5, bottom: 5, left: 5 }, grid: 6 },
});
check("blank stays positioned", blank.ir.layout === "positioned");
check("blank applies the page size", blank.ir.pageSetup.size === "A5");
check("blank applies the grid", blank.ir.pageSetup.grid?.columns === 6);
check("blank has no data sources", blank.ir.dataSources.length === 0);
check("blank resizes the root frame", blank.ir.document.frame?.width === 138);

const templateBase = irMod.blankIr();
templateBase.layout = "flow";
delete templateBase.pageSetup.grid;
templateBase.meta.name = "Template";
templateBase.document.children = [{ id: "section-1", kind: "section", children: [{ id: "t", kind: "text", text: "Hello" }] }];
const template = starters.buildStarter({ kind: "template", title: "Invoice", template: templateBase });
check("a template is cloned", template.ir !== templateBase);
check("a template takes the new title", template.ir.meta.name === "Invoice");
check("a template keeps its content", allNodes(template.ir).some((node) => node.text === "Hello"));

console.log("fixtures:");
const fs = require("fs");
for (const name of ["invoice", "statement", "list"]) {
  const file = path.join(extRoot, "templates", "starters", `${name}.rpts`);
  check(`fixture exists: ${name}`, fs.existsSync(file));
  const migrated = core.migrateReport(fs.readFileSync(file, "utf8"));
  check(`fixture validates: ${name}`, migrated.ir.schemaVersion === "2");
}

if (failures > 0) {
  console.error(`\n${failures} failure(s)`);
  process.exit(1);
}
console.log("\nstarter checks passed");
