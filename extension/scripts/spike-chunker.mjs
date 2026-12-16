// d1 spike (REWRITE-PLAN §8) — Paged.js chunker in Node.
//
// Validates the canvas-critical chunker properties headlessly (happy-dom):
//   (a) data-rs-id / data-rs-parent / data-rs-index wrappers survive chunking
//   (b) `break-before: page` yields multiple sheets, in the right order
//   (c) re-chunking 200 blocks stays under the 300 ms budget
//
// Gate (REWRITE-PLAN §8 d1): green → Paged.js path confirmed for d3.
// Fails → Plan B: own block-granularity chunker.
//
// Scope note: happy-dom has no layout engine (all rects are zero), so
// overflow-driven pagination cannot be exercised here — forced breaks, DOM
// cloning/attribute preservation and chunker throughput are genuine; overflow
// fidelity is re-validated in the real webview (d3 E2E gate).
import { Window } from "happy-dom";

const BLOCKS = 200;
const BREAK_AT = [50, 150]; // ids whose *next* block carries break-before: page
const RECHUNK_BUDGET_MS = 300;

// ---------------------------------------------------------------- DOM globals
const win = new Window({ url: "http://localhost/rpt-studio-spike/" });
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
// happy-dom does not implement offsetParent; Paged.js Layout uses it only for
// column-gap math, which is a no-op at zero rects.
Object.defineProperty(win.Element.prototype, "offsetParent", {
  get() { return this.parentElement; },
  configurable: true,
});

const { Previewer } = await import("pagedjs");

// ---------------------------------------------------------------- fixtures
function blockHtml(i) {
  const breakClass = BREAK_AT.includes(i - 1) ? " rs-break-page" : "";
  return `<section class="rs-block${breakClass}" data-rs-id="n${i}" data-rs-parent="root" data-rs-index="${i - 1}">` +
    `<p class="rs-text">Block n${i} — report body copy with a field placeholder {{ order.total }} to exercise inline content.</p>` +
    `</section>`;
}

const content = win.document.createElement("div");
content.id = "spike-content";
content.innerHTML = Array.from({ length: BLOCKS }, (_, i) => blockHtml(i + 1)).join("");

const css = `@page { size: A4; margin: 20mm 18mm; } .rs-break-page { break-before: page; }`;

// ---------------------------------------------------------------- run
const doc = win.document;
doc.body.innerHTML = "<div id='target'></div>";
const target = doc.getElementById("target");

const previewer = new Previewer();
const t0 = performance.now();
await previewer.preview(content, [{ cssText: css }], target);
const firstMs = performance.now() - t0;

// Re-chunk: the canvas re-runs chunking on every applied op. A fresh Previewer
// per pass mirrors production (webview preview already does this) — reusing a
// Previewer would double-subscribe polisher handlers and crash the chunker.
target.innerHTML = "";
const previewer2 = new Previewer();
const t1 = performance.now();
await previewer2.preview(content, [{ cssText: css }], target);
const rechunkMs = performance.now() - t1;

// ---------------------------------------------------------------- assertions
let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} — ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const pages = [...target.querySelectorAll(".pagedjs_page")];
const pageOfId = new Map();
for (const [pi, page] of pages.entries()) {
  for (const el of page.querySelectorAll("[data-rs-id]")) {
    const id = el.getAttribute("data-rs-id");
    if (!pageOfId.has(id)) pageOfId.set(id, pi); // first occurrence wins
  }
}

// (a) every block id survived chunking, with parent + index intact
let attrsOk = true;
for (let i = 1; i <= BLOCKS; i++) {
  const el = target.querySelector(`[data-rs-id="n${i}"]`);
  if (!el ||
      el.getAttribute("data-rs-parent") !== "root" ||
      el.getAttribute("data-rs-index") !== String(i - 1)) {
    attrsOk = false;
    break;
  }
}
check(`(a) all ${BLOCKS} ids survive chunking with parent/index attributes`, attrsOk && pageOfId.size === BLOCKS,
  `distinct ids found: ${pageOfId.size}/${BLOCKS}`);

// (b) forced breaks produce ordered sheets: n50 < n51 and n150 < n151, 3 pages total
const ordered = BREAK_AT.every((n) => pageOfId.get(`n${n}`) < pageOfId.get(`n${n + 1}`));
check("(b) break-before: page yields ordered sheets", ordered && pages.length === BREAK_AT.length + 1,
  `sheets: ${pages.length}, forced breaks: ${BREAK_AT.length}`);

// (c) re-chunk budget
check(`(c) re-chunk of ${BLOCKS} blocks < ${RECHUNK_BUDGET_MS} ms`, rechunkMs < RECHUNK_BUDGET_MS,
  `re-chunk ${rechunkMs.toFixed(0)} ms, first pass ${firstMs.toFixed(0)} ms`);

console.log(failed === 0 ? "\nSPIKE GREEN → Paged.js path confirmed" : `\nSPIKE FAILED → Plan B (own block-granularity chunker)`);
process.exit(failed === 0 ? 0 : 1);