// v2 IR tests (D015 / WP20): the blank document, the Rust-core migration of a
// v0/v1 fixture (inline data/repeat/condition/hideWhen/totalId, no side
// registries), the canonical writer and the structured validator.
const fs = require("fs");
const path = require("path");
const os = require("os");

const extRoot = path.resolve(__dirname, "..");
const esbuild = require(path.join(extRoot, "node_modules", "esbuild"));
const out = path.join(os.tmpdir(), "rpt-ir-test.js");

esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "ir.ts")],
  bundle: true,
  format: "cjs",
  outfile: out,
  logLevel: "silent",
});

const irMod = require(out);
const wasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));

let failed = 0;
const check = (name, cond) => {
  console.log(`${cond ? "PASS" : "FAIL"} — ${name}`);
  if (!cond) failed++;
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const hasV1Registries = (ir) =>
  ["bindings", "repeats", "conditions", "visibilities", "assets"].some((key) => key in ir);

const PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

// --- blank document ---------------------------------------------------------
const blank = irMod.blankIr();
check("blank: schemaVersion 2", blank.schemaVersion === "2");
check("blank: canonical $schema", blank["$schema"] === irMod.SCHEMA_URL);
check("blank: positioned layout", blank.layout === "positioned");
check("blank: A4 + 20mm margins", eq(blank.pageSetup.size, "A4") && eq(blank.pageSetup.margins, { top: 20, right: 20, bottom: 20, left: 20 }));
check("blank: 12-column grid", blank.pageSetup.grid?.columns === 12);
check("blank: root content box 170×257", eq(blank.document.frame, { x: 0, y: 0, width: 170, height: 257 }));
check("blank: one empty section child", blank.document.children?.length === 1 && blank.document.children[0].id === "section-1" && blank.document.children[0].children?.length === 0);
check("blank: no v1 registries", !hasV1Registries(blank));
check("blank: empty dataSources/totals/losses/decisions", eq(blank.dataSources, []) && eq(blank.totals, []) && eq(blank.losses, []) && eq(blank.decisions, []));
const blankReport = JSON.parse(wasm.validate_report(JSON.stringify(blank)));
check("blank: validates through the v2 core", (blankReport.errors ?? []).length === 0);
check("blank: no validation warnings", (blankReport.warnings ?? []).length === 0);

// --- v1 sample migration ----------------------------------------------------
const fixturePath = path.resolve(extRoot, "..", "samples", "blank", "report.rpts");
const migrated = JSON.parse(wasm.migrate_report(fs.readFileSync(fixturePath, "utf8")));
check("sample: migrated flag", migrated.migrated === true);
check("sample: schemaVersion 2", migrated.ir.schemaVersion === "2");
check("sample: explicit layout kept", migrated.ir.layout === "flow");
check("sample: no v1 registries", !hasV1Registries(migrated.ir));
const customerName = migrated.ir.document.children.find((n) => n.id === "customerName");
check("sample: binding → node.data.fieldPath", customerName?.data?.fieldPath === "customer.name");
const itemsBlock = migrated.ir.document.children.find((n) => n.id === "itemsBlock");
check("sample: repeat → node.repeat", itemsBlock?.repeat?.collectionPath === "items" && itemsBlock?.repeat?.alias === "item");
check("sample: fields keep their declarations", migrated.ir.fields.some((f) => f.path === "customer.name" && f.type === "string"));

// --- full legacy construct migration (condition/visibility/total/asset) -----
const legacy = {
  schemaVersion: "0",
  layout: "flow",
  meta: { name: "Legacy fixture" },
  pageSetup: { size: "A4", margins: { top: 10, right: 10, bottom: 10, left: 10 } },
  fields: [{ path: "a.b", type: "string" }],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "field1", kind: "field" },
      { id: "cond1", kind: "conditional", children: [{ id: "note", kind: "text", text: "x" }] },
      { id: "total1", kind: "field" },
      { id: "img1", kind: "image", assetId: "img-001122334455" },
    ],
  },
  bindings: [{ nodeId: "field1", fieldPath: "a.b" }],
  repeats: [],
  conditions: [{ nodeId: "cond1", fieldPath: "a.b", operator: "truthy" }],
  visibilities: [{ nodeId: "field1", expr: null }],
  losses: [],
  decisions: [],
  totals: [{ id: "t1", nodeIds: ["total1"], kind: "sum", fieldPath: "a.b", scope: "report" }],
  assets: [{ id: "img-001122334455", mediaType: "image/png", dataBase64: PNG_BASE64 }],
};
const legacyMigrated = JSON.parse(wasm.migrate_report(JSON.stringify(legacy)));
const legacyIr = legacyMigrated.ir;
const legacyNodes = new Map(legacyIr.document.children.map((n) => [n.id, n]));
check("legacy: condition inlined", legacyNodes.get("cond1")?.condition?.fieldPath === "a.b" && legacyNodes.get("cond1")?.condition?.operator === "truthy");
check("legacy: hideWhen null stays hidden", legacyNodes.get("field1")?.hideWhen === null);
check("legacy: total display node carries totalId", legacyNodes.get("total1")?.totalId === "t1");
check("legacy: total no longer carries nodeIds", !("nodeIds" in legacyIr.totals[0]));
check("legacy: asset migrated to an image.source path", /^assets\//.test(legacyNodes.get("img1")?.image?.source ?? ""));
check("legacy: no v1 registries", !hasV1Registries(legacyIr));

// --- canonical writer -------------------------------------------------------
const canonical = wasm.write_report(JSON.stringify(migrated.ir));
check("write: starts with the canonical $schema key", canonical.startsWith('{\n  "$schema"'));
check("write: trailing newline", canonical.endsWith("\n"));
const written = JSON.parse(canonical);
check("write: schemaVersion 2 only", written.schemaVersion === "2");
check("write: layout kept", written.layout === "flow");
check("write: registries always present", Array.isArray(written.dataSources) && Array.isArray(written.totals) && Array.isArray(written.losses) && Array.isArray(written.decisions));
check("write: no v1 registries", !hasV1Registries(written));
check("write: idempotent", wasm.write_report(canonical) === canonical);

// --- validator --------------------------------------------------------------
const invalid = JSON.parse(JSON.stringify(blank));
invalid.document.children[0].children = [
  { id: "badField", kind: "field", frame: { x: 0, y: 0, width: 40, height: 10 }, data: { fieldPath: "" } },
];
const invalidReport = JSON.parse(wasm.validate_report(JSON.stringify(invalid)));
check("validate: invalid draft returns errors", (invalidReport.errors ?? []).length > 0);
check("validate: empty fieldPath code", invalidReport.errors.some((finding) => finding.code === "node.data-field-path"));

const additive = JSON.parse(JSON.stringify(blank));
additive.document.children[0].role = "mysteryRole";
const additiveReport = JSON.parse(wasm.validate_report(JSON.stringify(additive)));
check("validate: unknown additive enum is a warning", (additiveReport.warnings ?? []).some((finding) => finding.code === "node.unknown-role"));
check("validate: unknown enum is not an error", (additiveReport.errors ?? []).length === 0);

const unsupported = JSON.parse(wasm.validate_report(JSON.stringify({ schemaVersion: "9" })));
check("validate: unsupported version code", unsupported.errors?.[0]?.code === "schemaVersion.unsupported");
const unreadable = JSON.parse(wasm.validate_report("{"));
check("validate: unreadable JSON code", unreadable.errors?.[0]?.code === "read.invalid");

let writeRejected = false;
try {
  wasm.write_report(JSON.stringify(invalid));
} catch (err) {
  writeRejected = String(err).includes("node.data-field-path");
}
check("write: refuses an invalid draft", writeRejected);

// --- data model (D019 / DM1) -------------------------------------------------
// The neutral model contract: the Rust core validates it end to end, the JSON
// Schema accepts the same shape and rejects an unknown kind, and the canonical
// writer preserves both `dataSources[].model` and `fields[].modelPath`.
const modelFixture = {
  version: 1,
  root: {
    name: "order",
    kind: "object",
    label: "Order",
    children: [
      { name: "@id", kind: "number", sourcePath: "/id" },
      { name: "#text", kind: "string", nullable: true },
      { name: "customer", kind: "object", children: [{ name: "name", kind: "string" }] },
      {
        name: "lines",
        kind: "array",
        item: {
          name: "line",
          kind: "object",
          children: [
            { name: "sku", kind: "string" },
            { name: "qty", kind: "number" },
          ],
        },
      },
    ],
  },
};

const modeled = JSON.parse(JSON.stringify(blank));
modeled.dataSources = [{ id: "orders", kind: "json", model: modelFixture }];
modeled.fields = [
  { path: "item.sku", type: "string", sourceId: "orders", modelPath: "order.lines.sku" },
  { path: "customer", type: "string", sourceId: "orders", modelPath: "order.customer.name" },
];
const modeledReport = JSON.parse(wasm.validate_report(JSON.stringify(modeled)));
check("model: a complete model validates", (modeledReport.errors ?? []).length === 0);
check("model: no validation warnings", (modeledReport.warnings ?? []).length === 0);

const modeledWritten = JSON.parse(wasm.write_report(JSON.stringify(modeled)));
check("model: the writer keeps the model", eq(modeledWritten.dataSources[0].model, modelFixture));
check("model: the writer keeps modelPath", modeledWritten.fields[0].modelPath === "order.lines.sku");
check(
  "model: no model keys are fabricated",
  (written.dataSources ?? []).every((source) => !("model" in source)) &&
    (written.fields ?? []).every((field) => !("modelPath" in field))
);

const badKind = JSON.parse(JSON.stringify(modeled));
badKind.dataSources[0].model.root.children[0].kind = "table";
const badKindReport = JSON.parse(wasm.validate_report(JSON.stringify(badKind)));
check(
  "model: an unknown kind is a hard read error",
  badKindReport.errors?.[0]?.code === "read.invalid" &&
    String(badKindReport.errors[0].message).includes("unknown model kind")
);

const badModelPath = JSON.parse(JSON.stringify(modeled));
badModelPath.fields[0].modelPath = "order.lines.missing";
const badModelPathReport = JSON.parse(wasm.validate_report(JSON.stringify(badModelPath)));
check(
  "model: an unknown modelPath segment is an error",
  (badModelPathReport.errors ?? []).some(
    (finding) => finding.code === "field.model-path-unknown" && finding.path === "/fields/0/modelPath"
  )
);

const mismatched = JSON.parse(JSON.stringify(modeled));
mismatched.fields[0].type = "number";
const mismatchedReport = JSON.parse(wasm.validate_report(JSON.stringify(mismatched)));
check(
  "model: a modelPath type mismatch is an error",
  (mismatchedReport.errors ?? []).some(
    (finding) => finding.code === "field.model-path-type" && finding.path === "/fields/0/modelPath"
  )
);

// A small JSON Schema subset validator: the schema is the published contract,
// so the test reads the real document instead of a copy of its shape.
function schemaValidate(schema, root, value, at = "$") {
  if (schema.$ref) {
    let target = root;
    for (const part of schema.$ref.replace(/^#\//, "").split("/")) target = target[part];
    return schemaValidate(target, root, value, at);
  }
  const errors = [];
  if ("const" in schema && value !== schema.const) errors.push(`${at}: const`);
  if (schema.enum && !schema.enum.includes(value)) errors.push(`${at}: enum`);
  if (schema.type === "object") {
    if (typeof value !== "object" || value === null || Array.isArray(value)) {
      return [...errors, `${at}: object`];
    }
    for (const key of schema.required ?? []) if (!(key in value)) errors.push(`${at}: missing ${key}`);
    for (const [key, child] of Object.entries(value)) {
      if (schema.properties?.[key]) {
        errors.push(...schemaValidate(schema.properties[key], root, child, `${at}.${key}`));
      } else if (schema.additionalProperties === false) {
        errors.push(`${at}: additional ${key}`);
      }
    }
  } else if (schema.type === "array") {
    if (!Array.isArray(value)) return [...errors, `${at}: array`];
    if (schema.minItems !== undefined && value.length < schema.minItems) errors.push(`${at}: minItems`);
    (schema.items ? value : []).forEach((item, index) =>
      errors.push(...schemaValidate(schema.items, root, item, `${at}[${index}]`))
    );
  } else if (schema.type === "string") {
    if (typeof value !== "string") errors.push(`${at}: string`);
    else {
      if (schema.minLength !== undefined && value.length < schema.minLength) errors.push(`${at}: minLength`);
      if (schema.pattern && !new RegExp(schema.pattern).test(value)) errors.push(`${at}: pattern`);
    }
  } else if (schema.type === "number" || schema.type === "integer") {
    if (typeof value !== "number") errors.push(`${at}: number`);
  } else if (schema.type === "boolean") {
    if (typeof value !== "boolean") errors.push(`${at}: boolean`);
  }
  return errors;
}

const schemaDoc = JSON.parse(
  fs.readFileSync(path.resolve(extRoot, "..", "docs", "formats", "ir-schema-v2.json"), "utf8")
);
check("schema: dataSource carries the model", schemaDoc.$defs?.dataSource?.properties?.model?.$ref === "#/$defs/dataModel");
check("schema: field carries modelPath", schemaDoc.$defs?.field?.properties?.modelPath?.minLength === 1);
check("schema: the model version is 1", schemaDoc.$defs?.dataModel?.properties?.version?.const === 1);
check(
  "schema: the kind set is closed",
  eq(schemaDoc.$defs?.modelNode?.properties?.kind?.enum, [
    "object",
    "array",
    "string",
    "number",
    "date",
    "boolean",
    "mixed",
  ])
);
check("schema: model nodes are closed", schemaDoc.$defs?.modelNode?.additionalProperties === false);
check(
  "schema: accepts the complete model",
  schemaValidate({ $ref: "#/$defs/dataModel" }, schemaDoc, modelFixture).length === 0
);
const schemaBadKind = JSON.parse(JSON.stringify(modelFixture));
schemaBadKind.root.children[0].kind = "table";
check(
  "schema: rejects an unknown kind",
  schemaValidate({ $ref: "#/$defs/dataModel" }, schemaDoc, schemaBadKind).length > 0
);
const schemaExtraKey = JSON.parse(JSON.stringify(modelFixture));
schemaExtraKey.root.extra = true;
check(
  "schema: rejects an unknown model property",
  schemaValidate({ $ref: "#/$defs/dataModel" }, schemaDoc, schemaExtraKey).length > 0
);

// --- pageSetupCss (unchanged) ----------------------------------------------
const css = irMod.pageSetupCss(blank.pageSetup);
check("css: @page size", css.includes("size: A4;"));
check("css: margins", css.includes("margin: 20mm 20mm 20mm 20mm;"));
check("css: custom size", irMod.pageSetupCss({ size: { width: 210, height: 297 }, margins: { top: 0, right: 0, bottom: 0, left: 0 } }).includes("size: 210mm 297mm;"));
check("css: running header token", irMod.pageSetupCss({ ...blank.pageSetup, runningHeader: "{{reportName}}" }).includes('"{{reportName}}"'));
check("css: page counter", irMod.pageSetupCss({ ...blank.pageSetup, showPageNumbers: true }).includes("counter(page)"));

console.log(failed === 0 ? "\nALL TESTS PASSED" : `\n${failed} TEST(S) FAILED`);
process.exit(failed === 0 ? 0 : 1);
