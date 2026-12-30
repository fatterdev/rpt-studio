// d3 gate (REWRITE-PLAN §8): the shared renderer + chunker pipeline exercised
// headlessly on the neutral sample reportset — the same code path the canvas
// webview runs (renderIrToHtml → Paged.js → sheets with data-rs-* wrappers).
//
// Automates the automatable part of the d3 gate ("open → correct sheets");
// the interactive part (click/props/insert/save/undo) is the manual checklist.
import { Window } from "happy-dom";
import fs from "node:fs";
import path from "node:path";
import url from "node:url";
import { createRequire } from "node:module";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const require = createRequire(import.meta.url);
const runtimeWasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));

// ── DOM globals (same harness as the d1 spike) ──────────────────────────────
const win = new Window({ url: "http://localhost/rpt-studio-d3/" });
for (const k of [
  "window", "document", "Node", "NodeFilter", "HTMLElement", "Element", "Text",
  "Range", "Event", "CustomEvent", "MutationObserver", "DOMParser",
  "XMLSerializer", "CSSStyleSheet", "ResizeObserver", "DocumentFragment",
  "DocumentType", "Comment", "HTMLTemplateElement", "Attr", "NamedNodeMap",
]) {
  const v = win[k];
  if (v !== undefined) globalThis[k] = v;
}
Object.defineProperty(globalThis, "navigator", { value: win.navigator, configurable: true });
globalThis.requestAnimationFrame = (cb) => setTimeout(() => cb(performance.now()), 0);
globalThis.cancelAnimationFrame = (id) => clearTimeout(id);
Object.defineProperty(win.Element.prototype, "offsetParent", {
  get() { return this.parentElement; },
  configurable: true,
});

// ── bundle the renderer + ir (same modules the webview bundles) ─────────────
import esbuild from "esbuild";
const outDir = path.join(process.env.TEMP ?? "/tmp", "rpt-d3-gate");
fs.mkdirSync(outDir, { recursive: true });
const renderOut = path.join(outDir, "renderIr.js");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "webview", "src", "shared", "renderIr.ts")],
  bundle: true,
  format: "cjs",
  outfile: renderOut,
  logLevel: "silent",
});
const irOut = path.join(outDir, "ir.js");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "ir.ts")],
  bundle: true,
  format: "cjs",
  outfile: irOut,
  logLevel: "silent",
});
const renderMod = await import(url.pathToFileURL(renderOut).href);
const irMod = await import(url.pathToFileURL(irOut).href);
const renderIrToHtml = renderMod.renderIrToHtml ?? renderMod.default?.renderIrToHtml;
const renderPositionedToHtml = renderMod.renderPositionedToHtml ?? renderMod.default?.renderPositionedToHtml;
const setExprEvaluator = renderMod.setExprEvaluator ?? renderMod.default?.setExprEvaluator;
const pageSetupCss = irMod.pageSetupCss ?? irMod.default?.pageSetupCss;
if (typeof renderIrToHtml !== "function" || typeof pageSetupCss !== "function" || typeof renderPositionedToHtml !== "function") {
  console.error("FAIL — bundle exports missing", { renderIrToHtml: typeof renderIrToHtml, renderPositionedToHtml: typeof renderPositionedToHtml, pageSetupCss: typeof pageSetupCss });
  process.exit(1);
}

const { Previewer } = await import("pagedjs");

const BREAK_HINT_CSS = `
.rs-break-before-page { break-before: page; }
.rs-break-before-avoid { break-before: avoid; }
.rs-break-after-page { break-after: page; }
.rs-break-after-avoid { break-after: avoid; }
.rs-keep { break-inside: avoid; }
`;

// ── fixture: legacy sample migrated through the v2 core + forced break ──────
// The canvas only ever sees v2 (the host migrates on open).
const ir = JSON.parse(
  runtimeWasm.migrate_report(
    fs.readFileSync(path.join(extRoot, "..", "samples", "blank", "report.rpts"), "utf8")
  )
).ir;
// cover/data/back structure through §5 styleHints (additive, host-ops editable).
// A break before the very first block is a documented no-op (CSS break spec:
// nothing precedes it), so the forced breaks sit mid-document.
ir.document.children[3].styleHints = { breakBefore: "page" }; // itemsBlock
ir.document.children.push({
  id: "backCover",
  kind: "section",
  styleHints: { breakBefore: "page" },
  children: [{ id: "closingNote", kind: "text", text: "Thank you for your business." }],
});
const sample = {
  customer: { name: "Acme S.p.A.", country: "IT" },
  items: [
    { sku: "SKU-1", qty: 3 },
    { sku: "SKU-2", qty: 1 },
  ],
};

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} — ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

