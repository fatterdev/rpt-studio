// Props panel smoke test (D017 / WP27b + WP30): mounts the REAL webview bundle
// in happy-dom with the VS Code message shim and checks the IA sections, the
// help tooltips, the unit-aware number fields, the path autocomplete datalists,
// the applyProps round-trip and the same-selection refresh (which must not reset
// the user's in-progress edits).
import { Window } from "happy-dom";
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");

const win = new Window({ url: "http://localhost/rpt-studio-props/" });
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
win.document.body.innerHTML = '<div id="root"></div>';

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const sent = [];
win.acquireVsCodeApi = () => ({ postMessage: (message) => sent.push(message) });
globalThis.acquireVsCodeApi = win.acquireVsCodeApi;

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-props-panel-"));
const bundle = path.join(tmp, "props.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "webview", "src", "props", "main.tsx")],
  bundle: true,
  format: "cjs",
  jsx: "automatic",
  platform: "browser",
  target: ["es2022"],
  outfile: bundle,
  logLevel: "silent",
});
await import(url.pathToFileURL(bundle).href);

const tick = () => new Promise((resolve) => setTimeout(resolve, 50));
const select = (data) => win.dispatchEvent(new win.MessageEvent("message", { data }));

// The panel labels every row; labels are the stable handle in the DOM (the
// inputs carry no name attribute of their own).
const propInput = (label) => {
  const row = [...win.document.querySelectorAll(".rs-props-field")].find(
    (el) => el.querySelector(".rs-props-label")?.textContent?.startsWith(label)
  );
  return row?.querySelector("input, select") ?? null;
};
const propRow = (label) =>
  [...win.document.querySelectorAll(".rs-props-field")].find(
    (el) => el.querySelector(".rs-props-label")?.textContent?.startsWith(label)
  );
const datalistOptions = (input) => {
  const id = input?.getAttribute("list");
  if (!id) return null;
  const list = win.document.getElementById(id);
  if (!list) return null;
  return [...list.querySelectorAll("option")].map((o) => o.getAttribute("value"));
};
// Type into a controlled React input: go through the native setter so React's
// value tracker sees a change, then dispatch the input event it listens for.
const typeInto = (input, value) => {
  const desc = Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype, "value");
  desc.set.call(input, value);
  input.dispatchEvent(new win.Event("input", { bubbles: true }));
};

const fieldSelection = (fieldPaths, editorUnit = "mm") => ({
  type: "selection",
  locale: "en",
  id: "customerName",
  componentType: "Field",
  fields: {
    label: { type: "text", label: "Name in outline", section: "content", help: "Shown in the outline." },
    fieldPath: { type: "text", label: "Data field", section: "data", help: "Path of the value." },
    notes: { type: "text", label: "Notes", section: "advanced", help: "Never prints." },
  },
  values: { fieldPath: "customer.name", label: "", notes: "" },
  fieldPaths,
  collectionPaths: [],
  focusFirst: false,
  editorUnit,
});

await tick();
check("panel posts ready", sent.some((m) => m.type === "ready"));
check("empty state before a selection", !!win.document.querySelector(".rs-props-empty"));

select(fieldSelection(["customer.name", "customer.country"]));
await tick();

const fieldPath = propInput("Data field");
check("fieldPath input renders", !!fieldPath);
check("fieldPath input has a list attribute", !!fieldPath?.getAttribute("list"));
check(
  "fieldPath datalist carries the fieldPaths",
  JSON.stringify(datalistOptions(fieldPath)) === JSON.stringify(["customer.name", "customer.country"])
);

// ── WP30: sections in the fixed IA order ────────────────────────────────────
const sectionTitles = [...win.document.querySelectorAll(".rs-props-section-title")].map(
  (el) => el.textContent
);
check(
  "sections render Content → Data → Advanced (empty ones omitted)",
  JSON.stringify(sectionTitles) === JSON.stringify(["Content", "Data", "Advanced"]),
  JSON.stringify(sectionTitles)
);
check("the block name leads the Content section", !!propInput("Name in outline"));
check("help tooltips are present", !!propRow("Data field")?.querySelector(".rs-props-help")?.getAttribute("title"));

