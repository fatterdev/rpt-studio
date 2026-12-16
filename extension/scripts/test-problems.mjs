// Problems surface test (D017 / WP30, parity row `validate_report`): the
// normalized findings, the grouping/summary, and the real tree provider with
// the `selectBlock` command. The provider's validator is injected, so the test
// does not need the wasm core.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-problems-"));

// Minimal `vscode` surface the tree provider touches at runtime.
const shimPath = path.join(tmp, "vscode-shim.cjs");
fs.writeFileSync(
  shimPath,
  `class EventEmitter {
  constructor() { this.listeners = new Set(); }
  get event() { return (listener) => { this.listeners.add(listener); return { dispose: () => this.listeners.delete(listener) }; }; }
  fire(value) { for (const listener of [...this.listeners]) listener(value); }
  dispose() { this.listeners.clear(); }
}
class TreeItem {
  constructor(label, collapsibleState) { this.label = label; this.collapsibleState = collapsibleState; }
}
class ThemeIcon { constructor(id, color) { this.id = id; this.color = color; } }
class ThemeColor { constructor(id) { this.id = id; } }
const TreeItemCollapsibleState = { None: 0, Collapsed: 1, Expanded: 2 };
module.exports = { EventEmitter, TreeItem, ThemeIcon, ThemeColor, TreeItemCollapsibleState };
`
);

const bundle = (entry, outfile) => {
  const out = path.join(tmp, outfile);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, "src", entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: out,
    logLevel: "silent",
    alias: { vscode: shimPath },
  });
  return out;
};

const pure = await import(url.pathToFileURL(bundle("problems.ts", "problems.cjs")).href);
const treeMod = await import(url.pathToFileURL(bundle("sidebar/problemsTree.ts", "problemsTree.cjs")).href);
const ProblemsTreeProvider = treeMod.ProblemsTreeProvider;

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const report = {
  errors: [
    {
      severity: "error",
      code: "invariant.grid",
      message: "gridRef exceeds the page grid",
      path: "document.children[0]",
      nodeId: "n1",
      expected: "col + span <= 12",
      actual: "14",
      hint: "Reduce the span or add grid columns.",
    },
  ],
  warnings: [
    {
      severity: "warning",
      code: "warn.unbound",
      message: "field block has no data",
      nodeId: "n2",
    },
  ],
};

const items = pure.problemsFromReport(report);
check("errors lead, warnings follow", items.map((i) => i.severity).join(",") === "error,warning");
check("plain detail carries the code and hint", items[0].detail.includes("invariant.grid") && items[0].detail.includes("Hint:"));
check("grouping is Errors then Warnings", pure.groupProblems(items).map((g) => g.label).join(",") === "Errors,Warnings");
check("summary counts both", pure.problemSummary(items) === "1 error, 1 warning", pure.problemSummary(items));
check("empty summary is explicit", pure.problemSummary([]) === "No validation problems.");

let validated = 0;
const provider = new ProblemsTreeProvider((text) => {
  validated++;
  if (validated === 1) {
    check("validator receives the live IR JSON", text.includes("\"children\":[]"));
  }
  return report;
});
const view = { message: undefined, badge: undefined };
provider.attach(view);

const ir = { document: { kind: "section", children: [] } };
const refreshed = provider.refresh(ir);
check("refresh validates once", validated === 1);
check("refresh returns the normalized items", refreshed.length === 2);
check("badge counts the findings", view.badge?.value === 2);
check("view message clears when findings exist", view.message === undefined);

const groups = provider.getChildren();
check("root children are the two groups", groups.length === 2 && groups[0].label === "Errors");
const errors = provider.getChildren(groups[0]);
check("group children are problems", errors.length === 1 && errors[0].kind === "problem");
const errorItem = provider.getTreeItem(errors[0]);
check(
  "a hinted problem selects the block in the canvas",
  errorItem.command?.command === "rpt-studio.selectBlock" &&
    errorItem.command?.arguments?.[0] === "n1"
);
check("problem items carry the severity icon", errorItem.iconPath?.id === "error");
check("problem tooltip carries the technical detail", String(errorItem.tooltip).includes("invariant.grid"));
const warningItem = provider.getTreeItem(provider.getChildren(groups[1])[0]);
check("warning items carry the warning icon", warningItem.iconPath?.id === "warning");
check("warnings with a hint also navigate", warningItem.command?.arguments?.[0] === "n2");