// ── renderer assertions ─────────────────────────────────────────────────────
const html = renderIrToHtml(ir, { mode: "design" });
check("design: field placeholders speak", html.includes("{{ customer.name }}"));
check(
  "design: field placeholders carry the full binding path as title",
  html.includes('title="customer.name"') && html.includes('title="item.sku"')
);
check(
  "design: placeholders clip via the design-only inner text span",
  /class="[^"]*rs-field--design/.test(html) && html.includes('<span class="rs-field-text">')
);
const sharedCss = fs.readFileSync(
  path.join(extRoot, "webview", "src", "shared", "renderIr.css"),
  "utf8"
);
check(
  "css: clipping is scoped to design placeholders (data values keep wrapping)",
  sharedCss.includes(".rs-field--design > .rs-field-text") &&
    sharedCss.includes("text-overflow: ellipsis") &&
    !/\.rs-field\.rs-selected\s*\{\s*overflow:\s*visible/.test(sharedCss)
);
check("design: repeat tag speaks", /repeat items as item/.test(html));
check("wrappers carry data-rs-id/kind/parent/index", /data-rs-id="docTitle"/.test(html) && /data-rs-kind="text"/.test(html) && /data-rs-parent="root"/.test(html) && /data-rs-index="1"/.test(html));
check("break hints become classes", /class="[^"]*rs-section[^"]*rs-break-before-page/.test(html));

const dataHtml = renderIrToHtml(ir, { mode: "data", sample });
check("data: bindings evaluated", dataHtml.includes("Acme S.p.A.") && dataHtml.includes("SKU-2"));
check(
  "data: evaluated values are not design-clipped",
  !dataHtml.includes("rs-field--design") && !dataHtml.includes("rs-field-text")
);
check("data: repeat iterates the collection", (dataHtml.match(/SKU-/g) ?? []).length === 2);

// Attribute escaping: a quote-bearing node id or error title must round-trip
// as an attribute value and must not create a new attribute or element.
const evilId = `x" onmouseover='alert(1)' data-evil="`;
const evilReason = `bad "value" 'here'`;
const quotedFlow = JSON.parse(JSON.stringify(ir));
quotedFlow.document.children[0].id = evilId;
quotedFlow.document.children.push({
  id: evilId,
  kind: "field",
  data: { expr: { lang: "rhai", source: "boom" } },
});
setExprEvaluator(() => {
  throw new Error(evilReason);
});
const quotedFlowHtml = renderIrToHtml(quotedFlow, { mode: "data", sample: {} });
setExprEvaluator(undefined);
{
  const qDoc = win.document;
  qDoc.body.innerHTML = `<div id="q-flow">${quotedFlowHtml}</div>`;
  const host = qDoc.getElementById("q-flow");
  const ids = [...host.querySelectorAll("[data-rs-id]")].map((el) => el.getAttribute("data-rs-id"));
  check(
    "flow: quote-bearing ids round-trip as attribute values",
    ids.filter((id) => id === evilId).length >= 2
  );
  check(
    "flow: quote-bearing ids create no injected attributes",
    !host.querySelector("[onmouseover], [data-evil]")
  );
  check(
    "flow: quote-bearing error titles round-trip",
    [...host.querySelectorAll("[title]")].some((el) => el.getAttribute("title") === evilReason)
  );
  qDoc.getElementById("q-flow")?.remove();
}

const missingDiagnostics = [];
const missingHtml = renderIrToHtml(ir, {
  mode: "data",
  sample: {},
  onDiagnostic: (diagnostic) => missingDiagnostics.push(diagnostic),
});
check(
  "data: missing optional values render empty (no neutral dash)",
  !missingHtml.includes("rs-field--missing") && !missingHtml.includes(">—<")
);
check(
  "data: missing optional values report value.missing",
  missingDiagnostics.some((diagnostic) => diagnostic.code === "value.missing")
);

// ── TS renderer exact-case lookup (walk + fieldFormatFor) ───────────────────
const caseIr = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "case-lookup" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [],
  fields: [
    { path: "Customer.FullName", type: "number", format: { kind: "number", pattern: "0.00" } },
    { path: "amount", type: "number", format: { kind: "number", pattern: "#,##0.00" } },
    {
      path: "sp_source.Value",
      type: "number",
      sourceId: "sp_Source",
      modelPath: "sp_Source.Value",
      format: { kind: "number", pattern: "#,##0.00" },
    },
  ],
  totals: [],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "exactFieldPath", kind: "field", data: { fieldPath: "Customer.FullName" } },
      { id: "ciField", kind: "field", data: { fieldPath: "customer.fullname" } },
      { id: "exactRestField", kind: "field", data: { fieldPath: "Rows.amount" } },
      { id: "ciRestField", kind: "field", data: { fieldPath: "Rows.AMOUNT" } },
      { id: "modelPathField", kind: "field", data: { fieldPath: "sp_Source.Value" } },
      { id: "modelPathMismatch", kind: "field", data: { fieldPath: "sp_source.value" } },
      { id: "exactField", kind: "field", data: { fieldPath: "name" } },
      { id: "foldField", kind: "field", data: { fieldPath: "AGE" } },
      { id: "ambigField", kind: "field", data: { fieldPath: "TITLE" } },
    ],
  },
};
const caseHtml = renderIrToHtml(caseIr, {
  mode: "data",
  sample: {
    Customer: { FullName: 12.5 },
    customer: { fullname: 7.5 },
    Rows: { amount: 1234.5, AMOUNT: 4321 },
    sp_Source: [{ Value: 1234.5 }],
    sp_source: [{ value: 99 }],
    name: "lower",
    Name: "upper",
    age: 42,
    Title: "A",
    title: "B",
  },
});
const caseDoc = win.document;
caseDoc.body.innerHTML = `<div id="case-parse">${caseHtml}</div>`;
const caseText = (id) =>
  caseDoc.querySelector(`#case-parse [data-rs-id="${id}"]`)?.textContent ?? "";
