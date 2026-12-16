// Client runtime checks against the wasm core (rpt-runtime-wasm, nodejs build).
// Mirrors the strict rules of scripts/test-exporters.cjs: the runtime never
// invents data, degrades visibly, and shares the exporter HTML conventions.
const fs = require("fs");
const path = require("path");

const wasm = require(path.join(__dirname, "..", "vendor", "rpt-runtime", "rpt-runtime.js"));
const repoRoot = path.join(__dirname, "..", "..");

let failures = 0;
function check(name, cond) {
  if (cond) {
    console.log(`  ok  ${name}`);
  } else {
    failures++;
    console.error(`FAIL  ${name}`);
  }
}

const fixture = JSON.parse(
  fs.readFileSync(path.join(repoRoot, "samples", "blank", "report.rpts"), "utf8")
);

const irJson = JSON.stringify(fixture);
const render = (ir, data, options = {}) =>
  JSON.parse(wasm.render_to_html(JSON.stringify(ir), JSON.stringify(data ?? null), JSON.stringify(options)));

check("supported versions", wasm.supported_format_versions() === '["0","1","2"]');

// --- Happy path --------------------------------------------------------------
const data = {
  customer: { name: "Ada", country: "UK" },
  items: [
    { sku: "A-1", qty: 3 },
    { sku: "B-2", qty: 7 },
  ],
};
const out = render(fixture, data);
check("ok on full data", out.ok === true);
check("no warnings on full data", out.warnings.length === 0);
check("document shell", out.html.startsWith("<!doctype html>") && out.html.includes("</html>"));
check("literal text rendered", out.html.includes(">Invoice</p>"));
check("bound fields resolved", out.html.includes(">Ada</span>") && out.html.includes(">UK</span>"));
check("repeat rows iterate", out.html.includes(">A-1</span>") && out.html.includes(">B-2</span>"));
check("rs-* classes shared with exporters", out.html.includes('class="rs-text"') && out.html.includes('class="rs-repeat"') && out.html.includes('class="rs-field"'));
check("@page css + page counter", out.html.includes("@page") && out.html.includes("counter(page)"));
check("{{reportName}} resolved to meta.name", out.html.includes("content: \"Blank report\"") && !out.html.includes("{{reportName}}"));
check("title from convention", out.html.includes("<title>Blank report</title>"));
check(
  "data reportName wins",
  render(fixture, { reportName: "Custom", items: [] }).html.includes("<title>Custom</title>")
);

// --- Optional values: explicit empty value + warning -------------------------
const partial = render(fixture, { items: [{ sku: "x", qty: 1 }] });
check("ok with optional values absent", partial.ok === true);
check(
  "absent optional fields warn value.missing",
  partial.warnings.length === 2 && partial.warnings.every((w) => w.code === "value.missing")
);
check(
  "the explicit empty value renders",
  partial.html.includes('data-node-id="customerName"></span>') &&
    !partial.html.includes("rpt-studio:")
);
check("no invented data", !partial.html.includes("Customer name"));
check("warnings carry nodeId + severity", partial.warnings.every((w) => typeof w.nodeId === "string" && w.severity === "warning" && w.message.length > 0));

// D018 / CE5: a missing required collection is a structured error.
const noData = render(fixture, {});
check("missing repeat collection fails", noData.ok === false && noData.html === "");
check(
  "repeat.source error carries the node",
  noData.errors.some((w) => w.code === "repeat.source" && w.nodeId === "itemsBlock")
);

// --- Conditional evaluation --------------------------------------------------
const condIr = JSON.parse(irJson);
condIr.fields.push(
  { path: "customer.isVip", type: "boolean", label: "VIP" },
  { path: "customer.status", type: "string", label: "Status" }
);
condIr.document.children.push(
  { id: "ifVip", kind: "conditional", children: [{ id: "vipNote", kind: "text", text: "VIP" }] },
  { id: "ifPaid", kind: "conditional", children: [{ id: "paidNote", kind: "text", text: "paid" }] }
);
condIr.conditions = [
  { nodeId: "ifVip", fieldPath: "customer.isVip", operator: "truthy" },
  { nodeId: "ifPaid", fieldPath: "customer.status", operator: "equals", value: "paid" },
];

const condData = { customer: { name: "Ada", country: "UK", isVip: true, status: "paid" }, items: [] };
const condOut = render(condIr, condData);
check("truthy + equals hold", condOut.html.includes(">VIP</p>") && condOut.html.includes(">paid</p>"));

// D018 / CE5: an unbound conditional is a structured error.
const looseIr = JSON.parse(irJson);
looseIr.document.children.push({
  id: "looseCond",
  kind: "conditional",
  children: [{ id: "looseNote", kind: "text", text: "fallback" }],
});
const looseOut = render(looseIr, condData);
check("unbound conditional fails", looseOut.ok === false && looseOut.html === "");
check(
  "condition.unbound error carries the node",
  looseOut.errors.some((w) => w.code === "condition.unbound" && w.nodeId === "looseCond")
);

const condFalse = render(condIr, { ...condData, customer: { ...condData.customer, isVip: false, status: "open" } });
check("falsy comparison hides children", !condFalse.html.includes(">VIP</p>") && !condFalse.html.includes(">paid</p>"));

// Typed literals: "10" never equals 10.
const qtyIr = JSON.parse(irJson);
qtyIr.document.children.find((n) => n.id === "itemsBlock").children.push({
  id: "ifBulk",
  kind: "conditional",
  children: [{ id: "bulkNote", kind: "text", text: "bulk" }],
});
qtyIr.conditions = [{ nodeId: "ifBulk", fieldPath: "item.qty", operator: "equals", value: 10 }];
const bulkOut = render(qtyIr, { items: [{ sku: "a", qty: 10 }, { sku: "b", qty: "10" }] });
check("numeric equality inside repeat: only the typed row matches", bulkOut.html.split(">bulk</p>").length === 2);

