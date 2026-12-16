// DM3 — pure model helpers: the designer tree, the scope rules, the scoped
// suggestions, the binding diagnostics and the insertion plans. Bundles the
// REAL module (src/modelTree.ts) and runs it in plain node (no vscode).
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-model-tree-"));
const bundle = path.join(tmp, "modelTree.mjs");

esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "modelTree.ts")],
  bundle: true,
  format: "esm",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const mod = await import(url.pathToFileURL(bundle).href);
const source = fs.readFileSync(bundle, "utf8");
check("bundle loads in plain node without vscode", typeof mod.modelSources === "function");
check("bundle carries no vscode import", !/require\(["']vscode["']\)/.test(source));

// ── fixtures ────────────────────────────────────────────────────────────────
const model = {
  version: 1,
  root: {
    name: "data",
    kind: "object",
    children: [
      { name: "id", kind: "number" },
      { name: "created", kind: "date", nullable: true, label: "Created" },
      {
        name: "customer",
        kind: "object",
        label: "Customer",
        children: [
          { name: "name", kind: "string", label: "Customer name" },
          { name: "country", kind: "string" },
        ],
      },
      {
        name: "lines",
        kind: "array",
        label: "Order lines",
        item: {
          name: "row",
          kind: "object",
          children: [
            { name: "sku", kind: "string" },
            { name: "qty", kind: "number" },
            {
              name: "options",
              kind: "array",
              item: {
                name: "option",
                kind: "object",
                children: [{ name: "code", kind: "string" }],
              },
            },
          ],
        },
      },
      { name: "tags", kind: "array", item: { name: "tag", kind: "string" } },
    ],
  },
};

const blank = () => ({
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "Model" },
  pageSetup: {
    size: "A4",
    margins: { top: 20, right: 20, bottom: 20, left: 20 },
    grid: { columns: 12 },
  },
  dataSources: [{ id: "orders", kind: "json", model: structuredClone(model) }],
  fields: [],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "title", kind: "text", text: "Orders" },
      {
        id: "linesRepeat",
        kind: "repeat",
        repeat: { collectionPath: "data.lines", alias: "line" },
        children: [
          { id: "skuField", kind: "field", data: { fieldPath: "line.sku" } },
          {
            id: "optionsRepeat",
            kind: "repeat",
            repeat: { collectionPath: "line.options", alias: "option" },
            children: [
              { id: "codeField", kind: "field", data: { fieldPath: "option.code" } },
            ],
          },
        ],
      },
      { id: "nameField", kind: "field", data: { fieldPath: "data.customer.name" } },
    ],
  },
  totals: [],
  losses: [],
  decisions: [],
});

const ir = blank();

// ── tree ────────────────────────────────────────────────────────────────────
console.log("tree:");
const sources = mod.modelSources(ir);
check("one source with a model", sources.length === 1 && sources[0].id === "orders");
const root = sources[0].root;
check("root path is the model root name", root.modelPath === "data" && root.kind === "object");
const lines = root.children.find((node) => node.name === "lines");
check("array node carries the absolute path", lines?.modelPath === "data.lines" && lines?.kind === "array");
check(
  "array children are the item members (no invented segment)",
  eq(lines?.children?.map((node) => node.modelPath), [
    "data.lines.sku",
    "data.lines.qty",
    "data.lines.options",
  ]),
  JSON.stringify(lines?.children?.map((node) => node.modelPath))
);
check(
  "nested array children keep the flat path",
  eq(lines?.children?.[2]?.children?.map((node) => node.modelPath), [
    "data.lines.options.code",
  ])
);
check("labels ride the tree", lines?.label === "Order lines" && lines?.children?.[0]?.label === undefined);
check(
  "flatten is pre-order",
  mod.flattenModelNodes(root).map((node) => node.modelPath).includes("data.customer.name")
);
check("no model → no sources", eq(mod.modelSources({ dataSources: [] }), []));
check("hasDataModel", mod.hasDataModel(ir) && !mod.hasDataModel({ dataSources: [] }));

