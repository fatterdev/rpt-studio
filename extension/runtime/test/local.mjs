// Node smoke harness for the @rpt-studio/runtime package: the browser bundle is
// exercised by consumers, this checks the engine contract (init via bytes, no
// fetch) and the committed dist shape.
import { readFileSync, existsSync } from "node:fs";
import { createRequire } from "node:module";
import { createRuntime } from "../dist/index.js";
import { initSync, render_to_html, render_to_pdf } from "../wasm/rpt-runtime.js";

const wasmPath = new URL("../wasm/rpt-runtime_bg.wasm", import.meta.url);

let failures = 0;
function check(name, cond) {
  if (cond) {
    console.log(`  ok  ${name}`);
  } else {
    failures++;
    console.error(`FAIL  ${name}`);
  }
}

// dist bundle shape: one ESM glue + the wasm asset it references.
check("dist/index.js exists", existsSync(new URL("../dist/index.js", import.meta.url)));
check("dist/rpt-runtime.wasm exists", existsSync(new URL("../dist/rpt-runtime.wasm", import.meta.url)));
const bundled = readFileSync(new URL("../dist/index.js", import.meta.url), "utf8");
check("dist glue references sibling wasm", bundled.includes("rpt-runtime.wasm"));

// Engine contract through the public facade (bytes, no fetch).
const runtime = await createRuntime({ wasm: readFileSync(wasmPath) });
// WP16: the runtime evaluates legacy v0/v1 and the v2 semantic form.
check("supportedFormatVersions", JSON.stringify(runtime.supportedFormatVersions) === '["0","1","2"]');

const template = {
  schemaVersion: "0",
  meta: { name: "Smoke" },
  pageSetup: {
    size: "A4",
    margins: { top: 20, right: 15, bottom: 20, left: 15 },
    runningHeader: "{{reportName}}",
    showPageNumbers: true,
  },
  fields: [{ path: "customer.name", type: "string" }],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "title", kind: "text", text: "Invoice" },
      { id: "who", kind: "field" },
    ],
  },
  bindings: [{ nodeId: "who", fieldPath: "customer.name" }],
  repeats: [],
  conditions: [],
};
const result = runtime.renderToHtml(template, { customer: { name: "Ada" } });
check("renderToHtml html", result.html.includes(">Invoice</p>") && result.html.includes(">Ada</span>"));
check("renderToHtml reportName convention", result.html.includes("content: \"Smoke\""));
check("renderToHtml no warnings", result.warnings.length === 0);

const bad = runtime.renderToHtml(template, {});
check("optional field absent warns value.missing",
  result.warnings.length === 0 && bad.ok === true && bad.warnings.length === 1 &&
  bad.warnings[0].code === "value.missing" && bad.warnings[0].severity === "warning");

check("sampleData derives fields", JSON.stringify(runtime.sampleData(template)).includes("Sample"));

// Totals (D014 / WP4): report-scope values keyed by total id; the exporter
// engine calls resolve against this map.
const totalsTemplate = {
  ...template,
  document: {
    ...template.document,
    children: [
      ...template.document.children,
      { id: "lines", kind: "repeat", children: [] },
    ],
  },
  repeats: [{ nodeId: "lines", collectionPath: "orderlines", alias: "orderlines" }],
  totals: [
    {
      id: "tQty",
      nodeIds: [],
      kind: "sum",
      fieldPath: "orderlines.qty",
      scope: "report",
    },
  ],
};
const totalsData = { orderlines: [{ qty: 4 }, { qty: 12 }] };
const totals = runtime.computeTotals(totalsTemplate, totalsData);
check("computeTotals report-scope value", totals.values.tQty === 16);
const totalsNoRows = runtime.computeTotals(totalsTemplate, {});
check("computeTotals no rows → 0 for sum", totalsNoRows.values.tQty === 0);

// v2: byte-direct PDF writer.
const pdf = runtime.renderToPdf(template, { customer: { name: "Ada" } });
const asLatin1 = (bytes) => Buffer.from(bytes).toString("latin1");
check("renderToPdf bytes are a PDF", pdf.bytes instanceof Uint8Array && asLatin1(pdf.bytes).startsWith("%PDF-1.4"));
check("renderToPdf ends with EOF", asLatin1(pdf.bytes).trimEnd().endsWith("%%EOF"));
check("renderToPdf warnings parity", pdf.warnings.length === 0);
const badPdf = runtime.renderToPdf(template, {});
check("renderToPdf optional field absent warns value.missing",
  badPdf.ok === true && badPdf.warnings.length === 1 && badPdf.warnings[0].code === "value.missing");