check(
  "data: exact key and exact field path format",
  caseText("exactFieldPath") === "12.50",
  caseText("exactFieldPath")
);
check(
  "data: case-mismatched field path resolves the value raw without format",
  caseText("ciField") === "7.5",
  caseText("ciField")
);
check(
  "data: rest-stripped format lookup matches the catalog path exactly",
  caseText("exactRestField") === "1,234.50",
  caseText("exactRestField")
);
check(
  "data: rest-stripped format lookup is case-sensitive",
  caseText("ciRestField") === "4321",
  caseText("ciRestField")
);
check(
  "data: exact modelPath binding finds the alias field format (D023 structural, no case fold)",
  caseText("modelPathField") === "1,234.50" && caseText("modelPathMismatch") === "99",
  `${caseText("modelPathField")}|${caseText("modelPathMismatch")}`
);
check("data: exact object key wins over a case variant", caseText("exactField") === "lower");
check("data: case-mismatched key resolves nothing", caseText("foldField") === "");
check("data: case-mismatched key with variants resolves nothing", caseText("ambigField") === "");
caseDoc.getElementById("case-parse")?.remove();

// ── own-key safety, numeric segment parity, attribute escaping ──────────────
const ownKeyIr = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "own-keys" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [],
  fields: [],
  totals: [],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "ownToString", kind: "field", data: { fieldPath: "toString" } },
      { id: "protoConstructor", kind: "field", data: { fieldPath: "constructor" } },
      { id: "protoChain", kind: "field", data: { fieldPath: "constructor.name" } },
      { id: "protoObject", kind: "field", data: { fieldPath: "__proto__" } },
      { id: "protoToString", kind: "field", data: { fieldPath: "toString.name" } },
    ],
  },
};
const ownKeyHtml = renderIrToHtml(ownKeyIr, {
  mode: "data",
  sample: { toString: "own", name: "Ada" },
});
const ownKeyDoc = win.document;
ownKeyDoc.body.innerHTML = `<div id="own-key-parse">${ownKeyHtml}</div>`;
const ownKeyText = (id) =>
  ownKeyDoc.querySelector(`#own-key-parse [data-rs-id="${id}"]`)?.textContent ?? "";