// ── resolution ──────────────────────────────────────────────────────────────
console.log("resolution:");
check("leaf resolves", mod.resolveModelPath(model, "data.id")?.kind === "number");
check("array resolves", mod.resolveModelPath(model, "data.lines")?.kind === "array");
check(
  "array item member resolves",
  mod.resolveModelPath(model, "data.lines.sku")?.kind === "string"
);
check(
  "nested array member resolves",
  mod.resolveModelPath(model, "data.lines.options.code")?.kind === "string"
);
check("unknown segment fails", mod.resolveModelPath(model, "data.nope") === undefined);
check("wrong root fails", mod.resolveModelPath(model, "order.id") === undefined);
check(
  "leaf with a trailing segment fails",
  mod.resolveModelPath(model, "data.id.value") === undefined
);
check(
  "across sources",
  mod.resolveModelPathAcrossSources(ir, "data.customer.name")?.source.id === "orders"
);

// ── aliases ─────────────────────────────────────────────────────────────────
console.log("aliases:");
check("lines → line", mod.defaultAlias("data.lines") === "line");
check("tags → tag", mod.defaultAlias("data.tags") === "tag");
check("categories → category", mod.defaultAlias("data.categories") === "category");
check("addresses → address", mod.defaultAlias("data.addresses") === "address");
check("data stays data", mod.defaultAlias("data") === "data");
check("a single word stays", mod.defaultAlias("order") === "order");
check("empty tail falls back to item", mod.defaultAlias("order.") === "item");
check("leading digit falls back to item", mod.defaultAlias("order.2lines") === "item");

// ── scoped suggestions ──────────────────────────────────────────────────────
console.log("scoped suggestions:");
const atRoot = mod.scopedSuggestions(ir);
check(
  "root leaves exclude leaves below an array",
  atRoot.fieldPaths.includes("data.id") &&
    atRoot.fieldPaths.includes("data.customer.name") &&
    !atRoot.fieldPaths.includes("data.lines.sku"),
  JSON.stringify(atRoot.fieldPaths)
);
check(
  "root collections are the arrays",
  eq(atRoot.modelCollections.map((entry) => entry.path), ["data.lines", "data.tags"]),
  JSON.stringify(atRoot.modelCollections.map((entry) => entry.path))
);
check(
  "the document's authored collections stay offered for compatibility",
  atRoot.collectionPaths.includes("line.options"),
  JSON.stringify(atRoot.collectionPaths)
);
const created = atRoot.modelFields.find((entry) => entry.path === "data.created");
check("rich entries carry type/label/nullable", created?.type === "date" && created?.label === "Created" && created?.nullable === true);
check(
  "collections carry the deterministic alias",
  atRoot.modelCollections.find((entry) => entry.path === "data.lines")?.alias === "line"
);

const inRepeat = mod.scopedSuggestions(ir, "skuField");
check(
  "inside a repeat the leaves are alias-relative",
  inRepeat.fieldPaths.includes("line.sku") && inRepeat.fieldPaths.includes("line.qty"),
  JSON.stringify(inRepeat.fieldPaths)
);
check(
  "root leaves stay reachable inside a repeat",
  inRepeat.fieldPaths.includes("data.customer.name")
);
check(
  "nested arrays are collections, their leaves are not fields",
  inRepeat.collectionPaths.includes("line.options") &&
    !inRepeat.fieldPaths.includes("line.options.code")
);
check(
  "root collections stay reachable inside a repeat",
  inRepeat.collectionPaths.includes("data.tags")
);

const nested = mod.scopedSuggestions(ir, "codeField");
check(
  "a nested repeat sees the innermost alias",
  nested.fieldPaths.includes("option.code")
);
check(
  "a nested repeat still sees the outer alias",
  nested.fieldPaths.includes("line.sku"),
  JSON.stringify(nested.fieldPaths)
);

