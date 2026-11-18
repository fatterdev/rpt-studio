// Headless E2E harness (d3 gate, automated): runs the REAL canvas app bundle
// (webview/src/designer/canvas.tsx) in happy-dom against the REAL host op layer
// (src/canvasOps.ts), wired through the same postMessage protocol the webview
// uses. Covers: open → sheets, click-select, Props edit → re-chunk, Toolbox
// insert, keyboard move/duplicate/delete, Ctrl+S save, Ctrl+Z undo, data view.
//
// What it cannot cover: real Chromium layout metrics (no layout engine in
// happy-dom) — sheet geometry is re-validated by the spike + manual pass.
import { Window } from "happy-dom";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";
import esbuild from "esbuild";
import { createRequire } from "node:module";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const repoRoot = path.resolve(extRoot, "..");
const require = createRequire(import.meta.url);
const runtimeWasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));

// ── DOM globals ──────────────────────────────────────────────────────────────
const win = new Window({ url: "http://localhost/rpt-studio-e2e/" });
for (const k of [
  "window", "document", "Node", "NodeFilter", "HTMLElement", "Element", "Text",
  "Range", "Event", "CustomEvent", "MouseEvent", "KeyboardEvent", "MessageEvent",
  "MutationObserver", "DOMParser", "XMLSerializer", "CSSStyleSheet",
  "ResizeObserver", "DocumentFragment", "DocumentType", "Comment",
  "HTMLTemplateElement", "Attr", "NamedNodeMap", "MessageChannel",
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
win.document.body.innerHTML = '<div id="root"></div>';

// ── bundle the real host op layer (before the canvas mounts) ─────────────────
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-e2e-"));
const opsOut = path.join(tmp, "canvasOps.js");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "canvasOps.ts")],
  bundle: true,
  format: "cjs",
  outfile: opsOut,
  logLevel: "silent",
});
const opsLoaded = await import(url.pathToFileURL(opsOut).href);
const ops = opsLoaded.default ?? opsLoaded;
const irOut = path.join(tmp, "ir.js");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "ir.ts")],
  bundle: true,
  format: "cjs",
  outfile: irOut,
  logLevel: "silent",
});
const irLoaded = await import(url.pathToFileURL(irOut).href);
void irLoaded;

const sampleIr = JSON.parse(
  runtimeWasm.migrate_report(
    fs.readFileSync(path.join(repoRoot, "samples", "blank", "report.rpts"), "utf8")
  )
).ir;

// ── canvas → host bus (the webview's acquireVsCodeApi) ──────────────────────
const canvasToHost = [];
let hostHandler = () => {};
globalThis.acquireVsCodeApi = () => ({
  postMessage: (message) => {
    canvasToHost.push(message);
    hostHandler(message);
  },
});

// ── host simulator (mirrors DesignerPanel's §6 routing with the real ops) ───
const host = {
  ir: sampleIr,
  history: new ops.History(),
  selectionId: null,
  savePath: path.join(tmp, "report.rpts"),
  outbox: [],
  post(message) {
    this.outbox.push(message);
    // host → canvas delivery, same channel the panel uses
    win.dispatchEvent(new MessageEvent("message", { data: message }));
  },
  selectionInfo(id) {
    if (!id) return { id: null };
    return { id, values: ops.nodePropsFromIr(this.ir, id) };
  },
  applyAndSync(op) {
    const resolved =
      op.op === "insert" && op.parentId === null && op.index === null
        ? { ...op, ...ops.resolveTarget(this.ir, this.selectionId) }
        : op;
    const result = ops.applyOp(this.ir, resolved);
    if (!result.ok) {
      throw new Error(`op failed: ${result.reason}`);
    }
    this.ir = result.ir;
    this.history.push(this.ir);
    this.post({ type: "ir", ir: this.ir });
    if (result.createdId && (op.op === "insert" || op.op === "duplicate")) {
      this.selectionId = result.createdId;
      this.post({ type: "selectBlock", id: result.createdId });
    }
    return result;
  },
  handle(message) {
    switch (message.type) {
      case "ready":
        this.post({ type: "load", ir: this.ir, mode: "design", sample: undefined });
        break;
      case "selectionChanged":
        this.selectionId = message.id ?? null;
        break;
      case "edit":
        this.applyAndSync(message.op);
        break;
      case "save":
        // Mirror the host: the canonical v2 writer (not a raw stringify).
        fs.writeFileSync(this.savePath, runtimeWasm.write_report(JSON.stringify(this.ir)));
        break;
      case "history": {
        const next = message.dir === "redo" ? this.history.redo() : this.history.undo();
        if (next) {
          this.ir = next;
          this.post({ type: "ir", ir: this.ir });
        }
        break;
      }
      case "command":
        break;
    }
  },
};