check("data: own object key resolves", ownKeyText("ownToString") === "own", ownKeyText("ownToString"));
check(
  "data: prototype keys do not resolve through the prototype chain",
  ownKeyText("protoConstructor") === "" &&
    ownKeyText("protoChain") === "" &&
    ownKeyText("protoObject") === "" &&
    ownKeyText("protoToString") === "",
  [
    ownKeyText("protoConstructor"),
    ownKeyText("protoChain"),
    ownKeyText("protoObject"),
    ownKeyText("protoToString"),
  ].join("|")
);
ownKeyDoc.getElementById("own-key-parse")?.remove();

const numericPathIr = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "numeric-path" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [],
  fields: [],
  totals: [],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "numExplicit", kind: "field", data: { fieldPath: "rows.0.sku" } },
      { id: "numLeadingZero", kind: "field", data: { fieldPath: "rows.01.sku" } },
      { id: "numHex", kind: "field", data: { fieldPath: "rows.0x1" } },
      { id: "numExponent", kind: "field", data: { fieldPath: "rows.1e0.sku" } },
      { id: "numD022", kind: "field", data: { fieldPath: "rows.sku" } },
    ],
  },
};
const numericPathHtml = renderIrToHtml(numericPathIr, {
  mode: "data",
  sample: {
    rows: [
      { "0x1": "first-prop", sku: "R0" },
      { sku: "R1" },
      { sku: "R2" },
    ],
  },
});
const numericPathDoc = win.document;
numericPathDoc.body.innerHTML = `<div id="num-path-parse">${numericPathHtml}</div>`;
const numericPathText = (id) =>
  numericPathDoc.querySelector(`#num-path-parse [data-rs-id="${id}"]`)?.textContent ?? "";
check(
  "data: explicit numeric array index resolves",
  numericPathText("numExplicit") === "R0",
  numericPathText("numExplicit")
);
check(
  "data: leading-zero decimal segment is numeric like Rust usize",
  numericPathText("numLeadingZero") === "R1",
  numericPathText("numLeadingZero")
);
check(
  "data: hex-like segment is non-numeric and follows D022 first-row key lookup",
  numericPathText("numHex") === "first-prop",
  numericPathText("numHex")
);
check(
  "data: exponent segment is non-numeric and does not index the array",
  numericPathText("numExponent") === "",
  numericPathText("numExponent")
);
check(
  "data: non-numeric array segment reads the first row key",
  numericPathText("numD022") === "R0",
  numericPathText("numD022")
);
numericPathDoc.getElementById("num-path-parse")?.remove();

const quotedIr = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "attribute-escape" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [],
  fields: [],
  totals: [],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "quotedField", kind: "field", data: { fieldPath: 'a"b<c>d' } },
    ],
  },
};
const quotedHtml = renderIrToHtml(quotedIr, { mode: "design" });
check(
  "design: title and data attributes escape quotes and markup",
  quotedHtml.includes('title="a&quot;b&lt;c&gt;d"') &&
    quotedHtml.includes('data-rs-id="quotedField"') &&
    !quotedHtml.includes('title="a"b<c>d"'),
  quotedHtml
);

// ── formatter parity with adapt_fields (path + exact modelPath aliases) ─────
const formatParityIr = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "format-parity" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [],
  fields: [
    {
      path: "line.sku",
      type: "number",
      modelPath: "data.lines.sku",
      format: { kind: "number", pattern: "0.00" },
    },
    {
      path: "line.amount",
      type: "number",
      modelPath: "data.lines.amount",
      format: { kind: "number", pattern: "0.0" },
    },
    {
      path: "data.lines.amount",
      type: "number",
      format: { kind: "number", pattern: "0.000" },
    },
  ],
  totals: [],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "modelRest", kind: "field", data: { fieldPath: "item.data.lines.sku" } },
      { id: "modelRestAmount", kind: "field", data: { fieldPath: "item.data.lines.amount" } },
      { id: "collision", kind: "field", data: { fieldPath: "data.lines.amount" } },
    ],
  },
};
const formatParityHtml = renderIrToHtml(formatParityIr, {
  mode: "data",
  sample: {
    item: { data: { lines: { sku: 12.5, amount: 7 } } },
    data: { lines: { amount: 9 } },
  },
});
const formatParityDoc = win.document;
formatParityDoc.body.innerHTML = `<div id="format-parity-parse">${formatParityHtml}</div>`;
const formatParityText = (id) =>
  formatParityDoc.querySelector(`#format-parity-parse [data-rs-id="${id}"]`)?.textContent ?? "";