const modelLess = blank();
delete modelLess.dataSources[0].model;
modelLess.fields = [{ path: "customer.name", type: "string" }];
modelLess.document.children = [
  { id: "manual", kind: "field", data: { fieldPath: "legacy.total" } },
];
const manual = mod.scopedSuggestions(modelLess);
check(
  "model-less documents keep the declared + bound paths",
  eq(manual.fieldPaths, ["customer.name", "legacy.total"]),
  JSON.stringify(manual.fieldPaths)
);
check("model-less documents have no rich entries", manual.modelFields.length === 0);

// ── relative paths ──────────────────────────────────────────────────────────
console.log("relative paths:");
check(
  "a leaf under the repeat collection becomes alias-relative",
  mod.relativePathInRepeat(ir, "linesRepeat", "data.lines.qty") === "line.qty"
);
check(
  "a root leaf is not alias-relative",
  mod.relativePathInRepeat(ir, "linesRepeat", "data.customer.name") === undefined
);
check(
  "the nested repeat resolves its own alias",
  mod.relativePathInRepeat(ir, "optionsRepeat", "data.lines.options.code") === "option.code"
);

// ── binding diagnostics ─────────────────────────────────────────────────────
console.log("binding diagnostics:");
check("a valid document has no diagnostics", eq(mod.bindingDiagnostics(ir), []));

const unknown = structuredClone(ir);
unknown.document.children[1].children[0].data.fieldPath = "sku";
const unknownDiagnostics = mod.bindingDiagnostics(unknown);
check(
  "a path outside the scope is an error",
  unknownDiagnostics.length === 1 &&
    unknownDiagnostics[0].code === "binding.scopeUnknown" &&
    unknownDiagnostics[0].severity === "error" &&
    unknownDiagnostics[0].nodeId === "skuField",
  JSON.stringify(unknownDiagnostics)
);
check(
  "the diagnostic carries the IR path",
  unknownDiagnostics[0]?.path === "/document/children/1/children/0/data/fieldPath",
  unknownDiagnostics[0]?.path
);

const arrayAsField = structuredClone(ir);
arrayAsField.document.children[2].data.fieldPath = "data.lines";
const arrayDiagnostics = mod.bindingDiagnostics(arrayAsField);
check(
  "an array bound as a field is an error",
  arrayDiagnostics.length === 1 && arrayDiagnostics[0].code === "binding.arrayAsField"
);

const objectAsField = structuredClone(ir);
objectAsField.document.children[2].data.fieldPath = "data.customer";
check(
  "an object bound as a field is an error",
  mod.bindingDiagnostics(objectAsField)[0]?.code === "binding.objectAsField"
);

const badCollection = structuredClone(ir);
badCollection.document.children[1].repeat.collectionPath = "data.customer";
const collectionDiagnostics = mod.bindingDiagnostics(badCollection);
check(
  "a repeat over a non-array is an error",
  collectionDiagnostics.some(
    (entry) =>
      entry.code === "binding.collectionNotArray" && entry.nodeId === "linesRepeat"
  ),
  JSON.stringify(collectionDiagnostics.map((entry) => entry.code))
);

const missingCollection = structuredClone(ir);
missingCollection.document.children[1].repeat.collectionPath = "data.nope";
check(
  "an unknown collection is an error",
  mod.bindingDiagnostics(missingCollection).some(
    (entry) => entry.code === "binding.collectionUnknown"
  )
);

const modelLessInvalid = structuredClone(unknown);
delete modelLessInvalid.dataSources[0].model;
check(
  "model-less documents are untouched by binding diagnostics",
  eq(mod.bindingDiagnostics(modelLessInvalid), [])
);