hostHandler = (message) => host.handle(message);

// ── mount the real canvas app (platform browser, same as webview/build.mjs) ──
const canvasOut = path.join(tmp, "canvas-bundle.js");
await esbuild.build({
  entryPoints: [path.join(extRoot, "webview", "src", "designer", "canvas.tsx")],
  bundle: true,
  format: "cjs",
  jsx: "automatic",
  platform: "browser",
  target: ["es2022"],
  outfile: canvasOut,
  logLevel: "silent",
  // The expression engine's wasm is an asset (the harness never evaluates
  // expressions: no wasmUri is posted, the evaluator stays unset).
  loader: { ".wasm": "file" },
  assetNames: "runtime-wasm",
  plugins: [(await import(url.pathToFileURL(path.join(extRoot, "webview", "patchPagedjs.mjs")).href)).pagedjsGuardPatches],
});
await import(url.pathToFileURL(canvasOut).href);

// ── assertion helpers ────────────────────────────────────────────────────────
let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} — ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function waitFor(fn, what, timeoutMs = 8000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const v = fn();
      if (v) return v;
    } catch {
      /* retry */
    }
    await sleep(25);
  }
  throw new Error(`timeout waiting for ${what}`);
}

const doc = win.document;
const pages = () => [...doc.querySelectorAll(".pagedjs_page")];
const chunkedText = () => pages().map((p) => p.textContent).join("\n");
const chunkedIds = () => pages().flatMap((p) => [...p.querySelectorAll("[data-rs-id]")].map((n) => n.getAttribute("data-rs-id")));
const lastCanvasMessage = (type) => [...canvasToHost].reverse().find((m) => m.type === type);

function key(keyName, options = {}) {
  win.dispatchEvent(new win.KeyboardEvent("keydown", { key: keyName, bubbles: true, cancelable: true, ...options }));
}

// ── T1: open → sheets ────────────────────────────────────────────────────────
await waitFor(() => pages().length > 0, "first chunk");
check("open: page sheets render", pages().length >= 1, `${pages().length} sheet(s)`);
check("open: blocks chunked with wrappers", chunkedIds().includes("docTitle") && chunkedIds().includes("itemsBlock"));
check("open: design placeholders visible", chunkedText().includes("{{ customer.name }}"));

// ── T2: click select ────────────────────────────────────────────────────────
const titleEl = doc.querySelector('[data-rs-id="docTitle"]');
titleEl.dispatchEvent(new win.MouseEvent("click", { bubbles: true }));
await waitFor(() => lastCanvasMessage("selectionChanged")?.id === "docTitle", "selection echo");
check("click: selection announced to host", true);
check("click: selection painted on instances", doc.querySelectorAll('[data-rs-id="docTitle"].rs-selected').length >= 1);

// host derives props for the Props panel (values from IR)
const propsForTitle = host.selectionInfo("docTitle");
check("props: values from IR", propsForTitle.values?.text === "Invoice");

// ── T3: Props edit → re-chunk shows it ──────────────────────────────────────
host.applyAndSync({ op: "setProps", id: "docTitle", values: { text: "Invoice 2026" } });
await waitFor(
  () => chunkedText().includes("Invoice 2026") && doc.querySelector('.rs-sheets [data-rs-id="docTitle"]')?.classList.contains("rs-selected") === true,
  "re-chunk with new text + repaint"
);
check("edit: Props text reaches the sheet", true);
{
  const el = doc.querySelector('.rs-sheets [data-rs-id="docTitle"]');
  check(
    "edit: selection survives re-chunk",
    el?.classList.contains("rs-selected") === true,
    `el=${!!el} class=${el?.className ?? "—"} selectedId=${host.selectionId}`
  );
}

