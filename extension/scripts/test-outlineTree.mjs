// Outline tree provider test (D017 / WP30): the structure is a real hierarchy —
// Page → sections/repeats/conditionals → children — with a working `getParent`
// chain for `TreeView.reveal`, context values for the WP30 actions, and the
// click route to `rpt-studio.selectBlock`.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-outline-tree-"));

// Minimal `vscode` surface the provider touches at runtime.
const shimPath = path.join(tmp, "vscode-shim.cjs");
fs.writeFileSync(
  shimPath,
  `class EventEmitter {
  constructor() { this.listeners = new Set(); }
  get event() {
    return (listener) => {
      this.listeners.add(listener);
      return { dispose: () => this.listeners.delete(listener) };
    };
  }
  fire(value) { for (const listener of [...this.listeners]) listener(value); }
  dispose() { this.listeners.clear(); }
}
class TreeItem {
  constructor(label, collapsibleState) { this.label = label; this.collapsibleState = collapsibleState; }
}
class ThemeIcon {
  constructor(id, color) { this.id = id; this.color = color; }
}
const TreeItemCollapsibleState = { None: 0, Collapsed: 1, Expanded: 2 };
module.exports = { EventEmitter, TreeItem, ThemeIcon, TreeItemCollapsibleState };
`
);

const bundle = path.join(tmp, "outlineTree.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "sidebar", "outlineTree.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
  alias: { vscode: shimPath },
});

const providerMod = await import(url.pathToFileURL(bundle).href);
const OutlineTreeProvider = providerMod.OutlineTreeProvider ?? providerMod.default?.OutlineTreeProvider;
if (typeof OutlineTreeProvider !== "function") {
  console.error("FAIL - outlineTree bundle export missing");
  process.exit(1);
}

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

// A v2 fixture: a page model, a header section with a text block, a repeat with
// a nested field, and a conditional with a checkbox.
const frame = (x, y, width, height) => ({ x, y, width, height });
const ir = {
  schemaVersion: "2",
  layout: "positioned",
  meta: { name: "outline-fixture" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 }, grid: { columns: 12 } },
  dataSources: [],
  fields: [{ path: "Rows.Amount", type: "number" }],
  document: {
    id: "root",
    kind: "section",
    frame: frame(0, 0, 210, 297),
    children: [
      {
        id: "head",
        kind: "section",
        role: "pageHeader",
        frame: frame(0, 0, 170, 20),
        children: [{ id: "title", kind: "text", text: "Invoice", frame: frame(0, 0, 60, 8) }],
      },
      {
        id: "rows",
        kind: "repeat",
        repeat: { collectionPath: "Rows", alias: "row" },
        frame: frame(0, 30, 170, 10),
        children: [{ id: "amount", kind: "field", data: { fieldPath: "row.Amount" }, frame: frame(0, 0, 40, 6) }],
      },
      {
        id: "flag",
        kind: "conditional",
        condition: { fieldPath: "row.Amount", operator: "equals", value: 0 },
        frame: frame(0, 50, 170, 10),
        children: [{ id: "check", kind: "checkbox", data: { fieldPath: "row.Amount" }, frame: frame(0, 0, 6, 6) }],
      },
    ],
  },
};

const provider = new OutlineTreeProvider();

// ── structure: Page → top-level containers → children ───────────────────────
provider.refresh(ir);
const roots = provider.getChildren();
check("Page pseudo-node is the single root", roots.length === 1 && roots[0].id === "root" && roots[0].label === "Page");
const top = provider.getChildren(roots[0]);
check("top-level blocks nest under Page", top.map((n) => n.id).join(",") === "head,rows,flag");
check("section children nest", provider.getChildren(top[0]).map((n) => n.id).join(",") === "title");
check("repeat children nest", provider.getChildren(top[1]).map((n) => n.id).join(",") === "amount");
check("conditional children nest", provider.getChildren(top[2]).map((n) => n.id).join(",") === "check");
check("leaf children are empty", provider.getChildren(provider.getChildren(top[1])[0]).length === 0);
check("section label carries the role", top[0].label === "Section [pageHeader]");
check("nested block labels carry their data", provider.getChildren(top[1])[0].label.includes("{{ row.Amount }}"));
check("repeat label carries the collection", top[1].label === "Repeat — Rows as row");
check("conditional label carries the comparison", top[2].label === "If — row.Amount == 0");

// ── getParent: the reveal contract ──────────────────────────────────────────
const amount = provider.getChildren(top[1])[0];
const rows = provider.getParent(amount);
const page = provider.getParent(rows);
check("getParent returns the containing repeat", rows?.id === "rows");
check("getParent walks up to Page", page?.id === "root");
check("getParent stops at the root", provider.getParent(page) === undefined);
check("getParent is implemented", typeof provider.getParent === "function");

const view = {
  message: undefined,
  revealed: [],
  reveal(node, options) {
    if (typeof provider.getParent !== "function") {
      throw new Error(
        "Required registered TreeDataProvider to implement 'getParent' method to access 'reveal' method"
      );
    }
    let current = node;
    const chain = [current];
    while (true) {
      const parent = provider.getParent(current);
      if (!parent) {
        break;
      }
      chain.unshift(parent);
      current = parent;
    }
    this.revealed.push({ node, options, chain });
    return Promise.resolve();
  },
};
provider.attach(view);

provider.select("amount");
check(
  "canvas selection reveals the node through the full parent chain",
  view.revealed.length === 1 &&
    view.revealed[0].node.id === "amount" &&
    view.revealed[0].options?.select === true &&
    view.revealed[0].chain.map((n) => n.id).join(",") === "root,rows,amount",
  view.revealed[0]?.chain.map((n) => n.id).join(",")
);
provider.select("missing");
check("unknown ids never reach reveal", view.revealed.length === 1);

// ── tree items: states, icons, context actions ──────────────────────────────
const pageItem = provider.getTreeItem(roots[0]);
check("Page is expanded on load", pageItem.collapsibleState === 2);
check("Page is not actionable", pageItem.contextValue === "outlinePage");
const sectionItem = provider.getTreeItem(top[0]);
check("containers start collapsed", sectionItem.collapsibleState === 1);
check("sections carry the edit context", sectionItem.contextValue === "outlineItem");
check("leaves have no expander", provider.getTreeItem(amount).collapsibleState === 0);
check("field leaves carry the bind context", provider.getTreeItem(amount).contextValue === "outlineItem outlineBinding");
check("checkbox leaves carry the bind context", provider.getTreeItem(provider.getChildren(top[2])[0]).contextValue === "outlineItem outlineBinding");
check(
  "click routes to rpt-studio.selectBlock with the node id",
  provider.getTreeItem(amount).command?.command === "rpt-studio.selectBlock" &&
    provider.getTreeItem(amount).command?.arguments?.[0] === "amount"
);
check("tree items carry kind icons", provider.getTreeItem(amount).iconPath?.id === "tag");
check("stable item ids survive refresh", provider.getTreeItem(amount).id === "amount");
const rowsTooltip = provider.getTreeItem(top[1]).tooltip;
check(
  "tree items carry the structure detail",
  typeof rowsTooltip === "string" && rowsTooltip.includes("repeat") && rowsTooltip.includes("rows")
);

// ── no reportset: empty tree + honest view message ──────────────────────────
provider.refresh(undefined);
check("no IR → empty tree", provider.getChildren().length === 0);
check("no IR → view message explains why", view.message === "Open a reportset to see its structure.");

if (failed > 0) {
  console.error(`\n${failed} failure(s)`);
  process.exit(1);
}
console.log("\noutline tree checks passed");