// Unknown operator (additive enum, same schemaVersion): structured error.
const gtIr = JSON.parse(irJson);
gtIr.document.children.push({ id: "gtBlock", kind: "conditional", children: [{ id: "gtNote", kind: "text", text: "big" }] });
gtIr.conditions = [{ nodeId: "gtBlock", fieldPath: "customer.name", operator: "gt", value: "a" }];
const gtOut = render(gtIr, { customer: { name: "Ada", country: "UK" }, items: [] });
check("unknown operator fails", gtOut.ok === false && gtOut.html === "");
check(
  "condition.operator error carries the node",
  gtOut.errors.some((w) => w.code === "condition.operator" && w.nodeId === "gtBlock")
);

// --- Format + hygiene --------------------------------------------------------
const badVersion = JSON.parse(irJson);
badVersion.schemaVersion = "9";
let rejected = false;
try {
  wasm.render_to_html(JSON.stringify(badVersion), "{}", "{}");
} catch {
  rejected = true;
}
check("unsupported schemaVersion rejected loudly", rejected);

const xss = render(fixture, { customer: { name: "<script>alert(1)</script>", country: "UK" }, items: [] });
check("field values html-escaped", !xss.html.includes("<script>") && xss.html.includes("&lt;script&gt;"));

const sample = JSON.parse(wasm.sample_data(irJson));
check("sample_data matches exporter contract", sample.reportName === "Blank report" && Array.isArray(sample.items));

// --- v2: byte-direct PDF writer ----------------------------------------------
const toLatin1 = (result) => Buffer.from(result.bytes).toString("latin1");
const pdf = wasm.render_to_pdf(irJson, JSON.stringify(data), "{}");
check("render_to_pdf ok", pdf.ok === true);
const pdfLatin1 = toLatin1(pdf);
check("render_to_pdf emits a PDF file", pdfLatin1.startsWith("%PDF-1.4") && pdfLatin1.trimEnd().endsWith("%%EOF"));
check("render_to_pdf A4 mediabox", pdfLatin1.includes("/MediaBox [ 0 0 595.28 841.89 ]"));
check("render_to_pdf carries text", pdfLatin1.includes("(Invoice)") && pdfLatin1.includes("(Ada)"));
check("render_to_pdf page counter", pdfLatin1.includes("(1 / "));
const pdfPartial = wasm.render_to_pdf(irJson, JSON.stringify({ items: [{ sku: "x", qty: 1 }] }), "{}");
check("render_to_pdf ok with optional values absent", pdfPartial.ok === true);
const partialWarnings = JSON.parse(pdfPartial.warnings);
check(
  "render_to_pdf reports value.missing",
  partialWarnings.length === 2 && partialWarnings.every((w) => w.code === "value.missing")
);
check("render_to_pdf never invents data", !toLatin1(pdfPartial).includes("(Customer name)"));
const pdfFailed = wasm.render_to_pdf(irJson, "{}", "{}");
check("render_to_pdf fails on a required collection", pdfFailed.ok === false && pdfFailed.bytes.length === 0);
check(
  "render_to_pdf errors carry repeat.source",
  JSON.parse(pdfFailed.errors).some((w) => w.code === "repeat.source")
);
const again = wasm.render_to_pdf(irJson, JSON.stringify(data), "{}");
check("render_to_pdf deterministic", Buffer.compare(Buffer.from(pdf.bytes), Buffer.from(again.bytes)) === 0);
let rejectedPdf = false;
try {
  wasm.render_to_pdf(JSON.stringify({ ...fixture, schemaVersion: "9" }), "{}", "{}");
} catch {
  rejectedPdf = true;
}
check("render_to_pdf rejects unsupported schemaVersion", rejectedPdf);

// --- WP21: sealed container facade (pack / unpack / load_bytes) -------------
const manifestText = fs.readFileSync(path.join(repoRoot, "samples", "blank", "report.rpts"), "utf8");
const sealedBytes = wasm.pack_reportset(manifestText, "{}");
check("pack_reportset emits RPTZ bytes", sealedBytes instanceof Uint8Array && sealedBytes.length > 0);
check("probe_container accepts RPTZ", wasm.probe_container(sealedBytes) === true);
check("probe_container rejects garbage", wasm.probe_container(new Uint8Array([1, 2, 3])) === false);
const sealedLoaded = JSON.parse(wasm.load_bytes(sealedBytes));
check(
  "load_bytes round-trips the manifest byte-exactly",
  sealedLoaded.manifest === manifestText
);
check(
  "load_bytes empty companion maps",
  JSON.stringify(sealedLoaded.assets) === "{}" && sealedLoaded.sampleData === null
);
const sealedEntries = JSON.parse(wasm.unpack_container(sealedBytes));
check(
  "unpack_container returns the manifest entry",
  sealedEntries.length === 1 && sealedEntries[0].name === "report.rpts"
);
let corruptSealed = false;
{
  const corrupt = new Uint8Array(sealedBytes);
  corrupt[corrupt.length - 1] ^= 0xff;
  try {
    wasm.load_bytes(corrupt);
  } catch {
    corruptSealed = true;
  }
}
check("load_bytes rejects a corrupt container", corruptSealed);

if (failures > 0) {
  console.error(`\n${failures} check(s) failed.`);
  process.exit(1);
}
console.log("\nAll runtime checks passed.");