check(
  "data: rest-stripped modelPath alias formats like Rust adapt_fields",
  formatParityText("modelRest") === "12.50",
  formatParityText("modelRest")
);
check(
  "data: rest-stripped modelPath alias amount formats",
  formatParityText("modelRestAmount") === "7.0",
  formatParityText("modelRestAmount")
);
check(
  "data: exact match order follows adapt_fields (earlier modelPath alias wins collision)",
  formatParityText("collision") === "9.0",
  formatParityText("collision")
);
formatParityDoc.getElementById("format-parity-parse")?.remove();

// ── required-field lookup with numeric modelPath segments ───────────────────
const numericRequiredIr = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "numeric-required" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [
    {
      id: "crm",
      kind: "json",
      model: {
        version: 1,
        root: {
          name: "Data",
          kind: "array",
          item: {
            name: "row",
            kind: "object",
            children: [{ name: "Name", kind: "string", nullable: false }],
          },
        },
      },
    },
  ],
  fields: [
    {
      path: "Data.0.Name",
      type: "string",
      sourceId: "crm",
      modelPath: "Data.0.Name",
    },
    {
      path: "Data.0.Nope",
      type: "string",
      sourceId: "crm",
      modelPath: "Data.0.Nope",
    },
  ],
  totals: [],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "reqNumeric", kind: "field", data: { fieldPath: "Data.0.Name" } },
      { id: "badNumeric", kind: "field", data: { fieldPath: "Data.0.Nope" } },
    ],
  },
};
const numericRequiredDiagnostics = [];
renderIrToHtml(numericRequiredIr, {
  mode: "data",
  sample: {},
  onDiagnostic: (diagnostic) => numericRequiredDiagnostics.push(diagnostic),
});
check(
  "data: numeric modelPath leaf marks its field required",
  numericRequiredDiagnostics.some(
    (diagnostic) =>
      diagnostic.code === "value.required" && diagnostic.nodeId === "reqNumeric"
  ) &&
    !numericRequiredDiagnostics.some(
      (diagnostic) =>
        diagnostic.code === "value.required" && diagnostic.nodeId === "badNumeric"
    ) &&
    numericRequiredDiagnostics.some(
      (diagnostic) =>
        diagnostic.code === "value.missing" && diagnostic.nodeId === "badNumeric"
    ),
  JSON.stringify(numericRequiredDiagnostics)
);

// ── D022 array paths, exact scope aliases, exact modelPath (flow + positioned)
const arrayFlowIr = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "array-flow" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [
    {
      id: "crm",
      kind: "json",
      model: {
        version: 1,
        root: {
          name: "Data",
          kind: "object",
          children: [
            {
              name: "Customer",
              kind: "object",
              children: [{ name: "Name", kind: "string", nullable: false }],
            },
          ],
        },
      },
    },
  ],
  fields: [
    {
      path: "Customer.Name",
      type: "string",
      sourceId: "crm",
      modelPath: "Data.Customer.Name",
    },
  ],
  totals: [],
  document: {
    id: "root",
    kind: "section",
    children: [
      { id: "flowTarga", kind: "field", data: { fieldPath: "sp_NoloVeicolo_Dettaglio.targa" } },
      { id: "flowNumeric", kind: "field", data: { fieldPath: "items.1.sku" } },
      { id: "flowEmpty", kind: "field", data: { fieldPath: "empty.targa" } },
      { id: "flowCase", kind: "field", data: { fieldPath: "SP_NOLOVEICOLO_DETTAGLIO.TARGA" } },
      { id: "flowRequired", kind: "field", data: { fieldPath: "Customer.Name" } },
      {
        id: "flowRepeat",
        kind: "repeat",
        repeat: { collectionPath: "orderlines", alias: "LineItem" },
        children: [
          { id: "flowSku", kind: "field", data: { fieldPath: "LineItem.sku" } },
          { id: "flowSkuMismatch", kind: "field", data: { fieldPath: "lineitem.sku" } },
        ],
      },
      {
        id: "outerRepeat",
        kind: "repeat",
        repeat: { collectionPath: "groups", alias: "LineItem" },
        children: [
          { id: "outerSku", kind: "field", data: { fieldPath: "LineItem.sku" } },
          {
            id: "innerRepeat",
            kind: "repeat",
            repeat: { collectionPath: "lines", alias: "LINE" },
            children: [{ id: "ambigSku", kind: "field", data: { fieldPath: "lineitem.sku" } }],
          },
        ],
      },
    ],
  },
};
const arrayFlowDiagnostics = [];
const arrayFlowHtml = renderIrToHtml(arrayFlowIr, {
  mode: "data",
  sample: {
    sp_NoloVeicolo_Dettaglio: [{ targa: "AB123" }, { targa: "CD456" }],
    items: [{ sku: "I-0" }, { sku: "I-1" }],
    empty: [],
    orderlines: [{ sku: "S-1" }, { sku: "S-2" }],
    groups: [{ sku: "OUTER", lines: [{ sku: "INNER" }] }],
  },
  onDiagnostic: (diagnostic) => arrayFlowDiagnostics.push(diagnostic),
});
const arrayDoc = win.document;
arrayDoc.body.innerHTML = `<div id="array-parse">${arrayFlowHtml}</div>`;
const arrayText = (id) =>
  arrayDoc.querySelector(`#array-parse [data-rs-id="${id}"]`)?.textContent ?? "";
