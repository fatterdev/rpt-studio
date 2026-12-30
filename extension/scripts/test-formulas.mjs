// Formulas section gate: pure inventory/snippet/validation helpers plus the
// native Formulas tree provider (bundled with a minimal vscode shim). Pins the
// three groups (named @ formulas, lowered Rhai expression bindings, unresolved
// @ formula field bindings), deterministic order, snippets, validation and
// empty states.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-formulas-"));

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// ── pure helpers bundle (no vscode) ─────────────────────────────────────────
const bundle = path.join(tmp, "formulas.mjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "formulas.ts")],
  bundle: true,
  format: "esm",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});
const source = fs.readFileSync(bundle, "utf8");
const mod = await import(url.pathToFileURL(bundle).href);
check("bundle loads in plain node without vscode", typeof mod.collectFormulaInventory === "function");
check("bundle carries no vscode import", !/require\(["']vscode["']\)/.test(source));

// ── path helpers ────────────────────────────────────────────────────────────
check("isFormulaFieldPath accepts @ paths", mod.isFormulaFieldPath("@Total") === true);
check("isFormulaFieldPath accepts a bare @ path", mod.isFormulaFieldPath("@") === true);
check(
  "isFormulaFieldPath rejects plain, parameter and missing paths",
  mod.isFormulaFieldPath("Rows.Amount") === false &&
    mod.isFormulaFieldPath("?Param") === false &&
    mod.isFormulaFieldPath(undefined) === false &&
    mod.isFormulaFieldPath(null) === false
);
check("formulaDisplayName strips the @ prefix", mod.formulaDisplayName("@Total") === "Total");
check("formulaDisplayName leaves non-formula paths unchanged", mod.formulaDisplayName("Rows.Amount") === "Rows.Amount");
check("formulaDisplayName handles a bare @", mod.formulaDisplayName("@") === "");

// ── snippet helper ──────────────────────────────────────────────────────────
check(
  "formulaSnippet collapses whitespace and trims",
  mod.formulaSnippet('  field("a") +\n  field("b")  ') === 'field("a") + field("b")'
);
check(
  "formulaSnippet truncates with an ellipsis within maxLen",
  mod.formulaSnippet("abcdefghijklmnop", 8) === "abcdefg…" &&
    mod.formulaSnippet("abcdefghijklmnop", 8).length === 8
);
check("formulaSnippet leaves short sources intact", mod.formulaSnippet("1 + 1", 10) === "1 + 1");
check("formulaSnippet default max length is 60", mod.formulaSnippet("x".repeat(100)).length === 60);
check("formulaSnippet handles zero and one maxLen", mod.formulaSnippet("abc", 0) === "" && mod.formulaSnippet("abc", 1) === "…");

// ── validation helper ───────────────────────────────────────────────────────
const empty = mod.validateFormulaSource("   \n\t ");
check(
  "validateFormulaSource rejects empty/whitespace source",
  empty.ok === false && empty.code === "empty" && typeof empty.error === "string"
);
const blank = mod.validateFormulaSource("");
check("validateFormulaSource rejects an empty string", blank.ok === false && blank.code === "empty");
const ok = mod.validateFormulaSource('field("Rows.Amount") * 2');
check("validateFormulaSource accepts a Rhai source", ok.ok === true);
check("validateFormulaSource defaults to Rhai", mod.validateFormulaSource("1 + 1", undefined).ok === true);
const badLang = mod.validateFormulaSource("1 + 1", "crystal");
check(
  "validateFormulaSource rejects non-Rhai languages",
  badLang.ok === false && badLang.code === "unsupportedLang" && typeof badLang.error === "string"
);
check(
  "validateFormulaSource accepts Rhai case-insensitively",
  mod.validateFormulaSource("1 + 1", "RHAI").ok === true
);

// ── synthetic IR ────────────────────────────────────────────────────────────
const ir = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "formula-fixture" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [],
  fields: [
    { path: "@Total", type: "number", label: "Total amount" },
    { path: "Rows.Amount", type: "number" },
    { path: "@Label", type: "string" },
    { path: "?Param", type: "string" },
    { path: "@Unused", type: "boolean" },
  ],
  document: {
    id: "root",
    kind: "section",
    children: [
      {
        id: "runsText",
        kind: "text",
        runs: [
          { text: "Total: " },
          { expr: { lang: "rhai", source: 'field("Rows.Amount") * 2' } },
          { fieldPath: "@Total" },
          { fieldPath: "Rows.Amount" },
        ],
      },
      {
        id: "exprField",
        kind: "field",
        data: { expr: { lang: "rhai", source: 'field("Rows.Amount") + 1' } },
      },
      { id: "unresolvedField", kind: "field", data: { fieldPath: "@Total" } },
      { id: "plainField", kind: "field", data: { fieldPath: "Rows.Amount" } },
      {
        id: "repeatRows",
        kind: "repeat",
        repeat: {
          collectionPath: "Rows",
          alias: "row",
          filter: { lang: "rhai", source: "true" },
        },
        children: [
          {
            id: "nestedExpr",
            kind: "checkbox",
            data: { expr: { lang: "rhai", source: 'field("row.Amount") > 0' } },
          },
          { id: "nestedUnresolved", kind: "barcode", data: { fieldPath: "@Label" } },
        ],
      },
      {
        id: "tableNode",
        kind: "table",
        table: {
          columns: [20],
          rows: [
            {
              cells: [
                {
                  children: [
                    {
                      id: "cellExpr",
                      kind: "field",
                      data: { expr: { lang: "rhai", source: "1 + 1" } },
                    },
                  ],
                },
              ],
            },
          ],
        },
      },
    ],
  },
  totals: [],
  losses: [],
  decisions: [],
};

const inv = mod.collectFormulaInventory(ir);

// named formulas: fields[] order, @ paths only, name without @, usage counts
check(
  "named formulas are the @ fields in fields order",
  eq(inv.namedFormulas.map((f) => f.path), ["@Total", "@Label", "@Unused"]),
  JSON.stringify(inv.namedFormulas.map((f) => f.path))
);
check(
  "named formula metadata carries name/type/label",
  inv.namedFormulas[0].name === "Total" &&
    inv.namedFormulas[0].type === "number" &&
    inv.namedFormulas[0].label === "Total amount" &&
    inv.namedFormulas[1].name === "Label" &&
    inv.namedFormulas[1].label === undefined &&
    inv.namedFormulas[2].name === "Unused"
);
check(
  "usage counts count nodes and runs bound directly to the formula path",
  inv.namedFormulas[0].usageCount === 2 &&
    inv.namedFormulas[1].usageCount === 1 &&
    inv.namedFormulas[2].usageCount === 0,
  JSON.stringify(inv.namedFormulas.map((f) => f.usageCount))
);

// expression bindings: node data.expr + run expr in document order
check(
  "expression bindings follow document order (node data.expr and run expr)",
  eq(
    inv.expressionBindings.map((b) => ({
      nodeId: b.nodeId,
      kind: b.kind,
      source: b.source,
      runIndex: b.runIndex,
    })),
    [
      {
        nodeId: "runsText",
        kind: "text",
        source: 'field("Rows.Amount") * 2',
        runIndex: 1,
      },
      {
        nodeId: "exprField",
        kind: "field",
        source: 'field("Rows.Amount") + 1',
        runIndex: undefined,
      },
      {
        nodeId: "nestedExpr",
        kind: "checkbox",
        source: 'field("row.Amount") > 0',
        runIndex: undefined,
      },
      {
        nodeId: "cellExpr",
        kind: "field",
        source: "1 + 1",
        runIndex: undefined,
      },
    ]
  ),
  JSON.stringify(inv.expressionBindings)
);
check(
  "expression bindings carry lang rhai",
  inv.expressionBindings.every((b) => b.lang === "rhai")
);
check(
  "repeat filter scripts are not expression bindings (node/run scope)",
  !inv.expressionBindings.some((b) => b.nodeId === "repeatRows")
);

// unresolved formulas: node/runs fieldPath starting @, document order
check(
  "unresolved formula bindings follow document order (node fieldPath and run fieldPath)",
  eq(
    inv.unresolvedFormulas.map((b) => ({
      nodeId: b.nodeId,
      kind: b.kind,
      fieldPath: b.fieldPath,
      runIndex: b.runIndex,
    })),
    [
      { nodeId: "runsText", kind: "text", fieldPath: "@Total", runIndex: 2 },
      { nodeId: "unresolvedField", kind: "field", fieldPath: "@Total", runIndex: undefined },
      { nodeId: "nestedUnresolved", kind: "barcode", fieldPath: "@Label", runIndex: undefined },
    ]
  ),
  JSON.stringify(inv.unresolvedFormulas)
);
check(
  "plain field bindings are not unresolved formulas",
  !inv.unresolvedFormulas.some((b) => b.nodeId === "plainField")
);
check(
  "inventory counts match the three groups",
  eq(inv.counts, { namedFormulas: 3, expressionBindings: 4, unresolvedFormulas: 3 }),
  JSON.stringify(inv.counts)
);
check("inventory is deterministic across calls", eq(mod.collectFormulaInventory(ir), inv));

const emptyIr = {
  schemaVersion: "2",
  layout: "flow",
  meta: { name: "empty" },
  pageSetup: { size: "A4", margins: { top: 20, right: 20, bottom: 20, left: 20 } },
  dataSources: [],
  fields: [],
  document: { id: "root", kind: "section", children: [] },
  totals: [],
  losses: [],
  decisions: [],
};
const emptyInv = mod.collectFormulaInventory(emptyIr);
check(
  "empty IR yields empty groups and zero counts",
  eq(emptyInv.namedFormulas, []) &&
    eq(emptyInv.expressionBindings, []) &&
    eq(emptyInv.unresolvedFormulas, []) &&
    eq(emptyInv.counts, { namedFormulas: 0, expressionBindings: 0, unresolvedFormulas: 0 })
);

// ── sidebar provider (vscode shim) ──────────────────────────────────────────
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
class ThemeIcon { constructor(id, color) { this.id = id; this.color = color; } }
class MarkdownString { constructor(value) { this.value = value; } }
const TreeItemCollapsibleState = { None: 0, Collapsed: 1, Expanded: 2 };
module.exports = { EventEmitter, TreeItem, ThemeIcon, MarkdownString, TreeItemCollapsibleState };
`
);
const providerBundle = path.join(tmp, "formulasTree.cjs");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "sidebar", "formulasTree.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: providerBundle,
  logLevel: "silent",
  alias: { vscode: shimPath },
});
const providerMod = await import(url.pathToFileURL(providerBundle).href);
const FormulasTreeProvider = providerMod.FormulasTreeProvider ?? providerMod.default?.FormulasTreeProvider;
check("formulasTree bundle exports the provider", typeof FormulasTreeProvider === "function");

if (typeof FormulasTreeProvider === "function") {
  const provider = new FormulasTreeProvider();
  const view = { message: undefined, description: undefined, badge: undefined };
  provider.attach(view);
  provider.refresh(ir);

  check("view description names the scope", view.description === "formulas · expressions · unresolved");
  check("view has no message when formulas exist", view.message === undefined);
  check(
    "badge counts all formula items",
    view.badge?.value === 10 && view.badge?.tooltip === "Formulas and expression bindings",
    JSON.stringify(view.badge)
  );

  const groups = provider.getChildren();
  check(
    "tree roots are the three formula groups",
    eq(groups.map((g) => g.label), [
      "Named formulas",
      "Expression bindings",
      "Unresolved formulas",
    ]),
    JSON.stringify(groups.map((g) => g.label))
  );
  check(
    "groups start expanded",
    groups.every((g) => provider.getTreeItem(g).collapsibleState === 2)
  );

  const namedNodes = provider.getChildren(groups[0]);
  check(
    "named formulas group lists the @ fields",
    eq(namedNodes.map((n) => n.formula.path), ["@Total", "@Label", "@Unused"])
  );
  const totalItem = provider.getTreeItem(namedNodes[0]);
  check(
    "named formula item shows name, type/label and usage",
    totalItem.label === "Total" &&
      totalItem.description === "number · Total amount · 2 uses" &&
      totalItem.contextValue === "formulaField",
    `${totalItem.label} / ${totalItem.description}`
  );
  check(
    "named formula tooltip carries path and direct bindings",
    String(totalItem.tooltip?.value ?? totalItem.tooltip).includes("@Total") &&
      String(totalItem.tooltip?.value ?? totalItem.tooltip).includes("Direct bindings: 2")
  );
  const unusedItem = provider.getTreeItem(namedNodes[2]);
  check(
    "zero-usage named formula renders 0 uses",
    unusedItem.description === "boolean · 0 uses",
    unusedItem.description
  );

  const exprNodes = provider.getChildren(groups[1]);
  check("expression bindings group lists node and run scripts", exprNodes.length === 4);
  const runExprItem = provider.getTreeItem(exprNodes[0]);
  check(
    "run expression item labels node id/kind and snippet",
    runExprItem.label === "runsText — text" &&
      runExprItem.description === 'field("Rows.Amount") * 2 · run 1',
    `${runExprItem.label} / ${runExprItem.description}`
  );
  check(
    "expression item tooltip carries the full source",
    String(runExprItem.tooltip?.value ?? runExprItem.tooltip).includes('field("Rows.Amount") * 2')
  );
  check(
    "expression item has the formulaExpr context and selects the block",
    runExprItem.contextValue === "formulaExpr" &&
      runExprItem.command?.command === "rpt-studio.selectBlock" &&
      runExprItem.command?.arguments?.[0] === "runsText"
  );
  check("expression item uses the code icon", runExprItem.iconPath?.id === "code");
  const nodeExprItem = provider.getTreeItem(exprNodes[1]);
  check(
    "node expression item has no run suffix",
    nodeExprItem.label === "exprField — field" &&
      nodeExprItem.description === 'field("Rows.Amount") + 1' &&
      nodeExprItem.command?.arguments?.[0] === "exprField",
    `${nodeExprItem.label} / ${nodeExprItem.description}`
  );

  const unresolvedNodes = provider.getChildren(groups[2]);
  check("unresolved formulas group lists @ fieldPath bindings", unresolvedNodes.length === 3);
  const unresolvedRunItem = provider.getTreeItem(unresolvedNodes[0]);
  check(
    "unresolved run item shows formula path, node id and warning icon",
    unresolvedRunItem.label === "@Total — runsText" &&
      unresolvedRunItem.description === "text · run 2" &&
      unresolvedRunItem.iconPath?.id === "warning",
    `${unresolvedRunItem.label} / ${unresolvedRunItem.description}`
  );
  check(
    "unresolved item selects the owning block",
    unresolvedRunItem.contextValue === "formulaUnresolved" &&
      unresolvedRunItem.command?.command === "rpt-studio.selectBlock" &&
      unresolvedRunItem.command?.arguments?.[0] === "runsText"
  );
  const unresolvedTooltip = String(unresolvedRunItem.tooltip?.value ?? unresolvedRunItem.tooltip);
  check(
    "unresolved tooltip explains the formula did not lower and points to Losses/Problems",
    unresolvedTooltip.includes("did not lower to Rhai") &&
      unresolvedTooltip.includes("Losses and Problems") &&
      unresolvedTooltip.includes("@Total")
  );

  // empty states
  provider.refresh(undefined);
  check("no reportset clears the tree", provider.getChildren().length === 0);
  check(
    "no reportset shows the open-reportset message",
    view.message === "Open a reportset to inspect formulas and expression bindings." && view.badge === undefined,
    String(view.message)
  );
  provider.refresh(emptyIr);
  check("reportset with no formulas has no groups", provider.getChildren().length === 0);
  check(
    "reportset with no formulas shows the empty message",
    view.message === "No formulas or expression bindings in this reportset." && view.badge === undefined,
    String(view.message)
  );

  provider.refresh(ir);
  check("refresh restores the formula groups", provider.getChildren().length === 3);
  provider.dispose();
}

if (failed > 0) {
  console.error(`\nFORMULAS: ${failed} check(s) FAILED`);
  process.exit(1);
}
console.log("\nFORMULAS GREEN");
