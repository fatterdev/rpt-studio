// Formulas sidebar (native tree): the formula surface of the live/working IR.
// Groups named formula fields (`fields[]` `@Name`), lowered Rhai expression
// bindings (node `data.expr` and rich-text run `expr`) and unresolved formula
// bindings (a `@Name` fieldPath left by a formula that did not lower). Clicking
// an expression/unresolved item selects the owning block in the canvas; the
// edit command rides on the `formulaExpr` context value.
import * as vscode from "vscode";
import {
  FormulaExpressionBinding,
  FormulaFieldInfo,
  FormulaInventory,
  FormulaUnresolvedBinding,
  collectFormulaInventory,
  formulaDisplayName,
  formulaSnippet,
} from "../formulas";
import { ProjectIR } from "../ir";
import { tSidebar } from "./sidebarCopy";

export type FormulasNode =
  | {
      kind: "group";
      group: "named" | "expressions" | "unresolved";
      label: string;
      icon: string;
    }
  | { kind: "formula"; formula: FormulaFieldInfo }
  | { kind: "expr"; binding: FormulaExpressionBinding }
  | { kind: "unresolved"; binding: FormulaUnresolvedBinding };

function emptyInventory(): FormulaInventory {
  return {
    namedFormulas: [],
    expressionBindings: [],
    unresolvedFormulas: [],
    counts: {
      namedFormulas: 0,
      expressionBindings: 0,
      unresolvedFormulas: 0,
    },
  };
}

export class FormulasTreeProvider implements vscode.TreeDataProvider<FormulasNode> {
  private readonly emitter = new vscode.EventEmitter<FormulasNode | undefined | void>();
  readonly onDidChangeTreeData = this.emitter.event;

  private hasIr = false;
  private inventory: FormulaInventory = emptyInventory();
  private view: vscode.TreeView<FormulasNode> | undefined;

  public attach(view: vscode.TreeView<FormulasNode>): void {
    this.view = view;
    view.description = tSidebar("formulasScope");
  }

  public refresh(ir: ProjectIR | undefined): void {
    this.hasIr = !!ir;
    this.inventory = ir ? collectFormulaInventory(ir) : emptyInventory();
    this.emitter.fire();
    if (!this.view) {
      return;
    }
    this.view.description = tSidebar("formulasScope");
    if (!ir) {
      this.view.message = tSidebar("emptyFormulas");
      this.view.badge = undefined;
      return;
    }
    const total =
      this.inventory.namedFormulas.length +
      this.inventory.expressionBindings.length +
      this.inventory.unresolvedFormulas.length;
    this.view.message = total === 0 ? tSidebar("noFormulas") : undefined;
    this.view.badge =
      total > 0
        ? { value: total, tooltip: tSidebar("formulasBadge") }
        : undefined;
  }