check("renderToPdf deterministic",
  Buffer.compare(Buffer.from(pdf.bytes), Buffer.from(runtime.renderToPdf(template, { customer: { name: "Ada" } }).bytes)) === 0);
check("renderToPdf A4 mediabox", asLatin1(pdf.bytes).includes("/MediaBox [ 0 0 595.28 841.89 ]"));

// Raw glue parity (same engine, sync init).
initSync({ module: readFileSync(wasmPath) });
{
  const raw = JSON.parse(render_to_html(JSON.stringify(template), "{}", "{}"));
  check(
    "raw glue render parity",
    raw.ok === true && raw.warnings.some((warning) => warning.code === "value.missing")
  );
}
const rawPdf = render_to_pdf(JSON.stringify(template), '{"customer":{"name":"Ada"}}', "{}");
check("raw glue render_to_pdf parity", rawPdf.ok === true && rawPdf.bytes instanceof Uint8Array &&
  asLatin1(rawPdf.bytes).startsWith("%PDF"));

// Crosstab facade (D014 / WP10, docs/FORMAT.md §Crosstab): the walk + table
// emit through the same engine the runtime renders with.
const crosstabTemplate = {
  schemaVersion: "1",
  meta: { name: "Pivot" },
  pageSetup: { size: "A4", margins: { top: 10, right: 10, bottom: 10, left: 10 } },
  layout: "positioned",
  fields: [
    { path: "region", type: "string" },
    { path: "quarter", type: "string" },
    { path: "amount", type: "number" },
  ],
  document: {
    id: "root",
    kind: "section",
    frame: { x: 0, y: 0, width: 190, height: 297 },
    children: [
      {
        id: "pivot",
        kind: "crosstab",
        crosstab: { rowKeyPath: "region", colKeyPath: "quarter", measurePath: "amount", agg: "sum" },
        frame: { x: 10, y: 10, width: 60, height: 30 },
      },
      { id: "detail", kind: "repeat", frame: { x: 0, y: 50, width: 190, height: 10 } },
    ],
  },
  bindings: [],
  repeats: [{ nodeId: "detail", collectionPath: "Sales", alias: "sales" }],
  conditions: [],
};
const pivotData = {
  Sales: [
    { region: "West", quarter: "Q1", amount: 10 },
    { region: "East", quarter: "Q1", amount: 20 },
    { region: "West", quarter: "Q1", amount: 5 },
  ],
};
const crosstabHtml = runtime.crosstabHtmlByNode(crosstabTemplate, pivotData, "pivot");
check("crosstabHtmlByNode table", crosstabHtml.includes('<table class="rs-crosstab" data-node-id="pivot">') &&
  crosstabHtml.includes("<td>Q1</td>") && crosstabHtml.includes("<td>15</td>"));
try {
  runtime.crosstabHtmlByNode(crosstabTemplate, pivotData, "nope");
  check("crosstabHtmlByNode rejection", false);
} catch (err) {
  check("crosstabHtmlByNode rejection", String(err).includes("does not exist"));
}

// WP16: v2 documents execute their inline registries (data/repeat/hideWhen)
// and the hybrid image sources; a v1 document and its v2 equivalent render the
// same HTML (the migration parity contract at the package boundary).
const v2Template = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "Smoke" },
  pageSetup: template.pageSetup,
  fields: template.fields,
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "title", kind: "text", text: "Invoice" },
      { id: "who", kind: "field", data: { fieldPath: "customer.name" } },
      {
        id: "lines",
        kind: "repeat",
        repeat: {
          collectionPath: "items",
          alias: "item",
          filter: { lang: "rhai", source: 'field("item.qty") > 0' },
        },
        children: [
          { id: "sku", kind: "field", data: { fieldPath: "item.sku" } },
          { id: "qty", kind: "field", data: { fieldPath: "item.qty" } },
          {
            id: "hidden",
            kind: "text",
            text: "hidden row",
            hideWhen: { lang: "rhai", source: 'field("item.qty") > 1' },
          },
        ],
      },
      { id: "totalQty", kind: "field", totalId: "tQty" },
      { id: "logo", kind: "image", image: { source: "assets/logo.png" } },
      { id: "noData", kind: "image" },
    ],
  },
  totals: [{ id: "tQty", kind: "sum", fieldPath: "item.qty", scope: "report" }],
  losses: [],
  decisions: [],
};
const v2Data = {
  customer: { name: "Ada" },
  items: [
    { sku: "A-1", qty: 2 },
    { sku: "B-2", qty: 0 },
  ],
};
const V2_PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
const V2_PNG = Buffer.from(V2_PNG_BASE64, "base64");
const v2Result = runtime.renderToHtml(v2Template, v2Data, {
  assets: { "assets/logo.png": V2_PNG },
});
check("v2 inline data + repeat + filter", v2Result.html.includes(">Ada</span>") &&
  v2Result.html.includes(">A-1</span>") && !v2Result.html.includes(">B-2</span>"));
