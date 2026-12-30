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

const mixedModel = {
  version: 1,
  root: {
    name: "sp_NoloVeicolo_Dettaglio",
    kind: "object",
    children: [
      { name: "Targa", kind: "string" },
      {
        name: "Righe",
        kind: "array",
        item: {
          name: "Riga",
          kind: "object",
          children: [{ name: "Codice", kind: "string" }],
        },
      },
    ],
  },
};
check(
  "exact mixed-case root and child resolve",
  mod.resolveModelPath(mixedModel, "sp_NoloVeicolo_Dettaglio.Targa")?.name === "Targa"
);
check(
  "nested mixed-case array member resolves exactly",
  mod.resolveModelPath(mixedModel, "sp_NoloVeicolo_Dettaglio.Righe.Codice")?.name ===
    "Codice"
);
check(
  "case-mismatched root and child do not resolve",
  mod.resolveModelPath(mixedModel, "sp_noloveicolo_dettaglio.targa") === undefined &&
    mod.resolveModelPath(mixedModel, "SP_NOLOVEICOLO_DETTAGLIO.righe.codice") === undefined
);

const caseChildren = {
  version: 1,
  root: {
    name: "data",
    kind: "object",
    children: [
      { name: "Value", kind: "string" },
      { name: "value", kind: "number" },
    ],
  },
};
check(
  "exact-case children resolve to their declared kinds",
  mod.resolveModelPath(caseChildren, "data.Value")?.kind === "string" &&
    mod.resolveModelPath(caseChildren, "data.value")?.kind === "number"
);
check(
  "case-mismatched child does not resolve",
  mod.resolveModelPath(caseChildren, "data.VALUE") === undefined
);

const caseRoots = {
  dataSources: [
    {
      id: "upper",
      kind: "json",
      model: {
        version: 1,
        root: {
          name: "Data",
          kind: "object",
          children: [{ name: "value", kind: "string" }],
        },
      },
    },
    {
      id: "lower",
      kind: "json",
      model: {
        version: 1,
        root: {
          name: "data",
          kind: "object",
          children: [{ name: "value", kind: "string" }],
        },
      },
    },
  ],
};
check(
  "exact-case roots resolve to their own sources",
  mod.resolveScopedPath(caseRoots, "Data.value", [])?.sourceId === "upper" &&
    mod.resolveScopedPath(caseRoots, "data.value", [])?.sourceId === "lower"
);
check(
  "case-mismatched root does not resolve",
  mod.resolveScopedPath(caseRoots, "DATA.value", []) === undefined
);

const aliasScopes = [
  {
    repeatId: "outer",
    alias: "line",
    collectionPath: "data.lines",
    modelPath: "data.lines",
    sourceId: "orders",
  },
  {
    repeatId: "inner",
    alias: "LINE",
    collectionPath: "data.lines.options",
    modelPath: "data.lines.options",
    sourceId: "orders",
  },
];
check(
  "exact-case alias resolves over a case-mismatched inner scope",
  mod.resolveScopedPath(ir, "line.qty", aliasScopes)?.modelPath === "data.lines.qty"
);
check(
  "case-mismatched alias does not resolve",
  mod.resolveScopedPath(ir, "LiNe.qty", aliasScopes) === undefined
);
check(
  "case-mismatched unique alias does not resolve",
  mod.resolveScopedPath(ir, "line.qty", [{ ...aliasScopes[0], alias: "Line" }]) ===
    undefined
);
check(
  "exact unique alias resolves",
  mod.resolveScopedPath(ir, "Line.qty", [{ ...aliasScopes[0], alias: "Line" }])
    ?.modelPath === "data.lines.qty"
);