// ── insertion plans ─────────────────────────────────────────────────────────
console.log("insertion plans:");
const empty = blank();
empty.document.children = [{ id: "title", kind: "text", text: "Orders" }];
const plan = mod.planModelInsertion(empty, "data.lines.sku", "field");
check("plan ok", plan.ok === true, plan.ok ? "" : plan.reason);
check(
  "a leaf below an array plans its repeat",
  plan.ok &&
    eq(plan.plan.repeats, [
      { collectionPath: "data.lines", alias: "line", modelPath: "data.lines" },
    ]) &&
    plan.plan.fieldPath === "line.sku",
  plan.ok ? JSON.stringify(plan.plan) : ""
);

const inScope = mod.planModelInsertion(empty, "data.lines.sku", "field", {
  nodeId: "title",
});
check(
  "a plain selection inserts at its slot",
  inScope.ok && inScope.plan.repeats.length === 1 && inScope.plan.parentId === null,
  inScope.ok ? JSON.stringify(inScope.plan) : ""
);

const withRepeat = mod.planModelInsertion(ir, "data.lines.qty", "field", {
  nodeId: "skuField",
});
check(
  "an enclosing repeat is reused",
  withRepeat.ok &&
    withRepeat.plan.repeats.length === 0 &&
    withRepeat.plan.parentId === "linesRepeat" &&
    withRepeat.plan.fieldPath === "line.qty",
  withRepeat.ok ? JSON.stringify(withRepeat.plan) : ""
);

const nestedPlan = mod.planModelInsertion(empty, "data.lines.options.code", "field");
check(
  "nested arrays plan the whole repeat chain",
  nestedPlan.ok &&
    eq(nestedPlan.plan.repeats.map((entry) => entry.collectionPath), [
      "data.lines",
      "line.options",
    ]) &&
    nestedPlan.plan.fieldPath === "option.code",
  nestedPlan.ok ? JSON.stringify(nestedPlan.plan) : ""
);

const collectionPlan = mod.planModelInsertion(ir, "data.tags", "collection", {
  slot: { parentId: "linesRepeat", index: null },
});
check(
  "a collection drop inside a repeat nests the repeat",
  collectionPlan.ok &&
    collectionPlan.plan.repeats.length === 1 &&
    collectionPlan.plan.repeats[0].collectionPath === "data.tags" &&
    collectionPlan.plan.repeats[0].alias === "tag" &&
    collectionPlan.plan.parentId === "linesRepeat",
  collectionPlan.ok ? JSON.stringify(collectionPlan.plan) : ""
);

const refuseObject = mod.planModelInsertion(ir, "data.customer", "field");
check("an object is not a bindable field", refuseObject.ok === false);
const refuseArrayField = mod.planModelInsertion(ir, "data.lines", "field");
check("an array is not a bindable field", refuseArrayField.ok === false);
const refuseLeafCollection = mod.planModelInsertion(ir, "data.customer.name", "collection");
check("a leaf is not a collection", refuseLeafCollection.ok === false);
const refuseUnknown = mod.planModelInsertion(ir, "data.nope", "field");
check("an unknown path is refused", refuseUnknown.ok === false);

check(
  "relativePathInScope returns the alias-relative path",
  mod.relativePathInScope(ir, "skuField", "data.lines.qty") === "line.qty"
);
check(
  "relativePathInScope refuses a path that needs a new repeat",
  mod.relativePathInScope(empty, "title", "data.lines.sku") === undefined
);

// ── drag payload ────────────────────────────────────────────────────────────
console.log("drag payload:");
const leaf = root.children.find((node) => node.name === "id");
const payload = mod.dragPayloadFor(leaf);
check(
  "a leaf drags as a field",
  payload?.kind === "field" && payload?.path === "data.id" && payload?.type === "number"
);
check(
  "an array drags as a collection",
  mod.dragPayloadFor(lines)?.kind === "collection"
);
check(
  "an object is not draggable",
  mod.dragPayloadFor(root) === undefined
);
check(
  "the payload round-trips",
  eq(mod.parseModelDragPayload(JSON.stringify(payload)), payload)
);
check(
  "a foreign payload is refused",
  mod.parseModelDragPayload("not json") === undefined &&
    mod.parseModelDragPayload(JSON.stringify({ path: "" })) === undefined
);
check("the MIME is the canvas contract", mod.MODEL_MIME === "application/x-rpt-model");