  public getTreeItem(node: FormulasNode): vscode.TreeItem {
    switch (node.kind) {
      case "group": {
        const item = new vscode.TreeItem(
          node.label,
          vscode.TreeItemCollapsibleState.Expanded
        );
        item.id = `formula-group-${node.group}`;
        item.iconPath = new vscode.ThemeIcon(node.icon);
        item.contextValue = "formulaGroup";
        return item;
      }
      case "formula": {
        const formula = node.formula;
        const item = new vscode.TreeItem(
          formulaDisplayName(formula.path),
          vscode.TreeItemCollapsibleState.None
        );
        item.id = `formula-field-${formula.path}`;
        item.iconPath = new vscode.ThemeIcon("symbol-operator");
        item.description = `${formula.type}${formula.label ? ` · ${formula.label}` : ""} · ${tSidebar(
          formula.usageCount === 1 ? "useOne" : "useMany",
          { count: formula.usageCount }
        )}`;
        item.tooltip = new vscode.MarkdownString(
          tSidebar("formulaTooltip", {
            path: formula.path,
            type: formula.type,
            label: formula.label ? ` · ${formula.label}` : "",
            count: formula.usageCount,
          })
        );
        item.contextValue = "formulaField";
        return item;
      }
      case "expr": {
        const binding = node.binding;
        const runSuffix =
          binding.runIndex !== undefined
            ? tSidebar("formulaRunSuffix", { index: binding.runIndex })
            : "";
        const item = new vscode.TreeItem(
          `${binding.nodeId} — ${binding.kind}`,
          vscode.TreeItemCollapsibleState.None
        );
        item.id = `formula-expr-${binding.nodeId}${
          binding.runIndex !== undefined ? `-run-${binding.runIndex}` : ""
        }`;
        item.iconPath = new vscode.ThemeIcon("code");
        item.description = `${formulaSnippet(binding.source)}${runSuffix}`;
        item.tooltip = new vscode.MarkdownString(
          tSidebar("formulaExprTooltip", {
            node: binding.nodeId,
            kind: binding.kind,
            run: runSuffix,
            source: binding.source,
          })
        );
        item.contextValue = "formulaExpr";
        item.command = {
          command: "rpt-studio.selectBlock",
          title: tSidebar("selectInCanvas"),
          arguments: [binding.nodeId],
        };
        return item;
      }
      case "unresolved": {
        const binding = node.binding;
        const runSuffix =
          binding.runIndex !== undefined
            ? tSidebar("formulaRunSuffix", { index: binding.runIndex })
            : "";
        const item = new vscode.TreeItem(
          `${binding.fieldPath} — ${binding.nodeId}`,
          vscode.TreeItemCollapsibleState.None
        );
        item.id = `formula-unresolved-${binding.nodeId}-${binding.fieldPath}${
          binding.runIndex !== undefined ? `-run-${binding.runIndex}` : ""
        }`;
        item.iconPath = new vscode.ThemeIcon("warning");
        item.description = `${binding.kind}${runSuffix}`;
        item.tooltip = new vscode.MarkdownString(
          tSidebar("unresolvedFormulaTooltip", {
            path: binding.fieldPath,
            node: binding.nodeId,
            kind: binding.kind,
            run: runSuffix,
          })
        );
        item.contextValue = "formulaUnresolved";
        item.command = {
          command: "rpt-studio.selectBlock",
          title: tSidebar("selectInCanvas"),
          arguments: [binding.nodeId],
        };
        return item;
      }
    }
  }

  public getChildren(element?: FormulasNode): FormulasNode[] {
    if (!this.hasIr) {
      return [];
    }
    if (!element) {
      const groups: FormulasNode[] = [];
      if (this.inventory.namedFormulas.length > 0) {
        groups.push({
          kind: "group",
          group: "named",
          label: tSidebar("groupNamedFormulas"),
          icon: "symbol-operator",
        });
      }
      if (this.inventory.expressionBindings.length > 0) {
        groups.push({
          kind: "group",
          group: "expressions",
          label: tSidebar("groupExpressionBindings"),
          icon: "code",
        });
      }
      if (this.inventory.unresolvedFormulas.length > 0) {
        groups.push({
          kind: "group",
          group: "unresolved",
          label: tSidebar("groupUnresolvedFormulas"),
          icon: "warning",
        });
      }
      return groups;
    }
    if (element.kind === "group") {
      switch (element.group) {
        case "named":
          return this.inventory.namedFormulas.map(
            (formula) => ({ kind: "formula", formula }) as FormulasNode
          );
        case "expressions":
          return this.inventory.expressionBindings.map(
            (binding) => ({ kind: "expr", binding }) as FormulasNode
          );
        case "unresolved":
          return this.inventory.unresolvedFormulas.map(
            (binding) => ({ kind: "unresolved", binding }) as FormulasNode
          );
      }
    }
    return [];
  }

  public dispose(): void {
    this.emitter.dispose();
  }
}
