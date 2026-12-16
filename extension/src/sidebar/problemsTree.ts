import * as vscode from "vscode";
import type { CoreValidationReport } from "../coreWasm";
import { ProjectIR } from "../ir";
import { bindingDiagnostics } from "../modelTree";
import {
  ProblemGroup,
  ProblemItem,
  groupProblems,
  problemSummary,
  problemsFromAssets,
  problemsFromBindings,
  problemsFromReport,
} from "../problems";
import { sidebarLocale, tSidebar } from "./sidebarCopy";

export type ProblemNode = ProblemGroup | ({ kind: "problem" } & ProblemItem);

// Native Problems tree (D017 / WP30): the live document is validated through
// the v2 core on every IR change; errors and warnings are grouped, a click
// selects the hinted block in the canvas (the same `selectBlock` route the
// Outline and the Data & bindings view use).
export class ProblemsTreeProvider implements vscode.TreeDataProvider<ProblemNode> {
  private readonly emitter = new vscode.EventEmitter<ProblemNode | undefined | void>();
  readonly onDidChangeTreeData = this.emitter.event;

  private items: ProblemItem[] = [];
  private groups: ProblemGroup[] = [];
  private view: vscode.TreeView<ProblemNode> | undefined;

  constructor(private readonly validate: (text: string) => CoreValidationReport) {}

  public attach(view: vscode.TreeView<ProblemNode>): void {
    this.view = view;
  }

  /** Validates the live IR and returns the normalized findings (the canvas
   * inline markers use the same list). DM3 adds the model binding diagnostics:
   * a schema-invalid binding is an error. D020 / WP33 adds the image asset
   * findings when the caller has the loaded asset map. */
  public refresh(
    ir: ProjectIR | undefined,
    assets?: Record<string, string>
  ): ProblemItem[] {
    const core = ir ? problemsFromReport(this.validate(JSON.stringify(ir))) : [];
    const bindings = ir ? problemsFromBindings(bindingDiagnostics(ir)) : [];
    const assetItems =
      ir && assets ? problemsFromAssets(ir, assets) : [];
    this.items = [...core, ...bindings, ...assetItems].sort((a, b) =>
      a.severity === b.severity ? 0 : a.severity === "error" ? -1 : 1
    );
    this.groups = groupProblems(this.items, sidebarLocale());
    this.emitter.fire();
    if (this.view) {
      this.view.message = ir
        ? this.items.length > 0
          ? undefined
          : tSidebar("noValidationProblems")
        : tSidebar("emptyProblems");
      this.view.badge =
        this.items.length > 0
          ? { value: this.items.length, tooltip: problemSummary(this.items, sidebarLocale()) }
          : undefined;
    }
    return this.items;
  }

  public getTreeItem(node: ProblemNode): vscode.TreeItem {
    if (node.kind === "group") {
      const item = new vscode.TreeItem(
        node.label,
        vscode.TreeItemCollapsibleState.Expanded
      );
      item.iconPath = new vscode.ThemeIcon(
        node.severity === "error" ? "error" : "warning",
        new vscode.ThemeColor(
          node.severity === "error"
            ? "problemsErrorIcon.foreground"
            : "problemsWarningIcon.foreground"
        )
      );
      item.description = `${node.items.length}`;
      return item;
    }
    const item = new vscode.TreeItem(node.message);
    item.iconPath = new vscode.ThemeIcon(
      node.severity === "error" ? "error" : "warning",
      new vscode.ThemeColor(
        node.severity === "error"
          ? "problemsErrorIcon.foreground"
          : "problemsWarningIcon.foreground"
      )
    );
    item.description = node.nodeId ?? node.path;
    item.tooltip = node.detail;
    item.contextValue = "problem";
    if (node.nodeId) {
      item.command = {
        command: "rpt-studio.selectBlock",
        title: tSidebar("goToBlock"),
        arguments: [node.nodeId],
      };
    }
    return item;
  }

  public getChildren(element?: ProblemNode): ProblemNode[] {
    if (!element) {
      return this.groups;
    }
    if (element.kind === "group") {
      return element.items.map((item) => ({ kind: "problem" as const, ...item }));
    }
    return [];
  }

  public dispose(): void {
    this.emitter.dispose();
  }
}