// ── native tree provider (vscode shim) ──────────────────────────────────────
console.log("sidebar provider:");
const shimPath = path.join(tmp, "vscode-shim.cjs");
fs.writeFileSync(
  shimPath,
  `class EventEmitter {
  constructor() { this.listeners = new Set(); }
  get event() { return (listener) => { this.listeners.add(listener); return { dispose: () => this.listeners.delete(listener) }; }; }
  fire(value) { for (const listener of [...this.listeners]) listener(value); }
  dispose() { this.listeners.clear(); }
}
class TreeItem {
  constructor(label, collapsibleState) { this.label = label; this.collapsibleState = collapsibleState; }
}
class ThemeIcon { constructor(id, color) { this.id = id; this.color = color; } }
class MarkdownString { constructor(value) { this.value = value; } }
const TreeItemCollapsibleState = { None: 0, Collapsed: 1, Expanded: 2 };
module.exports = { EventEmitter, TreeItem, ThemeIcon, MarkdownString, TreeItemCollapsibleState };
`
);
const providerBundle = path.join(tmp, "modelTreeProvider.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "sidebar", "modelTree.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: providerBundle,
  logLevel: "silent",
  alias: { vscode: shimPath },
});
const providerMod = await import(url.pathToFileURL(providerBundle).href);
const provider = new providerMod.ModelTreeProvider();
const view = { message: undefined, badge: undefined };
provider.attach(view);
provider.refresh(ir);
const sourceNodes = provider.getChildren();
check("provider: one source row", sourceNodes.length === 1 && sourceNodes[0].kind === "source");
const sourceItem = provider.getTreeItem(sourceNodes[0]);
check(
  "provider: the source row names the source",
  sourceItem.label === "orders — json" && sourceItem.contextValue === "modelSource"
);
const rootNodes = provider.getChildren(sourceNodes[0]);
check("provider: the source row opens the root", rootNodes.length === 1 && rootNodes[0].node.modelPath === "data");
const rootItem = provider.getTreeItem(rootNodes[0]);
check(
  "provider: an object is expanded and typed",
  rootItem.collapsibleState === 2 && rootItem.contextValue === "modelObject"
);
const linesNode = provider.getChildren(rootNodes[0]).find((entry) => entry.node.name === "lines");
check("provider: the array row is present", !!linesNode);
const linesItem = provider.getTreeItem(linesNode);
check(
  "provider: an array inserts a Repeat",
  linesItem.contextValue === "modelArray" &&
    linesItem.command?.command === "rpt-studio.insertModelCollection" &&
    linesItem.command?.arguments?.[0]?.modelPath === "data.lines"
);
const idNode = provider.getChildren(rootNodes[0]).find((entry) => entry.node.name === "id");
const idItem = provider.getTreeItem(idNode);
check(
  "provider: a leaf inserts a Field",
  idItem.contextValue === "modelLeaf" &&
    idItem.command?.command === "rpt-studio.insertField" &&
    idItem.command?.arguments?.[0]?.modelPath === "data.id"
);
check(
  "provider: the badge counts the sources",
  view.badge?.value === 1 && view.badge?.tooltip === "Data model sources"
);
provider.refresh(undefined);
check("provider: no model clears the tree", provider.getChildren().length === 0);
check("provider: no model explains the empty view", typeof view.message === "string" && view.message.length > 0);

if (failed > 0) {
  console.error(`\n${failed} model tree check(s) failed.`);
  process.exit(1);
}
console.log("\nMODEL TREE GREEN");
