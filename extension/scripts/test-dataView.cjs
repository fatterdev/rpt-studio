// WP27b data-view suggestions: the Props autocomplete sources. Declared
// fields and already-bound paths feed `fieldPath`; repeat collection paths
// feed `collectionPath` (the IR has no array field type). Pure module, no
// vscode and no wasm.
const path = require("path");
const os = require("os");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");

function bundle() {
  const out = path.join(os.tmpdir(), "rpt-data-suggestions.js");
  esbuild.buildSync({
    stdin: {
      contents: [
        'export * as suggestions from "./dataSuggestions";',
        'export * as ir from "./ir";',
      ].join("\n"),
      resolveDir: path.join(extRoot, "src"),
      sourcefile: "test-data-view-entry.ts",
      loader: "ts",
    },
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: out,
    logLevel: "silent",
  });
  return require(out);
}

const mod = bundle();

let failures = 0;
const check = (name, cond) => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}`);
  if (!cond) failures++;
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const ir = mod.ir.blankIr();
ir.meta.name = "Suggestions";
ir.fields = [
  { path: "customer.name", type: "string", label: "Customer" },
  { path: "customer.country", type: "string" },
  { path: "item.sku", type: "string" },
  { path: "item.qty", type: "number" },
];
ir.document.children.push(
  {
    id: "customerName",
    kind: "field",
    frame: { x: 0, y: 0, width: 80, height: 8 },
    data: { fieldPath: "customer.name" },
  },
  {
    id: "items",
    kind: "repeat",
    frame: { x: 0, y: 10, width: 170, height: 40 },
    repeat: { collectionPath: "items", alias: "item" },
    children: [
      {
        id: "sku",
        kind: "field",
        frame: { x: 0, y: 0, width: 80, height: 8 },
        data: { fieldPath: "item.sku" },
      },
      {
        id: "qty",
        kind: "field",
        frame: { x: 80, y: 0, width: 40, height: 8 },
        data: { fieldPath: "item.qty" },
      },
    ],
  },
  {
    id: "hasCountry",
    kind: "conditional",
    frame: { x: 0, y: 60, width: 170, height: 20 },
    condition: { fieldPath: "customer.country", operator: "truthy" },
    children: [],
  }
);

console.log("data-view suggestions:");
const suggestions = mod.suggestions.dataSuggestions(ir);
check(
  "declared + bound field paths, sorted and unique",
  eq(suggestions.fieldPaths, [
    "customer.country",
    "customer.name",
    "item.qty",
    "item.sku",
  ]),
  JSON.stringify(suggestions.fieldPaths)
);
check(
  "repeat collection paths feed collectionPath",
  eq(suggestions.collectionPaths, ["items"]),
  JSON.stringify(suggestions.collectionPaths)
);
check(
  "a path bound twice appears once",
  suggestions.fieldPaths.filter((p) => p === "customer.name").length === 1
);
check(
  "a condition path is suggested",
  suggestions.fieldPaths.includes("customer.country")
);

const empty = mod.suggestions.dataSuggestions(mod.ir.blankIr());
check("blank IR has no field suggestions", empty.fieldPaths.length === 0);
check("blank IR has no collection suggestions", empty.collectionPaths.length === 0);

// A second repeat with the same collection and a nested condition must not
// duplicate either list.
const duplicated = JSON.parse(JSON.stringify(ir));
duplicated.document.children.push({
  id: "items2",
  kind: "repeat",
  frame: { x: 0, y: 100, width: 170, height: 20 },
  repeat: { collectionPath: "items", alias: "row" },
  children: [],
});
const again = mod.suggestions.dataSuggestions(duplicated);
check("duplicate collections stay unique", eq(again.collectionPaths, ["items"]));
check(
  "duplicate field paths stay unique",
  again.fieldPaths.length === suggestions.fieldPaths.length
);

// The command boundary receives either the TreeItem.command argument (string)
// or the tree node itself (view/item/context menus).
console.log("data-view command args:");
check(
  "a path string passes through",
  mod.suggestions.fieldPathFromArg("customer.name") === "customer.name"
);
check(
  "a binding node carries its path",
  mod.suggestions.fieldPathFromArg({ kind: "binding", path: "customer.name" }) ===
    "customer.name"
);
check(
  "a datasource field node carries its path",
  mod.suggestions.fieldPathFromArg({ kind: "datasourceField", path: "Rows.Amount" }) ===
    "Rows.Amount"
);
check(
  "an unused node carries its path",
  mod.suggestions.fieldPathFromArg({ kind: "unused", path: "customer.country" }) ===
    "customer.country"
);
check(
  "an object without a path is refused",
  mod.suggestions.fieldPathFromArg({ kind: "repeat" }) === undefined
);
check(
  "null/undefined are refused",
  mod.suggestions.fieldPathFromArg(null) === undefined &&
    mod.suggestions.fieldPathFromArg(undefined) === undefined
);

console.log("wrap-in-repeat alias (WP30):");
check(
  "the last path segment becomes the alias",
  mod.suggestions.aliasForPath("order.lines") === "lines"
);
check(
  "a single segment stays as-is",
  mod.suggestions.aliasForPath("items") === "items"
);
check(
  "non-identifier characters are stripped",
  mod.suggestions.aliasForPath("order.line-items") === "lineitems"
);
check(
  "an empty tail falls back to item",
  mod.suggestions.aliasForPath("order.") === "item"
);
check(
  "a leading digit falls back to item",
  mod.suggestions.aliasForPath("order.2lines") === "item"
);

// ── DM3: scoped model suggestions ──────────────────────────────────────────
const modeled = mod.ir.blankIr();
modeled.layout = "flow";
delete modeled.document.frame;
modeled.dataSources = [
  {
    id: "orders",
    kind: "json",
    model: {
      version: 1,
      root: {
        name: "data",
        kind: "object",
        children: [
          {
            name: "customer",
            kind: "object",
            children: [{ name: "name", kind: "string", label: "Customer name" }],
          },
          {
            name: "lines",
            kind: "array",
            item: {
              name: "row",
              kind: "object",
              children: [{ name: "sku", kind: "string" }],
            },
          },
        ],
      },
    },
  },
];
modeled.fields = [];
modeled.document.children = [
  { id: "nameField", kind: "field", data: { fieldPath: "data.customer.name" } },
  {
    id: "lines",
    kind: "repeat",
    repeat: { collectionPath: "data.lines", alias: "line" },
    children: [{ id: "sku", kind: "field", data: { fieldPath: "line.sku" } }],
  },
];

console.log("model-scoped suggestions (DM3):");
const rootSuggestions = mod.suggestions.dataSuggestions(modeled);
check(
  "root model leaves are absolute",
  rootSuggestions.fieldPaths.includes("data.customer.name"),
  JSON.stringify(rootSuggestions.fieldPaths)
);
check(
  "root model collections are absolute",
  rootSuggestions.collectionPaths.includes("data.lines")
);
check(
  "leaves below an array are not offered at the root",
  !rootSuggestions.fieldPaths.includes("data.lines.sku")
);
check(
  "rich entries carry the absolute model path",
  rootSuggestions.modelFields.find((entry) => entry.path === "data.customer.name")
    ?.modelPath === "data.customer.name"
);
const scopedSuggestions = mod.suggestions.dataSuggestions(modeled, "sku");
check(
  "inside a repeat the model leaves are alias-relative",
  scopedSuggestions.fieldPaths.includes("line.sku"),
  JSON.stringify(scopedSuggestions.fieldPaths)
);
check(
  "root leaves stay reachable inside a repeat",
  scopedSuggestions.fieldPaths.includes("data.customer.name")
);
check(
  "the scoped collection list keeps the root arrays",
  scopedSuggestions.collectionPaths.includes("data.lines")
);

if (failures > 0) {
  console.error(`\n${failures} check(s) failed.`);
  process.exit(1);
}
console.log("\nAll data-view suggestion checks passed.");
