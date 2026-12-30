// Losses panel smoke test (D014 / WP12 + D017 / WP30): mounts the REAL webview
// bundle in happy-dom with the VS Code message shim and checks the plain-language
// provenance, the guided fix forms (binding, visibility, format, group key,
// chart), the raw JSON fallback, the filters and the messages the panel posts.
import { Window } from "happy-dom";
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");

const win = new Window({ url: "http://localhost/rpt-studio-losses/" });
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

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-losses-panel-"));
const bundle = path.join(tmp, "losses.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "webview", "src", "losses", "main.tsx")],
  bundle: true,
  format: "cjs",
  jsx: "automatic",
  platform: "browser",
  target: ["es2022"],
  outfile: bundle,
  logLevel: "silent",
});
await import(url.pathToFileURL(bundle).href);

const frame = (x, y, width, height) => ({ x, y, width, height });
const ir = {
  schemaVersion: "2",
  layout: "positioned",
  meta: { name: "order-summary.rdl", importer: "rdl" },
  pageSetup: { size: "A4", margins: { top: 0, right: 0, bottom: 0, left: 0 }, grid: { columns: 12 } },
  dataSources: [],
  fields: [{ path: "Rows.Amount", type: "number", label: "Amount" }],
  document: {
    id: "root",
    kind: "section",
    frame: frame(0, 0, 210, 297),
    children: [
      {
        id: "chart1",
        kind: "chart",
        frame: frame(0, 0, 80, 40),
        chart: { kind: "bar", categoryPath: "", series: [{ path: "", agg: "sum" }] },
      },
      {
        id: "repeat1",
        kind: "repeat",
        frame: frame(0, 50, 210, 10),
        repeat: { collectionPath: "Rows", alias: "rows" },
        children: [
          {
            id: "amountField",
            kind: "field",
            frame: frame(0, 0, 40, 6),
            data: { fieldPath: "Rows.Amount" },
          },
        ],
      },
    ],
  },
  losses: [
    {
      catalogId: "loss.kind.chart",
      status: "open",
      sourceRef: "Chart1",
      occurrenceId: "0000000000000001",
      message: "empty chart shell",
      nodeIds: ["chart1"],
    },
    {
      catalogId: "loss.data.connections",
      status: "outOfScope",
      sourceRef: "connection",
      occurrenceId: "0000000000000002",
      // Importers carry the closed OutOfScope reason in `message`, with a
      // blank/absent `payload`: the panel must fall back to the message.
      message: "hostData: connection",
      payload: "",
      nodeIds: ["missing"],
    },
    {
      catalogId: "loss.format.patterns",
      status: "open",
      sourceRef: "Rows.Amount",
      occurrenceId: "0000000000000003",
      message: "unsupported pattern",
      nodeIds: ["amountField"],
    },
    {
      catalogId: "loss.group.key",
      status: "open",
      sourceRef: "group",
      occurrenceId: "0000000000000004",
      message: "expression key",
      nodeIds: ["repeat1"],
    },
    {
      catalogId: "loss.formula.compound",
      status: "open",
      sourceRef: "Amount",
      occurrenceId: "0000000000000005",
      message: "compound formula",
      nodeIds: ["amountField"],
    },
  ],
  decisions: [
    {
      occurrenceId: "0000000000000006",
      catalogId: "loss.kind.chart",
      sourceRef: "OldChart",
      patch: { kind: "chart", nodeId: "chart1", chart: { kind: "line", categoryPath: "Rows.Amount", series: [{ path: "Rows.Amount", agg: "sum" }] } },
    },
    {
      occurrenceId: "0000000000000007",
      catalogId: "loss.kind.chart",
      sourceRef: "AppliedChart",
      patch: { kind: "chart", nodeId: "chart1", chart: { kind: "bar", categoryPath: "", series: [{ path: "", agg: "sum" }] } },
    },
  ],
};

const tick = () => new Promise((resolve) => setTimeout(resolve, 50));
const cardByTitle = (title) =>
  [...win.document.querySelectorAll(".rs-loss")].find(
    (card) => card.querySelector(".rs-loss-catalog")?.textContent === title
  );
const button = (root, text) =>
  [...root.querySelectorAll("button")].find((b) => b.textContent.includes(text));