typeInto(fieldPath, "customer.country");
await tick();
const applied = sent.filter((m) => m.type === "applyProps");
check(
  "typing posts applyProps for the field",
  applied.length === 1 &&
    applied[0].id === "customerName" &&
    applied[0].props?.fieldPath === "customer.country"
);

// Same selection id again: suggestions are document-wide and must refresh, but
// the user's typed value (customer.country) must survive the message's value.
select(fieldSelection(["customer.name", "customer.city", "customer.zip"]));
await tick();

const refreshed = propInput("Data field");
check("same-id refresh keeps the typed value", refreshed?.value === "customer.country");
check(
  "same-id refresh updates the datalist options",
  JSON.stringify(datalistOptions(refreshed)) ===
    JSON.stringify(["customer.name", "customer.city", "customer.zip"])
);
check(
  "same-id refresh does not post props",
  sent.filter((m) => m.type === "applyProps").length === 1
);

// ── WP30: unit-aware number fields ──────────────────────────────────────────
const unitSelection = (editorUnit) => ({
  type: "selection",
  locale: "en",
  id: "posBlock",
  componentType: "Text",
  fields: {
    text: { type: "text", label: "Text", section: "content", help: "The printed text." },
    "frame.x": {
      type: "number",
      label: "Left",
      section: "advanced",
      layout: "positioned",
      step: 0.5,
      unit: "mm",
      help: "Distance from the left edge of the containing area.",
    },
  },
  values: { text: "Hi", "frame.x": 25.4 },
  fieldPaths: [],
  collectionPaths: [],
  focusFirst: false,
  editorUnit,
});
select(unitSelection("cm"));
await tick();
const left = propInput("Left");
check("25.4 mm renders as 2.54 cm", left?.value === "2.54", left?.value);
check("the unit suffix follows the editor unit", propRow("Left")?.querySelector(".rs-props-unit")?.textContent === "cm");
check("the step converts with the value", left?.getAttribute("step") === "0.05", left?.getAttribute("step"));
typeInto(left, "3");
await tick();
const framePost = sent.filter((m) => m.type === "applyProps").at(-1);
check("3 cm posts 30 mm to the host", framePost?.props?.["frame.x"] === 30, JSON.stringify(framePost?.props));

// A settings change re-pushes the same selection with a new unit; the typed
// value survives and is re-displayed in the new unit.
select(unitSelection("in"));
await tick();
const inches = propInput("Left");
check(
  "same block re-renders 30 mm as 1.181 in",
  inches?.value === "1.181",
  inches?.value
);
check("the suffix follows the new unit", propRow("Left")?.querySelector(".rs-props-unit")?.textContent === "in");

// ── WP27b: collection autocomplete stays intact ─────────────────────────────
select({
  type: "selection",
  locale: "en",
  id: "itemsRepeat",
  componentType: "Repeat",
  fields: {
    collectionPath: { type: "text", label: "Repeating data", section: "data", help: "The list to repeat." },
    alias: { type: "text", label: "Item name", section: "data", help: "One row's name." },
    label: { type: "text", label: "Name in outline", section: "content", help: "Shown in the outline." },
  },
  values: { collectionPath: "items", alias: "item" },
  fieldPaths: [],
  collectionPaths: ["items", "orders"],
  focusFirst: false,
  editorUnit: "mm",
});
await tick();

const collectionPath = propInput("Repeating data");
check(
  "collectionPath datalist carries the collectionPaths",
  JSON.stringify(datalistOptions(collectionPath)) === JSON.stringify(["items", "orders"])
);
const emptyFieldPath = propInput("Data field");
check("the Repeat has no fieldPath row", emptyFieldPath === null);
check(
  "no fieldPath datalist element when the block has no field path",
  win.document.getElementById("rs-props-datalist-fieldPath") === null
);