const rootArrayModel = {
  version: 1,
  root: {
    name: "data",
    kind: "array",
    item: {
      name: "row",
      kind: "object",
      children: [
        { name: "col", kind: "string" },
        { name: "qty", kind: "number" },
      ],
    },
  },
};
check(
  "numeric array index resolves the item child",
  mod.resolveModelPath(rootArrayModel, "data.0.col")?.name === "col"
);
check(
  "numeric array index keeps the segment in the canonical model path",
  mod.resolveScopedPath(
    { dataSources: [{ id: "orders", kind: "json", model: rootArrayModel }] },
    "data.0.col",
    []
  )?.modelPath === "data.0.col"
);
check(
  "D022 non-numeric array segment still resolves the item child",
  mod.resolveModelPath(rootArrayModel, "data.col")?.name === "col"
);
check(
  "numeric array index rejects an unknown item child",
  mod.resolveModelPath(rootArrayModel, "data.0.nope") === undefined
);
check(
  "numeric array index keeps exact case",
  mod.resolveModelPath(rootArrayModel, "data.0.Col") === undefined
);
check(
  "non-numeric array segment rejects an unknown item child",
  mod.resolveModelPath(rootArrayModel, "data.0x1.col") === undefined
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

const mixedCase = blank();
const mixedCaseModel = mixedCase.dataSources[0].model;
mixedCaseModel.root.name = "sp_NoloVeicolo_Dettaglio";
mixedCaseModel.root.children = [
  { name: "Targa", kind: "string" },
  {
    name: "Righe",
    kind: "array",
    item: {
      name: "Riga",
      kind: "object",
      children: [{ name: "Codice", kind: "string" }],
    },
  },
];
mixedCase.document.children = [
  {
    id: "targaField",
    kind: "field",
    data: { fieldPath: "sp_NoloVeicolo_Dettaglio.Targa" },
  },
  {
    id: "mismatchField",
    kind: "field",
    data: { fieldPath: "sp_noloveicolo_dettaglio.Targa" },
  },
  {
    id: "righeRepeat",
    kind: "repeat",
    repeat: {
      collectionPath: "sp_NoloVeicolo_Dettaglio.Righe",
      alias: "riga",
    },
    children: [
      { id: "codiceField", kind: "field", data: { fieldPath: "riga.Codice" } },
    ],
  },
];
const mixedDiagnostics = mod.bindingDiagnostics(mixedCase);
check(
  "exact bindings pass and a case-mismatched binding is binding.pathUnknown",
  mixedDiagnostics.length === 1 &&
    mixedDiagnostics[0].code === "binding.pathUnknown" &&
    mixedDiagnostics[0].nodeId === "mismatchField",
  JSON.stringify(mixedDiagnostics)
);
const mixedScoped = mod.resolveScopedPath(
  mixedCase,
  "sp_NoloVeicolo_Dettaglio.Targa",
  []
);
check(
  "exact scoped root resolves to its canonical model path",
  mixedScoped?.sourceId === "orders" &&
    mixedScoped.modelPath === "sp_NoloVeicolo_Dettaglio.Targa" &&
    mod.resolveModelPath(mixedCaseModel, mixedScoped.modelPath)?.name === "Targa",
  mixedScoped?.modelPath
);
check(
  "case-mismatched scoped root does not resolve",
  mod.resolveScopedPath(mixedCase, "sp_noloveicolo_dettaglio.targa", []) === undefined
);
const mixedScope = [
  {
    repeatId: "righeRepeat",
    alias: "riga",
    collectionPath: "sp_NoloVeicolo_Dettaglio.Righe",
    modelPath: "sp_NoloVeicolo_Dettaglio.Righe",
    sourceId: "orders",
  },
];
const mixedAliased = mod.resolveScopedPath(mixedCase, "riga.Codice", mixedScope);
check(
  "exact alias-relative path resolves to its canonical model path",
  mixedAliased?.sourceId === "orders" &&
    mixedAliased.modelPath === "sp_NoloVeicolo_Dettaglio.Righe.Codice",
  mixedAliased?.modelPath
);
const mixedAliasedLower = mod.resolveScopedPath(mixedCase, "riga.codice", mixedScope);
check(
  "case-mismatched alias-relative path is not canonicalized",
  mixedAliasedLower?.modelPath === "sp_NoloVeicolo_Dettaglio.Righe.codice" &&
    mod.resolveModelPath(mixedCaseModel, mixedAliasedLower.modelPath) === undefined,
  mixedAliasedLower?.modelPath
);
check(
  "repeatModels resolves an exact collection path",
  mod.repeatModel(mixedCase, "righeRepeat")?.modelPath ===
    "sp_NoloVeicolo_Dettaglio.Righe",
  mod.repeatModel(mixedCase, "righeRepeat")?.modelPath
);
const mixedLower = structuredClone(mixedCase);
mixedLower.document.children.find((child) => child.id === "righeRepeat").repeat.collectionPath =
  "sp_noloveicolo_dettaglio.righe";
check(
  "case-mismatched collection path does not resolve a repeat model",
  mod.repeatModel(mixedLower, "righeRepeat")?.modelPath === undefined,
  mod.repeatModel(mixedLower, "righeRepeat")?.modelPath
);
check(
  "relativePathInRepeat works for an exact repeat collectionPath",
  mod.relativePathInRepeat(
    mixedCase,
    "righeRepeat",
    "sp_NoloVeicolo_Dettaglio.Righe.Codice"
  ) === "riga.Codice"
);
check(
  "relativePathInRepeat rejects a case-mismatched model path",
  mod.relativePathInRepeat(
    mixedCase,
    "righeRepeat",
    "sp_noloveicolo_dettaglio.righe.codice"
  ) === undefined
);
check(
  "relativePathInRepeat rejects a case-mismatched repeat collectionPath",
  mod.relativePathInRepeat(
    mixedLower,
    "righeRepeat",
    "sp_NoloVeicolo_Dettaglio.Righe.Codice"
  ) === undefined
);

// Exact precedence across repeat aliases and source roots.
const exactRootIr = {
  dataSources: [
    {
      id: "orders",
      kind: "json",
      model: {
        version: 1,
        root: {
          name: "Data",
          kind: "object",
          children: [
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
  ],
};
const aliasDataScope = [
  {
    repeatId: "r",
    alias: "Data",
    collectionPath: "data.lines",
    modelPath: "data.lines",
    sourceId: "orders",
  },
];
const exactRootWins = mod.resolveScopedPath(ir, "data.id", aliasDataScope);
check(
  "exact source root resolves when the alias differs in case",
  exactRootWins?.sourceId === "orders" && exactRootWins.modelPath === "data.id",
  exactRootWins?.modelPath
);
const exactAliasData = mod.resolveScopedPath(ir, "Data.id", aliasDataScope);
check(
  "exact scope alias resolves when the root differs in case",
  exactAliasData?.sourceId === "orders" &&
    exactAliasData.modelPath === "data.lines.id",
  exactAliasData?.modelPath
);
const exactAliasScope = [
  {
    repeatId: "r",
    alias: "data",
    collectionPath: "Data.lines",
    modelPath: "Data.lines",
    sourceId: "orders",
  },
];
const exactAliasWins = mod.resolveScopedPath(exactRootIr, "data.sku", exactAliasScope);
check(
  "exact scope alias resolves to a canonical model path",
  exactAliasWins?.sourceId === "orders" &&
    exactAliasWins.modelPath === "Data.lines.sku",
  exactAliasWins?.modelPath
);
const exactRootExact = mod.resolveScopedPath(exactRootIr, "Data.sku", exactAliasScope);
check(
  "exact source root resolves when the alias differs in case",
  exactRootExact?.sourceId === "orders" && exactRootExact.modelPath === "Data.sku",
  exactRootExact?.modelPath
);
check(
  "case-mismatched head across alias and root does not resolve",
  mod.resolveScopedPath(
    exactRootIr,
    "DATA.sku",
    [{ ...exactAliasScope[0], alias: "data" }]
  ) === undefined
);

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

// Extended path-bearing constructs: dynamic runs, images, visual defs, group
// keys and totals (including resetOn) resolve exactly in their scoped context;
// non-model paths (parameters/formulas/expressions) are never flagged.
const rich = structuredClone(ir);
const richLines = rich.document.children.find((child) => child.id === "linesRepeat");
rich.document.children.push({
  id: "runsText",
  kind: "text",
  runs: [
    { fieldPath: "data.customer.name" },
    { fieldPath: "data.customer.nope" },
    { fieldPath: "?Title" },
    { fieldPath: "@Fx" },
    { expr: { lang: "rhai", source: "1 + 1" } },
  ],
});
richLines.children.push({
  id: "runsInside",
  kind: "text",
  runs: [
    { fieldPath: "line.sku" },
    { fieldPath: "line.nope" },
    { fieldPath: "?Title" },
    { fieldPath: "@Fx" },
    { expr: { lang: "rhai", source: 'field("line.qty")' } },
  ],
});
richLines.children.push({
  id: "blob",
  kind: "image",
  image: { path: "line.sku" },
});
richLines.children.push({
  id: "gaugeValid",
  kind: "gauge",
  gauge: { kind: "arc", valuePath: "line.qty", min: 0, max: 100 },
});
richLines.children.push({
  id: "gaugeBad",
  kind: "gauge",
  gauge: { kind: "arc", valuePath: "line.nope", min: 0, max: 100 },
});
richLines.repeat.groups = [
  { id: "g-valid", keyPath: "line.sku", sortDir: "asc" },
  { id: "g-bare", keyPath: "sku", sortDir: "asc" },
  { id: "g-bad", keyPath: "line.nope", sortDir: "asc" },
];
rich.document.children.push({
  id: "pivot",
  kind: "crosstab",
  crosstab: {
    rowKeyPath: "line.sku",
    colKeyPath: "line.qty",
    measurePath: "line.qty",
    agg: "sum",
    rowKeys: ["line.sku", "line.nope"],
    colKeys: ["line.qty"],
  },
});
rich.document.children.push({
  id: "chart",
  kind: "chart",
  chart: {
    kind: "bar",
    categoryPath: "sku",
    series: [
      { path: "line.qty", agg: "sum" },
      { path: "line.nope", agg: "sum" },
    ],
  },
});
rich.document.children.push({
  id: "spark",
  kind: "sparkline",
  sparkline: {
    kind: "line",
    categoryPath: "line.sku",
    valuePath: "line.nope",
    agg: "sum",
  },
});
rich.document.children.push({
  id: "mapGood",
  kind: "map",
  map: {
    regionsPath: "data.lines",
    namePath: "line.sku",
    valuePath: "line.qty",
    geometryPath: "line.sku",
  },
});
rich.document.children.push({
  id: "mapBad",
  kind: "map",
  map: {
    regionsPath: "data.nope",
    namePath: "line.sku",
    valuePath: "line.qty",
    geometryPath: "line.nope",
  },
});
rich.totals = [
  { id: "tValid", kind: "sum", fieldPath: "line.qty", scope: "report" },
  { id: "tBare", kind: "sum", fieldPath: "qty", scope: "report" },
  { id: "tBad", kind: "sum", fieldPath: "line.nope", scope: "report" },
  {
    id: "tResetValid",
    kind: "sum",
    fieldPath: "line.qty",
    scope: "group",
    resetOn: "line.sku",
  },
  {
    id: "tResetBad",
    kind: "sum",
    fieldPath: "line.qty",
    scope: "group",
    resetOn: "line.nope",
  },
  { id: "tParam", kind: "sum", fieldPath: "?Param", scope: "report" },
];
const richChildIndex = (id) =>
  rich.document.children.findIndex((child) => child.id === id);
const richLinesIndex = richChildIndex("linesRepeat");
const richLinesChildIndex = (id) =>
  richLines.children.findIndex((child) => child.id === id);
const expectedRichDiagnostics = [
  {
    nodeId: "runsText",
    path: `/document/children/${richChildIndex("runsText")}/runs/1/fieldPath`,
    fieldPath: "data.customer.nope",
    code: "binding.pathUnknown",
  },
  {
    nodeId: "runsInside",
    path: `/document/children/${richLinesIndex}/children/${richLinesChildIndex("runsInside")}/runs/1/fieldPath`,
    fieldPath: "line.nope",
    code: "binding.pathUnknown",
  },
  {
    nodeId: "gaugeBad",
    path: `/document/children/${richLinesIndex}/children/${richLinesChildIndex("gaugeBad")}/gauge/valuePath`,
    fieldPath: "line.nope",
    code: "binding.pathUnknown",
  },
  {
    nodeId: "linesRepeat",
    path: `/document/children/${richLinesIndex}/repeat/groups/2/keyPath`,
    fieldPath: "line.nope",
    code: "binding.pathUnknown",
  },
  {
    nodeId: "pivot",
    path: `/document/children/${richChildIndex("pivot")}/crosstab/rowKeys/1`,
    fieldPath: "line.nope",
    code: "binding.pathUnknown",
  },
  {
    nodeId: "chart",
    path: `/document/children/${richChildIndex("chart")}/chart/series/1/path`,
    fieldPath: "line.nope",
    code: "binding.pathUnknown",
  },
  {
    nodeId: "spark",
    path: `/document/children/${richChildIndex("spark")}/sparkline/valuePath`,
    fieldPath: "line.nope",
    code: "binding.pathUnknown",
  },
  {
    nodeId: "mapBad",
    path: `/document/children/${richChildIndex("mapBad")}/map/regionsPath`,
    fieldPath: "data.nope",
    code: "binding.collectionUnknown",
  },
  {
    nodeId: "mapBad",
    path: `/document/children/${richChildIndex("mapBad")}/map/geometryPath`,
    fieldPath: "line.nope",
    code: "binding.pathUnknown",
  },
  {
    nodeId: undefined,
    path: "/totals/2/fieldPath",
    fieldPath: "line.nope",
    code: "binding.pathUnknown",
  },
  {
    nodeId: undefined,
    path: "/totals/4/resetOn",
    fieldPath: "line.nope",
    code: "binding.pathUnknown",
  },
];
const richDiagnostics = mod.bindingDiagnostics(rich);
check(
  "extended path diagnostics report exactly the invalid bindings",
  richDiagnostics.length === expectedRichDiagnostics.length &&
    expectedRichDiagnostics.every((expected) =>
      richDiagnostics.some(
        (entry) =>
          entry.nodeId === expected.nodeId &&
          entry.path === expected.path &&
          entry.fieldPath === expected.fieldPath &&
          entry.code === expected.code
      )
    ),
  JSON.stringify(richDiagnostics)
);

const indexIr = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "numeric index" },
  pageSetup: {
    size: "A4",
    margins: { top: 20, right: 20, bottom: 20, left: 20 },
  },
  dataSources: [{ id: "orders", kind: "json", model: rootArrayModel }],
  fields: [],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "idxField", kind: "field", data: { fieldPath: "data.0.col" } },
      { id: "idxD022", kind: "field", data: { fieldPath: "data.col" } },
      { id: "idxBad", kind: "field", data: { fieldPath: "data.0.nope" } },
      { id: "idxCase", kind: "field", data: { fieldPath: "DATA.0.col" } },
    ],
  },
  totals: [],
  losses: [],
  decisions: [],
};
check(
  "scoped root array numeric path resolves to the canonical model path",
  mod.resolveScopedPath(indexIr, "data.0.col", [])?.sourceId === "orders" &&
    mod.resolveScopedPath(indexIr, "data.0.col", [])?.modelPath === "data.0.col"
);
const indexDiagnostics = mod.bindingDiagnostics(indexIr);
check(
  "numeric index bindings validate exactly and reject bad paths/case",
  indexDiagnostics.length === 2 &&
    indexDiagnostics.some(
      (entry) =>
        entry.nodeId === "idxBad" &&
        entry.path === "/document/children/2/data/fieldPath" &&
        entry.fieldPath === "data.0.nope" &&
        entry.code === "binding.pathUnknown"
    ) &&
    indexDiagnostics.some(
      (entry) =>
        entry.nodeId === "idxCase" &&
        entry.path === "/document/children/3/data/fieldPath" &&
        entry.fieldPath === "DATA.0.col" &&
        entry.code === "binding.pathUnknown"
    ),
  JSON.stringify(indexDiagnostics)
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
