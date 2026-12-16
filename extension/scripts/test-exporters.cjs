// Exporter checks against the wasm core (rpt-export-wasm). These mirror the checks
// the TS baseline (exporters/, commit 11429ce) pinned before the Rust port; parity
// with the baseline was proven by scripts/test-export-parity.cjs at migration time.
const fs = require("fs");
const path = require("path");

const wasm = require(path.join(__dirname, "..", "vendor", "rpt-export", "rpt-export.js"));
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

const raw = (id, ir, options) =>
  JSON.parse(wasm.export_report(JSON.stringify(ir), id, JSON.stringify(options ?? {})));

// The structured result (D018 / CE5): a construct error fails the export.
const exp = (id, ir, options) => {
  const result = raw(id, ir, options);
  if (!result.ok) {
    throw new Error(
      `${id}: ${result.errors.map((error) => `${error.code}: ${error.message}`).join("; ")}`
    );
  }
  return result.files;
};

const fixture = JSON.parse(
  fs.readFileSync(path.join(repoRoot, "samples", "blank", "report.rpts"), "utf8")
);

// --- Handlebars -------------------------------------------------------------
const hbs = exp("handlebars", fixture);
check(
  "handlebars: three files",
  hbs.length === 3 && hbs.map((f) => f.path).join(",") === "report.hbs,sample-data.json,README.md"
);
const hbsTemplate = hbs.find((f) => f.path === "report.hbs").content;
check(
  "handlebars: each block",
  hbsTemplate.includes("{{#each items as |item|}}") && hbsTemplate.includes("{{/each}}")
);
check(
  "handlebars: repeat fields via alias",
  hbsTemplate.includes("{{item.sku}}") && hbsTemplate.includes("{{item.qty}}")
);
check(
  "handlebars: top-level fields",
  hbsTemplate.includes("{{customer.name}}") && hbsTemplate.includes("{{customer.country}}")
);
check("handlebars: literal text", hbsTemplate.includes(">Invoice</p>"));
check(
  "handlebars: @page css + header convention",
  hbsTemplate.includes("@page") &&
    hbsTemplate.includes('content: "{{reportName}}"') &&
    hbsTemplate.includes("counter(page)")
);
check("handlebars: no razor syntax", !hbsTemplate.includes("@Model"));

const sample = JSON.parse(hbs.find((f) => f.path === "sample-data.json").content);
check("sample-data: reportName", sample.reportName === "Blank report");
check(
  "sample-data: customer group",
  sample.customer && sample.customer.name === "Customer name" && sample.customer.country === "Country"
);
check(
  "sample-data: repeat rows",
  Array.isArray(sample.items) &&
    sample.items.length === 2 &&
    sample.items[0].sku === "SKU" &&
    sample.items[1].qty === 2
);

// --- Razor ------------------------------------------------------------------
const rz = exp("razor", fixture);
check(
  "razor: three files",
  rz.length === 3 && rz.map((f) => f.path).join(",") === "Report.cshtml,ReportModel.cs,README.md"
);
const cshtml = rz.find((f) => f.path === "Report.cshtml").content;
check("razor: model directive", cshtml.includes("@model RptStudio.Reports.ReportModel"));
check("razor: title", cshtml.includes("<title>@Model.ReportName</title>"));
check(
  "razor: escaped @page css",
  cshtml.includes("@@page") &&
    cshtml.includes("@@top-center") &&
    cshtml.includes("@@bottom-right") &&
    !/(?<!@)@page/.test(cshtml) &&
    !/(?<!@)@top-center/.test(cshtml)
);
check("razor: header convention rewritten", cshtml.includes('content: "@Model.ReportName"'));
check(
  "razor: foreach + alias fields",
  cshtml.includes("@foreach (var item in Model.Items)") &&
    cshtml.includes("@item.Sku") &&
    cshtml.includes("@item.Qty")
);
check(
  "razor: model field expressions",
  cshtml.includes("@Model.Customer.Name") && cshtml.includes("@Model.Customer.Country")
);

const cs = rz.find((f) => f.path === "ReportModel.cs").content;
check(
  "razor: namespace + root model",
  cs.includes("namespace RptStudio.Reports;") &&
    cs.includes("public class ReportModel") &&
    cs.includes("public string ReportName { get; set; } = string.Empty;")
);
check(
  "razor: field group class",
  cs.includes("public class Customer") &&
    cs.includes("public string Name { get; set; } = string.Empty;") &&
    cs.includes("public string Country { get; set; } = string.Empty;")
);
check(
  "razor: repeat collection + item class",
  cs.includes("public List<Item> Items { get; set; } = new();") &&
    cs.includes("public class Item") &&
    cs.includes("public string Sku { get; set; } = string.Empty;") &&
    cs.includes("public decimal Qty { get; set; }")
);
check(
  "razor: custom namespace option",
  exp("razor", fixture, { razorNamespace: "Acme.Print" })
    .find((f) => f.path === "ReportModel.cs")
    .content.includes("namespace Acme.Print;")
);