// DM3: the shared BindingDiagnostic surface (schema-invalid = error).
const bindingItems = pure.problemsFromBindings([
  {
    code: "binding.pathUnknown",
    severity: "error",
    message: 'binding "data.nope" does not resolve in the data model',
    path: "/document/children/0/data/fieldPath",
    nodeId: "bad",
  },
]);
check(
  "binding diagnostics are errors",
  bindingItems.length === 1 &&
    bindingItems[0].severity === "error" &&
    bindingItems[0].code === "binding.pathUnknown"
);
check(
  "binding detail carries the IR path",
  bindingItems[0].detail.includes("/document/children/0/data/fieldPath")
);

const modeled = {
  dataSources: [
    {
      id: "orders",
      kind: "json",
      model: {
        version: 1,
        root: { name: "data", kind: "object", children: [{ name: "id", kind: "number" }] },
      },
    },
  ],
  fields: [],
  totals: [],
  document: {
    kind: "section",
    children: [{ id: "bad", kind: "field", data: { fieldPath: "data.nope" } }],
  },
};
const merged = provider.refresh(modeled);
check(
  "model binding diagnostics join the Problems list",
  merged.some((entry) => entry.code === "binding.pathUnknown" && entry.nodeId === "bad")
);
check(
  "schema-invalid bindings are never downgraded",
  merged.find((entry) => entry.code === "binding.pathUnknown")?.severity === "error"
);

provider.refresh(undefined);
check("no IR clears the groups", provider.getChildren().length === 0);
check("no IR explains the empty view", view.message === "Open a reportset to see validation problems.");
check("no IR clears the badge", view.badge === undefined);

// D020 / WP33: image asset findings.
const PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const GIF_BASE64 = Buffer.from("GIF89a\x01\x00\x01\x00", "latin1").toString("base64");
const imageIr = {
  document: {
    kind: "section",
    children: [
      { id: "logo", kind: "image", image: { source: "assets/logo.png" } },
      { id: "anim", kind: "image", image: { source: "assets/anim.gif" } },
      { id: "gone", kind: "image", image: { source: "assets/gone.png" } },
      { id: "inline", kind: "image", image: { source: "data:image/png;base64,AAAA" } },
      { id: "empty", kind: "image" },
    ],
  },
};
const assetItems = pure.problemsFromAssets(imageIr, {
  "assets/logo.png": PNG_BASE64,
  "assets/anim.gif": GIF_BASE64,
});
check(
  "a missing asset is an error with the image node",
  assetItems.some(
    (entry) =>
      entry.code === "asset.missing" &&
      entry.severity === "error" &&
      entry.nodeId === "gone" &&
      entry.path === "assets/gone.png"
  )
);
check(
  "the missing asset quick fix is Choose image…",
  assetItems.find((entry) => entry.code === "asset.missing")?.hint === "Choose image…"
);
check(
  "a gif is an asset.encoding warning",
  assetItems.some(
    (entry) =>
      entry.code === "asset.encoding" &&
      entry.severity === "warning" &&
      entry.nodeId === "anim"
  )
);
check(
  "a data: URI and an empty placement produce no asset finding",
  !assetItems.some((entry) => entry.nodeId === "inline" || entry.nodeId === "empty")
);
check(
  "a pdf-safe image produces no finding",
  !assetItems.some((entry) => entry.nodeId === "logo")
);

const withAssets = provider.refresh(imageIr, {
  "assets/logo.png": PNG_BASE64,
  "assets/anim.gif": GIF_BASE64,
});
check(
  "the Problems tree includes the asset findings",
  withAssets.some((entry) => entry.code === "asset.missing") &&
    withAssets.some((entry) => entry.code === "asset.encoding")
);
check(
  "an asset problem navigates to its block",
  provider
    .getTreeItem(
      provider
        .getChildren()
        .find((group) => group.label === "Errors")
        .items.find((entry) => entry.code === "asset.missing")
    )
    .command?.arguments?.[0] === "gone"
);
if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nproblems checks passed");
