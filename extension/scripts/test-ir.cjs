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

// --- pageSetupCss (unchanged) ----------------------------------------------
const css = irMod.pageSetupCss(blank.pageSetup);
check("css: @page size", css.includes("size: A4;"));
check("css: margins", css.includes("margin: 20mm 20mm 20mm 20mm;"));
check("css: custom size", irMod.pageSetupCss({ size: { width: 210, height: 297 }, margins: { top: 0, right: 0, bottom: 0, left: 0 } }).includes("size: 210mm 297mm;"));
check("css: running header token", irMod.pageSetupCss({ ...blank.pageSetup, runningHeader: "{{reportName}}" }).includes('"{{reportName}}"'));
check("css: page counter", irMod.pageSetupCss({ ...blank.pageSetup, showPageNumbers: true }).includes("counter(page)"));

console.log(failed === 0 ? "\nALL TESTS PASSED" : `\n${failed} TEST(S) FAILED`);
process.exit(failed === 0 ? 0 : 1);