// --- Synthetic IR: styleHints, custom page size -----------------------------
const custom = JSON.parse(JSON.stringify(fixture));
custom.pageSetup.size = { width: 210, height: 297 };
custom.pageSetup.margins = { top: 10, right: 10, bottom: 10, left: 10 };
custom.document.children.push({
  id: "styledTitle",
  kind: "text",
  text: 'Hi <there> & "friends"',
  // WP6 closed styleHints struct (EXECUTIVE-PLAN §3.5): the pre-WP6 map keys
  // (textAlign, marginTop…) no longer read — struct keys only.
  styleHints: { fontSize: 14, hAlign: "center", color: "#036", bold: true },
});

const hbs2 = exp("handlebars", custom).find((f) => f.path === "report.hbs").content;
check(
  "styleHints to inline css (hbs)",
  hbs2.includes("font-size: 14pt; font-weight: 700; text-align: center; color: #036")
);
check(
  "html escaping of text nodes (hbs)",
  hbs2.includes("Hi &lt;there&gt; &amp; &quot;friends&quot;")
);
check(
  "custom page size + margins",
  hbs2.includes("size: 210mm 297mm") && hbs2.includes("margin: 10mm 10mm 10mm 10mm")
);

const rz2 = exp("razor", custom);
const cshtml2 = rz2.find((f) => f.path === "Report.cshtml").content;
check(
  "styleHints to inline css (razor)",
  cshtml2.includes("font-size: 14pt; font-weight: 700; text-align: center; color: #036")
);

// D018 / CE5: an unbound field / repeat without a collection is a structured
// error — the export fails and emits no files (no comment placeholder).
const strictCustom = JSON.parse(JSON.stringify(custom));
strictCustom.document.children.push({ id: "looseField", kind: "field" });
strictCustom.document.children.push({
  id: "looseRepeat",
  kind: "repeat",
  children: [{ id: "looseChild", kind: "text", text: "once" }],
});
const strictResult = raw("handlebars", strictCustom);
check("unbound field fails the export", strictResult.ok === false && strictResult.files.length === 0);
check(
  "unbound field error code",
  strictResult.errors.some((error) => error.code === "field.unbound" && error.nodeId === "looseField")
);
check(
  "repeat without collection error code",
  strictResult.errors.some(
    (error) => error.code === "repeat.collection" && error.nodeId === "looseRepeat"
  )
);
check(
  "no placeholder comment in the failed export",
  !JSON.stringify(strictResult.files).includes("rpt-studio:")
);

// WP6 strictness: the retired styleHints sinks (`margin*`, `width`, `display`)
// and unknown keys fail the read loudly - the export rejects the IR instead of
// silently dropping the declaration.
const retired = JSON.parse(JSON.stringify(fixture));
retired.document.children.push({
  id: "retiredStyle",
  kind: "text",
  text: "x",
  styleHints: { marginTop: 2 },
});
let retiredThrew = false;
try {
  exp("handlebars", retired);
} catch {
  retiredThrew = true;
}
check("retired styleHints key fails the read", retiredThrew);

const cs2 = rz2.find((f) => f.path === "ReportModel.cs").content;
check("model unaffected by unbound nodes", cs2.includes("public class ReportModel"));

// --- Conditional blocks --------------------------------------------------------
const condIr = JSON.parse(JSON.stringify(fixture));
condIr.fields.push(
  { path: "customer.isVip", type: "boolean", label: "VIP" },
  { path: "customer.status", type: "string", label: "Status" }
);
condIr.document.children.push(
  { id: "ifVip", kind: "conditional", children: [{ id: "vipNote", kind: "text", text: "VIP" }] },
  { id: "ifPaid", kind: "conditional", children: [{ id: "paidNote", kind: "text", text: "paid" }] }
);
condIr.document.children.find((n) => n.id === "itemsBlock").children.push({
  id: "ifQtyNode",
  kind: "conditional",
  children: [{ id: "ifQtyNote", kind: "text", text: "bulk" }],
});
condIr.conditions = [
  { nodeId: "ifVip", fieldPath: "customer.isVip", operator: "truthy" },
  { nodeId: "ifPaid", fieldPath: "customer.status", operator: "equals", value: "paid" },
  { nodeId: "ifQtyNode", fieldPath: "item.qty", operator: "equals", value: 10 },
];

const hbs3 = exp("handlebars", condIr);
const hbs3t = hbs3.find((f) => f.path === "report.hbs").content;
check(
  "conditional: if/unless/eq blocks (hbs)",
  hbs3t.includes("{{#if customer.isVip}}") &&
    hbs3t.includes("{{#if (eq customer.status \"paid\")}}") &&
    hbs3t.includes("{{#if (eq item.qty 10)}}") &&
    hbs3t.includes("{{/if}}")
);
check(
  "conditional: helper requirement documented (hbs)",
  hbs3.find((f) => f.path === "README.md").content.includes("Handlebars.registerHelper('eq'")
);

