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
check("empty summary is honest", pure.problemSummary([]) === "No validation problems.");

let validated = 0;
const provider = new ProblemsTreeProvider((text) => {
  validated++;
  check("validator receives the live IR JSON", text.includes("\"children\":[]"));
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

provider.refresh(undefined);
check("no IR clears the groups", provider.getChildren().length === 0);
check("no IR explains the empty view", view.message === "Open a reportset to see validation problems.");
check("no IR clears the badge", view.badge === undefined);

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\nproblems checks passed");