const formField = (label) => {
  const row = [...win.document.querySelectorAll(".rs-loss-form-field")].find(
    (el) => el.querySelector(".rs-loss-form-label")?.textContent?.startsWith(label)
  );
  return row?.querySelector("input, select") ?? null;
};
const typeInto = (input, value) => {
  const desc = Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype, "value");
  desc.set.call(input, value);
  input.dispatchEvent(new win.Event("input", { bubbles: true }));
};
const choose = (select, value) => {
  const desc = Object.getOwnPropertyDescriptor(win.HTMLSelectElement.prototype, "value");
  desc.set.call(select, value);
  select.dispatchEvent(new win.Event("change", { bubbles: true }));
};
const applyButton = () =>
  [...win.document.querySelectorAll(".rs-loss-editor button")].find(
    (b) => b.textContent === "Apply fix" || b.textContent === "Apply JSON"
  );
const resolveMessages = () => sent.filter((m) => m.type === "resolve");

await tick();
check("panel posts ready", sent.some((m) => m.type === "ready"));
check("empty state before the IR", !!win.document.querySelector(".rs-losses-empty"));

win.dispatchEvent(
  new win.MessageEvent("message", { data: { type: "losses", ir, locale: "en" } })
);
await tick();

// ── plain-language ledger ───────────────────────────────────────────────────
check("header shows the report", win.document.body.textContent.includes("order-summary.rdl"));
check("five loss cards render", win.document.querySelectorAll(".rs-loss").length === 5);
check("status filter present", win.document.querySelectorAll(".rs-losses-filters select").length === 3);
check("open reads as needs attention", win.document.body.textContent.includes("4 need attention"));
check("out of scope reads as not portable", win.document.body.textContent.includes("1 not portable"));
check("status filter uses plain labels", win.document.body.textContent.includes("Needs attention") && win.document.body.textContent.includes("Not portable"));

const chartCard = cardByTitle("Chart");
check("catalog id is shown as a human title", !!chartCard);
check("provenance names the source and importer", chartCard?.textContent.includes('From "Chart1" in the rdl report'));
check("the explanation is plain", chartCard?.textContent.includes("chart whose shape"));
check("technical details keep the catalog id", chartCard?.querySelector(".rs-loss-payload")?.textContent.includes("loss.kind.chart"));

const connectionCard = cardByTitle("Database connection");
check("out-of-scope reason is plain", connectionCard?.textContent.includes("host application"));
check(
  "out-of-scope reason comes from the message when payload is absent",
  connectionCard?.textContent.includes("neutral data model") &&
    connectionCard?.textContent.includes("never connects to a database") &&
    !connectionCard?.textContent.includes("cannot be represented")
);
check("out-of-scope card carries the not-portable status", connectionCard?.querySelector(".rs-loss-status")?.textContent === "Not portable");

const jump = (card) => button(card, "Go to block");
const fix = (card) => button(card, "Fix");
check("existing hint enables jump", !jump(chartCard).disabled);
check("dangling hint disables jump", jump(connectionCard).disabled);
check("capability row offers a fix", !fix(chartCard).disabled);
check("out-of-scope row has no fix", fix(connectionCard).disabled);

// ── guided chart fix ────────────────────────────────────────────────────────
fix(chartCard).click();
await tick();
check("the guided form opens", !!win.document.querySelector(".rs-loss-form"));
check(
  "chart form fields are human",
  ["Chart type", "Categories", "Values", "Summarize by"].every((label) => !!formField(label))
);
applyButton().click();
await tick();
check("an empty category is rejected before the host", win.document.querySelector(".rs-loss-error")?.textContent.includes("label the points"));
typeInto(formField("Categories"), "Rows.Category");
typeInto(formField("Values"), "Rows.Amount");
await tick();
applyButton().click();
await tick();
const chartResolve = resolveMessages()[0];
check(
  "the chart fix posts one capability patch",
  chartResolve?.occurrenceId === "0000000000000001" &&
    chartResolve?.patch?.kind === "chart" &&
    chartResolve?.patch?.chart?.categoryPath === "Rows.Category" &&
    chartResolve?.patch?.chart?.series?.[0]?.path === "Rows.Amount" &&
    chartResolve?.patch?.chart?.series?.[0]?.agg === "sum"
);