const arrayTexts = (id) =>
  [...arrayDoc.querySelectorAll(`#array-parse [data-rs-id="${id}"]`)].map(
    (node) => node.textContent ?? ""
  );
check(
  "data: root array column path resolves first row",
  arrayText("flowTarga") === "AB123",
  arrayText("flowTarga")
);
check(
  "data: case-mismatched root array path resolves nothing",
  arrayText("flowCase") === "",
  arrayText("flowCase")
);
check(
  "data: numeric path still indexes array row",
  arrayText("flowNumeric") === "I-1",
  arrayText("flowNumeric")
);
check("data: empty array path renders missing", arrayText("flowEmpty") === "", arrayText("flowEmpty"));
check(
  "data: exact repeat alias resolves row fields",
  arrayTexts("flowSku").join(",") === "S-1,S-2",
  arrayTexts("flowSku").join(",")
);
check(
  "data: case-mismatched repeat alias resolves nothing",
  arrayTexts("flowSkuMismatch").join(",") === ",",
  arrayTexts("flowSkuMismatch").join(",")
);
check(
  "data: nested case-mismatched alias resolves nothing while exact head resolves",
  arrayText("outerSku") === "OUTER" && arrayText("ambigSku") === "",
  `${arrayText("outerSku")}|${arrayText("ambigSku")}`
);
check(
  "data: exact modelPath marks the required field so its missing value is reported",
  arrayFlowDiagnostics.some(
    (diagnostic) => diagnostic.code === "value.required" && diagnostic.nodeId === "flowRequired"
  )
);
arrayDoc.getElementById("array-parse")?.remove();