// ── T4: Toolbox insert (selection = leaf → sibling right after) ─────────────
host.applyAndSync({ op: "insert", block: "Text", parentId: null, index: null });
const newId = host.selectionId;
check("insert: host allocated n1", newId === "n1", newId);
await waitFor(() => chunkedIds().includes("n1"), "inserted block chunked");
check("insert: new block on the sheet", true);
check("insert: landed as sibling after selection", host.ir.document.children.findIndex((n) => n.id === "n1") === 1);
await waitFor(() => lastCanvasMessage("selectionChanged")?.id === "n1", "auto-selection echo");
check("insert: auto-selected for Props", true);

// ── T5: Ctrl+S save ─────────────────────────────────────────────────────────
key("s", { ctrlKey: true });
await waitFor(() => fs.existsSync(host.savePath), "saved file");
const saved = JSON.parse(fs.readFileSync(host.savePath, "utf8"));
check("save: Ctrl+S persisted the working IR", saved.document.children.some((n) => n.id === "n1"));
check("save: canonical schemaVersion 2", saved.schemaVersion === "2" && saved.layout === "flow" && Array.isArray(saved.dataSources));

// ── T6: Ctrl+Z undo / redo ──────────────────────────────────────────────────
key("z", { ctrlKey: true });
await waitFor(() => !chunkedIds().includes("n1"), "undo re-chunk");
check("undo: Ctrl+Z removed the insert from the sheet", true);
key("z", { ctrlKey: true, shiftKey: true });
await waitFor(() => chunkedIds().includes("n1"), "redo re-chunk");
check("redo: Ctrl+Shift+Z restored it", true);

// ── T7: keyboard move (Alt+ArrowDown on docTitle) ───────────────────────────
doc.querySelector('[data-rs-id="docTitle"]')?.dispatchEvent(new win.MouseEvent("click", { bubbles: true }));
await waitFor(() => lastCanvasMessage("selectionChanged")?.id === "docTitle", "reselect docTitle");
const orderBefore = host.ir.document.children.map((n) => n.id).join(",");
key("ArrowDown", { altKey: true });
await waitFor(() => host.ir.document.children.map((n) => n.id).join(",") !== orderBefore, "move applied");
check("move: Alt+↓ reordered the flow", host.ir.document.children[1].id === "docTitle", host.ir.document.children.map((n) => n.id).join(","));
await waitFor(() => chunkedIds().indexOf("docTitle") > chunkedIds().indexOf("n1"), "re-chunk after move");
check("move: sheet order follows the IR", true);

// ── T8: duplicate (Ctrl+D) ──────────────────────────────────────────────────
key("d", { ctrlKey: true });
await waitFor(() => chunkedIds().includes("n2"), "duplicate chunked");
check("duplicate: Ctrl+D cloned the selected block", true);

// ── T9: delete (Delete key) ─────────────────────────────────────────────────
key("Delete");
await waitFor(() => !chunkedIds().includes("n2"), "delete re-chunk");
check("delete: removed from the sheet", true);

// ── T10: data view ───────────────────────────────────────────────────────────
host.post({
  type: "mode",
  mode: "data",
  sample: { customer: { name: "Acme S.p.A.", country: "IT" }, items: [{ sku: "SKU-1", qty: 3 }] },
});
await waitFor(() => chunkedText().includes("Acme S.p.A."), "data view chunk");
check("data view: bindings evaluated on the sheet", true);
check("data view: repeat iterated", chunkedText().includes("SKU-1"));

// ── T11: forced break via styleHints → extra sheet ──────────────────────────
host.applyAndSync({ op: "setProps", id: "itemsBlock", values: { breakBefore: "page" } });
await waitFor(() => pages().length >= 2, "break re-chunk");
check("break: breakBefore: page adds a sheet", pages().length >= 2, `${pages().length} sheets`);

// ── T12: Esc deselect ────────────────────────────────────────────────────────
key("Escape");
await waitFor(() => lastCanvasMessage("selectionChanged")?.id === null, "deselect echo");
check("esc: deselect announced", true);

console.log(failed === 0 ? "\nE2E HARNESS GREEN" : `\nE2E HARNESS: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);