// ── DM3: rich model picker ──────────────────────────────────────────────────
const modelFieldSelection = {
  type: "selection",
  locale: "en",
  id: "modelField",
  componentType: "Field",
  fields: {
    fieldPath: { type: "text", label: "Data field", section: "data", help: "Path of the value." },
  },
  values: { fieldPath: "" },
  fieldPaths: ["data.customer.name"],
  collectionPaths: [],
  modelFields: [
    {
      path: "data.customer.name",
      modelPath: "data.customer.name",
      sourceId: "orders",
      type: "string",
      label: "Customer name",
    },
    {
      path: "data.id",
      modelPath: "data.id",
      sourceId: "orders",
      type: "number",
    },
  ],
  modelCollections: [],
  focusFirst: false,
  editorUnit: "mm",
};
select(modelFieldSelection);
await tick();
const combo = win.document.querySelector('[role="combobox"]');
check("rich picker renders a combobox", !!combo);
check("the combobox replaces the datalist fallback", combo?.getAttribute("list") === null);
combo?.focus();
await tick();
const listbox = win.document.querySelector('[role="listbox"]');
check("focus opens the model listbox", !!listbox);
check(
  "options carry the path and the type/label",
  (listbox?.textContent ?? "").includes("data.customer.name") &&
    (listbox?.textContent ?? "").includes("string")
);
combo?.dispatchEvent(new win.KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
await tick();
combo?.dispatchEvent(new win.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
await tick();
const picked = sent.filter((m) => m.type === "applyProps").at(-1);
check(
  "Enter selects the active option and posts it",
  picked?.props?.fieldPath === "data.id",
  JSON.stringify(picked?.props)
);
check("selecting closes the listbox", win.document.querySelector('[role="listbox"]') === null);

typeInto(win.document.querySelector('[role="combobox"]'), "customer");
await tick();
const filteredOptions = [...win.document.querySelectorAll('[role="option"]')].map(
  (option) => option.textContent ?? ""
);
check(
  "typing filters the model options",
  filteredOptions.length === 1 && filteredOptions[0].includes("data.customer.name"),
  JSON.stringify(filteredOptions)
);

select({
  type: "selection",
  locale: "en",
  id: "modelRepeat",
  componentType: "Repeat",
  fields: {
    collectionPath: { type: "text", label: "Repeating data", section: "data", help: "The list." },
    alias: { type: "text", label: "Item name", section: "data", help: "One row." },
  },
  values: { collectionPath: "", alias: "" },
  fieldPaths: [],
  collectionPaths: [],
  modelFields: [],
  modelCollections: [
    {
      path: "data.lines",
      modelPath: "data.lines",
      sourceId: "orders",
      type: "array",
      alias: "line",
    },
  ],
  focusFirst: false,
  editorUnit: "mm",
});
await tick();
const collectionCombo = propInput("Repeating data");
check("the collection row uses the rich picker", collectionCombo?.getAttribute("role") === "combobox");
collectionCombo?.focus();
await tick();
collectionCombo?.dispatchEvent(
  new win.KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true })
);
await tick();
collectionCombo?.dispatchEvent(new win.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
await tick();
const collectionPost = sent.filter((m) => m.type === "applyProps").at(-1);
check(
  "picking a collection posts the deterministic default alias too",
  collectionPost?.props?.collectionPath === "data.lines" &&
    collectionPost?.props?.alias === "line",
  JSON.stringify(collectionPost?.props)
);

// ── Italian section chrome (WP31 content pass) ──────────────────────────────
select({
  type: "selection",
  locale: "it",
  id: "itBlock",
  componentType: "Campo",
  fields: {
    text: { type: "text", label: "Testo", section: "content", help: "Il testo stampato." },
    "frame.x": { type: "number", label: "Sinistra", section: "advanced", help: "Distanza dal bordo." },
  },
  values: { text: "Ciao", "frame.x": 10 },
  fieldPaths: [],
  collectionPaths: [],
  focusFirst: false,
  editorUnit: "mm",
});
await tick();
const itSections = [...win.document.querySelectorAll(".rs-props-section-title")].map(
  (el) => el.textContent
);
check("Italian section titles", itSections.includes("Contenuto") && itSections.includes("Avanzate"), itSections.join(","));

select({ type: "selection", id: null, locale: "it" });
await tick();
check(
  "Italian empty state",
  win.document.querySelector(".rs-props-empty")?.textContent?.startsWith("Seleziona un blocco") === true
);

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nprops panel checks passed");