// D018 / CE5: every helper the generated template calls is documented for the
// host — the template never carries a helper call that cannot be resolved.
const hbsReadme = hbs3.find((f) => f.path === "README.md").content;
const helperCalls = new Set(
  [...hbs3t.matchAll(/\(([a-z][a-z0-9-]*)\s/g)].map((match) => match[1])
);
check(
  "conditional: every emitted helper is documented (hbs)",
  [...helperCalls].every((helper) => hbsReadme.includes(helper)),
  [...helperCalls].join(",")
);

const rz3 = exp("razor", condIr);
const cshtml3 = rz3.find((f) => f.path === "Report.cshtml").content;
check(
  "conditional: model expressions (razor)",
  cshtml3.includes("@if (Model.Customer.IsVip)") &&
    cshtml3.includes("@if (Model.Customer.Status == \"paid\")") &&
    cshtml3.includes("@if (item.Qty == 10m)")
);

// D018 / CE5: an unbound conditional is a structured error — no comment and
// no children-once fallback.
const strictCond = JSON.parse(JSON.stringify(condIr));
strictCond.document.children.push({
  id: "looseCond",
  kind: "conditional",
  children: [{ id: "looseNote", kind: "text", text: "fallback" }],
});
const strictCondResult = raw("handlebars", strictCond);
check(
  "unbound conditional fails the export",
  strictCondResult.ok === false &&
    strictCondResult.errors.some(
      (error) => error.code === "condition.unbound" && error.nodeId === "looseCond"
    )
);

const lq = exp("liquid", condIr);
check(
  "liquid: three files",
  lq.length === 3 && lq.map((f) => f.path).join(",") === "report.liquid,sample-data.json,README.md"
);
const lqt = lq.find((f) => f.path === "report.liquid").content;
check(
  "liquid: for + if + comparisons",
  lqt.includes("{% for item in items %}") &&
    lqt.includes("{{item.sku}}") &&
    lqt.includes("{{item.qty}}") &&
    lqt.includes("{% if customer.isVip %}") &&
    lqt.includes("{% if customer.status == \"paid\" %}") &&
    lqt.includes("{% if item.qty == 10 %}") &&
    lqt.includes("{% endif %}")
);
check(
  "liquid: @page css + header convention",
  lqt.includes("@page") && lqt.includes('content: "{{reportName}}"') && lqt.includes("counter(page)")
);
check("liquid: no razor syntax", !lqt.includes("@Model") && !lqt.includes("{%#"));
const liquidSample = JSON.parse(lq.find((f) => f.path === "sample-data.json").content);
check("liquid: sample-data reportName", liquidSample.reportName === "Blank report");

const vu = exp("vue", condIr);
check(
  "vue: two files",
  vu.length === 2 && vu.map((f) => f.path).join(",") === "Report.vue,README.md"
);
const vue = vu.find((f) => f.path === "Report.vue").content;
check(
  "vue: template structure + v-for",
  vue.startsWith("<template>") &&
    vue.includes("<script setup lang=\"ts\">") &&
    vue.includes("v-for=\"(item, itemIndex) in model.items\" :key=\"itemIndex\"") &&
    vue.includes("{{model.customer.name}}") &&
    vue.includes("{{item.sku}}")
);
check(
  "vue: conditional directives",
  vue.includes("v-if=\"model.customer.isVip\"") &&
    vue.includes("v-if=\"model.customer.status === 'paid'\"") &&
    vue.includes("v-if=\"item.qty === 10\"")
);
check(
  "vue: typed props + verbatim interfaces",
  vue.includes("defineProps<{") &&
    vue.includes("interface ReportModel") &&
    vue.includes("  reportName: string;") &&
    vue.includes("  items: Item[];") &&
    vue.includes("  sku: string;") &&
    vue.includes("  qty: number;")
);
check("vue: text nodes are v-pre", vue.includes("<p v-pre class=\"rs-text\""));
check(
  "vue: @page css with literal reportName header",
  vue.includes("@page") && vue.includes('content: "Blank report"') && vue.includes("counter(page)")
);

// --- Registry ----------------------------------------------------------------
check("registry: exporters list", wasm.exporters() === JSON.stringify([
  { id: "handlebars", name: "Handlebars (HTML)" },
  { id: "liquid", name: "Liquid (HTML)" },
  { id: "razor", name: "Razor (ASP.NET / RazorLight)" },
  { id: "vue", name: "Vue (SFC)" },
]));

if (failures > 0) {
  console.error(`\n${failures} check(s) failed.`);
  process.exit(1);
}
console.log("\nAll exporter checks passed.");