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
check("design: repeat tag speaks", /repeat items as item/.test(html));
check("wrappers carry data-rs-id/kind/parent/index", /data-rs-id="docTitle"/.test(html) && /data-rs-kind="text"/.test(html) && /data-rs-parent="root"/.test(html) && /data-rs-index="1"/.test(html));
check("break hints become classes", /class="[^"]*rs-section[^"]*rs-break-before-page/.test(html));

const dataHtml = renderIrToHtml(ir, { mode: "data", sample });
check("data: bindings evaluated", dataHtml.includes("Acme S.p.A.") && dataHtml.includes("SKU-2"));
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

// The positioned layout uses the same escapeHtml for data-rs-* and style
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