// Positioned: root array in a page-header field, exact group/total paths,
// and an exact repeat alias resolving row fields.
const arrayPositionedIr = {
  schemaVersion: "2",
  layout: "positioned",
  meta: { name: "array-positioned" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [],
  fields: [],
  totals: [
    {
      id: "tGroupQty",
      kind: "sum",
      fieldPath: "LineItem.qty",
      scope: "group",
      resetOn: "LineItem.region",
    },
    { id: "tReportQty", kind: "sum", fieldPath: "LineItem.qty", scope: "report" },
  ],
  document: {
    id: "root",
    kind: "section",
    frame: { x: 0, y: 0, width: 170, height: 257 },
    children: [
      {
        id: "pageHead",
        kind: "section",
        role: "pageHeader",
        frame: { x: 0, y: 0, width: 170, height: 12 },
        children: [
          {
            id: "headTarga",
            kind: "field",
            data: { fieldPath: "sp_NoloVeicolo_Dettaglio.targa" },
            frame: { x: 0, y: 0, width: 80, height: 5 },
          },
          {
            id: "reportQty",
            kind: "field",
            totalId: "tReportQty",
            frame: { x: 80, y: 0, width: 40, height: 5 },
          },
        ],
      },
      {
        id: "lines",
        kind: "repeat",
        frame: { x: 0, y: 0, width: 170, height: 6 },
        repeat: {
          collectionPath: "orderlines",
          alias: "LineItem",
          groups: [
            {
              id: "gRegion",
              keyPath: "LineItem.region",
              sortDir: "none",
              footer: {
                id: "groupFoot",
                kind: "section",
                frame: { x: 0, y: 0, width: 170, height: 6 },
                children: [
                  {
                    id: "groupQty",
                    kind: "field",
                    totalId: "tGroupQty",
                    frame: { x: 0, y: 0, width: 40, height: 5 },
                  },
                ],
              },
            },
          ],
        },
        children: [
          {
            id: "lineSku",
            kind: "field",
            data: { fieldPath: "LineItem.sku" },
            frame: { x: 0, y: 0, width: 80, height: 5 },
          },
          {
            id: "lineMismatch",
            kind: "field",
            data: { fieldPath: "lineitem.sku" },
            frame: { x: 0, y: 0, width: 80, height: 5 },
          },
        ],
      },
    ],
  },
};
const arrayPositionedDiagnostics = [];
const arrayPositionedHtml = renderPositionedToHtml(arrayPositionedIr, {
  mode: "data",
  sample: {
    sp_NoloVeicolo_Dettaglio: [{ targa: "AB123" }, { targa: "CD456" }],
    orderlines: [
      { region: "West", sku: "S-1", qty: 2 },
      { region: "West", sku: "S-2", qty: 3 },
      { region: "East", sku: "S-3", qty: 7 },
    ],
  },
  onDiagnostic: (diagnostic) => arrayPositionedDiagnostics.push(diagnostic),
});
const arrayPosDoc = win.document;
arrayPosDoc.body.innerHTML = `<div id="array-pos-parse">${arrayPositionedHtml}</div>`;
const arrayPosText = (id) =>
  arrayPosDoc.querySelector(`#array-pos-parse [data-rs-id="${id}"]`)?.textContent ?? "";
const arrayPosTexts = (id) =>
  [...arrayPosDoc.querySelectorAll(`#array-pos-parse [data-rs-id="${id}"]`)].map(
    (node) => node.textContent ?? ""
  );
check(
  "positioned data: page-header root array field resolves first row",
  arrayPosText("headTarga") === "AB123" && !arrayPositionedHtml.includes("CD456"),
  arrayPosText("headTarga")
);
check(
  "positioned data: exact repeat alias resolves row fields",
  arrayPosTexts("lineSku").join(",") === "S-1,S-2,S-3",
  arrayPosTexts("lineSku").join(",")
);
check(
  "positioned data: case-mismatched repeat alias resolves nothing",
  arrayPosTexts("lineMismatch").every((text) => !text.startsWith("S-")),
  arrayPosTexts("lineMismatch").join(",")
);
check(
  "positioned data: exact report and group totals resolve",
  arrayPosText("reportQty") === "12" && arrayPosTexts("groupQty").join(",") === "5,7",
  `${arrayPosText("reportQty")}|${arrayPosTexts("groupQty").join(",")}`
);
check(
  "positioned data: no value.missing for resolved array/group paths",
  !arrayPositionedDiagnostics.some(
    (diagnostic) =>
      diagnostic.code === "value.missing" && diagnostic.nodeId !== "lineMismatch"
  ),
  JSON.stringify(arrayPositionedDiagnostics)
);
arrayPosDoc.getElementById("array-pos-parse")?.remove();

// ── positioned renderer: containers close with their own tag (F5 §1c) ───────
// The old `<section>` open + `</div>` close nested a pageHeader section's
// following siblings (and later pages) inside the header — and misplaced
// them by the header offset. Sections render as divs, matching the runtime.
const positioned = {
  schemaVersion: "2",
  layout: "positioned",
  meta: { name: "positioned-nesting" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 }, grid: { columns: 12 } },
  dataSources: [],
  fields: [],
  totals: [],
  document: {
    id: "root",
    kind: "section",
    frame: { x: 0, y: 0, width: 170, height: 257 },
    children: [
      { id: "posHead", kind: "section", role: "pageHeader", frame: { x: 0, y: 0, width: 170, height: 12 }, children: [] },
      {
        id: "posBody",
        kind: "section",
        frame: { x: 20, y: 30, width: 120, height: 100 },
        children: [
          { id: "posNote", kind: "text", text: "Nested", frame: { x: 0, y: 0, width: 80, height: 6 } },
        ],
      },
    ],
  },
};
const positionedHtml = renderPositionedToHtml(positioned, { mode: "design" });
check(
  "positioned: sections render as divs (closable by the depth stream)",
  !/<section class="rs-abs/.test(positionedHtml) &&
    (positionedHtml.match(/<div class="rs-abs rs-section"/g) ?? []).length === 2
);
// WP26d: the child frame is relative to the parent content box, so the nested
// box carries its own offsets (0,0) — never the parent's page position.
check(
  "positioned: nested child boxes are parent-relative (0,0)",
  /data-rs-id="posNote"[^>]*style="left:0mm;top:0mm;width:80mm;height:6mm;"/.test(positionedHtml)
);
{
  // Parse the stream with a real DOM: the sibling section must land directly
  // inside its page, never nested in the header.
  const posDoc = win.document;
  posDoc.body.innerHTML = `<div id="pos-parse">${positionedHtml}</div>`;
  const posBodyEl = posDoc.querySelector('#pos-parse [data-rs-id="posBody"]');
  check(
    "positioned: a sibling after a header section is a direct child of its page",
    posBodyEl?.parentElement?.classList.contains("rs-page") === true
  );
  posDoc.getElementById("pos-parse")?.remove();
}

