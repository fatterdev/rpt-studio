// Insertion-choice catalog test (D017 / WP25): bundles the REAL pure module
// (src/insertChoices.ts) and pins the QuickPick contract — block order, the
// declared-field mapping, empty-field filtering — plus the no-`vscode` rule:
// the bundle must load in plain node (a `vscode` import would fail the build
// or the import).
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-insert-choices-"));
const bundle = path.join(tmp, "insertChoices.mjs");

esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "insertChoices.ts")],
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

// Plain node, no `vscode` module anywhere: the import itself is the gate.
const mod = await import(url.pathToFileURL(bundle).href);
const { blockChoices, fieldChoices, insertChoices } = mod;
const source = fs.readFileSync(bundle, "utf8");
check("bundle loads in plain node without vscode", typeof insertChoices === "function");
check("bundle carries no vscode import", !/require\(["']vscode["']\)/.test(source));

// ── blocks: catalog order and labels ────────────────────────────────────────
const blocks = blockChoices();
const expectedOrder = [
  "Section",
  "Text",
  "Field",
  "Repeat",
  "Conditional",
  "Image",
  "Table",
  "Checkbox",
  "Barcode",
  "Crosstab",
  "Chart",
];
check("block order is the catalog order", eq(blocks.map((b) => b.block), expectedOrder), blocks.map((b) => b.block).join(","));
check(
  "block labels come from the shared catalog",
  blocks.find((b) => b.block === "Field")?.label === "Field" &&
    blocks.find((b) => b.block === "Crosstab")?.label === "Crosstab"
);
check("block descriptions carry the block type", blocks.every((b) => b.description === b.block));
check("blocks carry no field binding", blocks.every((b) => b.fieldPath === undefined));

// ── fields: declared paths only, mapped to bound Field blocks ───────────────
const ir = {
  fields: [
    { path: "customer.name", type: "string" },
    { path: "   ", type: "string" },
    { path: "item.qty", type: "number" },
    { path: "", type: "string" },
  ],
};
const fields = fieldChoices(ir);
check(
  "declared fields map to bound Field choices",
  eq(fields, [
    { label: "customer.name", description: "field", block: "Field", fieldPath: "customer.name" },
    { label: "item.qty", description: "field", block: "Field", fieldPath: "item.qty" },
  ]),
  JSON.stringify(fields)
);
check("empty field paths are filtered", fields.length === 2 && fields.every((f) => f.label.trim() !== ""));
check("no declared fields → empty group", eq(fieldChoices({ fields: [] }), []));

// ── the two groups, in order ────────────────────────────────────────────────
const choices = insertChoices(ir);
check(
  "insertChoices returns blocks then fields",
  choices.blocks.length === expectedOrder.length && choices.fields.length === 2
);

// ── DM3: model-backed choices ──────────────────────────────────────────────
const modelIr = {
  dataSources: [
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
  ],
  fields: [],
  document: { id: "root", kind: "section", children: [] },
};
const withModel = insertChoices(modelIr);
check(
  "root model leaves join the Field choices",
  withModel.fields.some((choice) => choice.fieldPath === "data.customer.name"),
  JSON.stringify(withModel.fields)
);
check(
  "leaves below an array stay out of the root Field choices",
  !withModel.fields.some((choice) => choice.fieldPath === "data.lines.sku")
);
check(
  "root model arrays are Repeat choices with the default alias",
  withModel.collections.length === 1 &&
    withModel.collections[0].collectionPath === "data.lines" &&
    withModel.collections[0].alias === "line" &&
    withModel.collections[0].block === "Repeat",
  JSON.stringify(withModel.collections)
);
check(
  "model-less documents have no collection choices",
  insertChoices(ir).collections.length === 0
);

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\ninsertion choice checks passed");