check("v2 hideWhen hides", !v2Result.html.includes("hidden row"));
check("v2 external asset map", v2Result.html.includes(`data:image/png;base64,${V2_PNG_BASE64}`));
check("v2 missing image source warns value.missing", v2Result.ok === true && v2Result.warnings.some((warning) =>
  warning.code === "value.missing" && warning.nodeId === "noData"));
check("v2 totalId resolves over the selected rows", v2Result.html.includes(">2</span>"));
check("v2 computeTotals", runtime.computeTotals(v2Template, v2Data).values.tQty === 2);
const v2Pdf = runtime.renderToPdf(v2Template, v2Data, {
  assets: { "assets/logo.png": V2_PNG },
});
check("v2 PDF renders", v2Pdf.ok === true &&
  Buffer.from(v2Pdf.bytes).toString("latin1").startsWith("%PDF-1.4"));

const v2ParityTemplate = {
  ...v2Template,
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "title", kind: "text", text: "Invoice" },
      { id: "who", kind: "field", data: { fieldPath: "customer.name" } },
    ],
  },
};
const parityData = { customer: { name: "Ada" } };
check("v1/v2 HTML parity",
  runtime.renderToHtml(template, parityData).html ===
    runtime.renderToHtml(v2ParityTemplate, parityData).html);

// WP21: `.rptz` loadBytes — the node vendor facade packs, the web runtime
// decodes inside WASM and renders the same output as the template path.
const nodeRequire = createRequire(import.meta.url);
const nodeWasm = nodeRequire("../../vendor/rpt-runtime/rpt-runtime.js");
const sealedFiles = JSON.stringify({
  "sample-data.json": Buffer.from(
    JSON.stringify({ customer: { name: "Ada" }, items: [{ sku: "A-1", qty: 2 }] }),
    "utf8"
  ).toString("base64"),
  "assets/logo.png": "AQID",
});
const sealedBytes = nodeWasm.pack_reportset(JSON.stringify(v2Template), sealedFiles);
const loaded = runtime.loadBytes(new Uint8Array(sealedBytes));
check("loadBytes exposes the template", JSON.stringify(loaded.template) === JSON.stringify(v2Template));
check("loadBytes exposes base64 assets", loaded.assets["assets/logo.png"] === "AQID");
check("loadBytes exposes sampleData", loaded.sampleData?.customer?.name === "Ada");
check("loadBytes has no separate decompressor", typeof loaded.renderToHtml === "function");

const direct = runtime.renderToHtml(v2Template, v2Data, {
  assets: { "assets/logo.png": new Uint8Array([1, 2, 3]) },
});
const fromBytes = loaded.renderToHtml(v2Data);
check("loadBytes HTML parity", fromBytes.html === direct.html &&
  JSON.stringify(fromBytes.warnings) === JSON.stringify(direct.warnings));
const directPdf = runtime.renderToPdf(v2Template, v2Data, {
  assets: { "assets/logo.png": "AQID" },
});
const fromBytesPdf = loaded.renderToPdf(v2Data);
check("loadBytes PDF parity", Buffer.compare(Buffer.from(directPdf.bytes), Buffer.from(fromBytesPdf.bytes)) === 0);
check("loadBytes PDF warnings parity",
  JSON.stringify(fromBytesPdf.warnings) === JSON.stringify(directPdf.warnings));
const callerWins = loaded.renderToHtml(v2Data, {
  assets: { "assets/logo.png": "BAUG" },
});
check("caller assets win over container assets", callerWins.html.includes("data:image/png;base64,BAUG"));
let corruptSealed = false;
try {
  const corrupt = new Uint8Array(sealedBytes);
  corrupt[corrupt.length - 1] ^= 0xff;
  runtime.loadBytes(corrupt);
} catch {
  corruptSealed = true;
}
check("loadBytes rejects a corrupt container", corruptSealed);

if (failures > 0) {
  console.error(`\n${failures} check(s) failed.`);
  process.exit(1);
}
console.log("\nAll runtime package checks passed.");