// The positioned layout uses the same escapeAttr for data-rs-* and style
// attributes; a quote-bearing id must round-trip, not create an attribute.
const quotedPositioned = JSON.parse(JSON.stringify(positioned));
quotedPositioned.document.children[1].children[0].id = evilId;
const quotedPositionedHtml = renderPositionedToHtml(quotedPositioned, { mode: "design" });
{
  const qDoc = win.document;
  qDoc.body.innerHTML = `<div id="q-pos">${quotedPositionedHtml}</div>`;
  const host = qDoc.getElementById("q-pos");
  const hit = [...host.querySelectorAll("[data-rs-id]")].some(
    (el) => el.getAttribute("data-rs-id") === evilId
  );
  check("positioned: quote-bearing ids round-trip as attribute values", hit);
  check(
    "positioned: quote-bearing ids create no injected attributes",
    !host.querySelector("[onmouseover], [data-evil]")
  );
  qDoc.getElementById("q-pos")?.remove();
}

// ── chunker assertions (both modes chunk into sheets) ───────────────────────
const doc = win.document;
doc.body.innerHTML = "<div id='target'></div><div id='source' hidden></div>";
const target = doc.getElementById("target");
const source = doc.getElementById("source");

async function chunk(htmlContent, css) {
  target.innerHTML = "";
  source.innerHTML = htmlContent;
  const previewer = new Previewer();
  await previewer.preview(source, [{ cssText: css }], target);
  return [...target.querySelectorAll(".pagedjs_page")];
}

const css = `${pageSetupCss(ir.pageSetup)}\n${BREAK_HINT_CSS}`;
const pages = await chunk(html, css);
check("chunker: design view yields sheets", pages.length >= 3, `${pages.length} sheets (2 mid-document forced breaks)`);
const designIds = pages.flatMap((p) => [...p.querySelectorAll("[data-rs-id]")].map((n) => n.getAttribute("data-rs-id")));
check("chunker: wrappers survive chunking", ["docTitle", "itemsBlock", "backCover", "closingNote"].every((id) => designIds.includes(id)));
const backPage = pages.findIndex((p) => p.querySelector(`[data-rs-id="backCover"]`));
const itemsPage = pages.findIndex((p) => p.querySelector(`[data-rs-id="itemsBlock"]`));
const titlePage = pages.findIndex((p) => p.querySelector(`[data-rs-id="docTitle"]`));
check("chunker: forced break orders sheets", titlePage === 0 && itemsPage === 1 && backPage === 2, `title p${titlePage + 1}, items p${itemsPage + 1}, back cover p${backPage + 1}`);

const dataPages = await chunk(dataHtml, css);
const dataIds = dataPages.flatMap((p) => [...p.querySelectorAll("[data-rs-id]")].map((n) => n.getAttribute("data-rs-id")));
check("chunker: data view chunks with evaluated rows", dataIds.filter((id) => id === "itemSku").length >= 2, `${dataIds.filter((id) => id === "itemSku").length} item rows chunked`);

// page tokens in margin boxes
check("page tokens: counter(page) emitted", css.includes("counter(page)"));

console.log(failed === 0 ? "\nD3 GATE (headless part) GREEN" : `\nD3 GATE: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);