// ── raw JSON fallback ───────────────────────────────────────────────────────
button(win.document.querySelector(".rs-loss-editor"), "Edit as JSON").click();
await tick();
const textarea = win.document.querySelector(".rs-loss-editor textarea");
check("the JSON fallback shows the current patch", !!textarea && textarea.value.includes('"kind": "chart"'));
const textareaDesc = Object.getOwnPropertyDescriptor(win.HTMLTextAreaElement.prototype, "value");
textareaDesc.set.call(
  textarea,
  JSON.stringify({ kind: "chart", nodeId: "chart1", chart: { kind: "line", categoryPath: "Rows.Category", series: [{ path: "Rows.Amount", agg: "sum" }] } })
);
textarea.dispatchEvent(new win.Event("input", { bubbles: true }));
await tick();
applyButton().click();
await tick();
check("the JSON fallback posts a patch", resolveMessages().length === 2 && resolveMessages()[1].patch?.chart?.kind === "line");

// ── guided format fix ───────────────────────────────────────────────────────
fix(cardByTitle("Number or date format")).click();
await tick();
check("format form fields are human", !!formField("Value type") && !!formField("Pattern"));
typeInto(formField("Pattern"), "bad");
applyButton().click();
await tick();
check("an invalid pattern is rejected", win.document.querySelector(".rs-loss-error")?.textContent.includes("outside the supported"));
typeInto(formField("Pattern"), "#,##0.00");
await tick();
applyButton().click();
await tick();
const formatResolve = resolveMessages().at(-1);
check(
  "the format fix posts the field + pattern",
  formatResolve?.patch?.kind === "format" &&
    formatResolve?.patch?.fieldPath === "Rows.Amount" &&
    formatResolve?.patch?.format?.pattern === "#,##0.00"
);

// ── guided group-key fix ────────────────────────────────────────────────────
fix(cardByTitle("Grouping key")).click();
await tick();
check("group form fields are human", !!formField("Group id") && !!formField("Group by") && !!formField("Row order"));
applyButton().click();
await tick();
check("an empty group key is rejected", win.document.querySelector(".rs-loss-error")?.textContent.includes("starts a new group"));
typeInto(formField("Group by"), "Rows.Category");
await tick();
applyButton().click();
await tick();
const groupResolve = resolveMessages().at(-1);
check(
  "the group fix posts the key and direction",
  groupResolve?.patch?.kind === "groupKey" &&
    groupResolve?.patch?.nodeId === "repeat1" &&
    groupResolve?.patch?.keyPath === "Rows.Category" &&
    groupResolve?.patch?.sortDir === "asc"
);

// ── guided binding fix ──────────────────────────────────────────────────────
fix(cardByTitle("Compound formula")).click();
await tick();
check("binding form offers an expression", !!formField("Expression"));
applyButton().click();
await tick();
check("an empty binding is rejected", win.document.querySelector(".rs-loss-error")?.textContent.includes("produces the value"));
typeInto(formField("Expression"), "row.Amount * 2");
await tick();
applyButton().click();
await tick();
const bindingResolve = resolveMessages().at(-1);
check(
  "the binding fix posts a Rhai expression",
  bindingResolve?.patch?.kind === "binding" &&
    bindingResolve?.patch?.nodeId === "amountField" &&
    bindingResolve?.patch?.expr?.lang === "rhai" &&
    bindingResolve?.patch?.expr?.source === "row.Amount * 2"
);

// ── decisions ───────────────────────────────────────────────────────────────
check("decision section renders", win.document.body.textContent.includes("Decisions"));
check("decision states are human", win.document.body.textContent.includes("No longer matches") && win.document.body.textContent.includes("Applied"));

// ── Italian content (WP31 content pass) ─────────────────────────────────────
win.dispatchEvent(
  new win.MessageEvent("message", { data: { type: "losses", ir, locale: "it" } })
);
await tick();
check("Italian status labels", win.document.body.textContent.includes("Da controllare") && win.document.body.textContent.includes("Non trasferibile"));
check("Italian catalog title", win.document.body.textContent.includes("Grafico"));
check("Italian decisions heading", win.document.body.textContent.includes("Decisioni"));
const italianChart = cardByTitle("Grafico");
check("Italian chart card renders", !!italianChart);
if (italianChart) {
  button(italianChart, "Correggi").click();
  await tick();
  check(
    "Italian guided form",
    win.document.body.textContent.includes("Descrivi il grafico") &&
      !!formField("Categorie") &&
      !!formField("Valori")
  );
}

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nlosses panel checks passed");
