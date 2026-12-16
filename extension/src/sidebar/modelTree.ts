// Data model explorer (D019 / DM3): the declared `dataSources[].model` trees
// as a native tree view. A leaf inserts a bound Field in the current scope; an
// array inserts a Repeat (the host plans the nested chain and commits one
// edit). The view is a projection of the live IR: it never mutates anything.
import * as vscode from "vscode";
import { ProjectIR } from "../ir";
import { ModelSourceTree, ModelTreeNode, modelSources } from "../modelTree";
import { tSidebar } from "./sidebarCopy";

export type ModelNode =
  | { kind: "source"; source: ModelSourceTree }
  | { kind: "node"; node: ModelTreeNode };

const KIND_ICONS: Record<string, string> = {
  object: "symbol-class",
  array: "symbol-array",
  string: "symbol-string",
  number: "symbol-number",
  date: "calendar",
  boolean: "symbol-boolean",
  mixed: "question",
};

const KIND_LABELS: Record<string, string> = {
  object: "modelKindObject",
  array: "modelKindArray",
  string: "modelKindString",
  number: "modelKindNumber",
  date: "modelKindDate",
  boolean: "modelKindBoolean",
  mixed: "modelKindMixed",
};

function kindLabel(kind: string): string {
  const key = KIND_LABELS[kind];
  return key ? tSidebar(key as Parameters<typeof tSidebar>[0]) : kind;
}

export class ModelTreeProvider implements vscode.TreeDataProvider<ModelNode> {
  private readonly emitter = new vscode.EventEmitter<ModelNode | undefined | void>();
  readonly onDidChangeTreeData = this.emitter.event;

  private sources: ModelSourceTree[] = [];
  private view: vscode.TreeView<ModelNode> | undefined;

  public attach(view: vscode.TreeView<ModelNode>): void {
    this.view = view;
  }

  public refresh(ir: ProjectIR | undefined): void {
    this.sources = ir ? modelSources(ir) : [];
    this.emitter.fire();
    if (!this.view) {
      return;
    }
    this.view.message =
      this.sources.length === 0 ? tSidebar("emptyDataModel") : undefined;
    this.view.badge =
      this.sources.length > 0
        ? { value: this.sources.length, tooltip: tSidebar("dataModelBadge") }
        : undefined;
  }

  public getTreeItem(node: ModelNode): vscode.TreeItem {
    if (node.kind === "source") {
      const item = new vscode.TreeItem(
        `${node.source.id} — ${node.source.kind}`,
        vscode.TreeItemCollapsibleState.Expanded
      );
      item.iconPath = new vscode.ThemeIcon("database");
      item.contextValue = "modelSource";
      item.tooltip = node.source.description
        ? new vscode.MarkdownString(
            tSidebar("modelSourceTooltip", {
              id: node.source.id,
              kind: node.source.kind,
              description: node.source.description,
            })
          )
        : tSidebar("modelSourceInertTooltip", {
            id: node.source.id,
            kind: node.source.kind,
          });
      return item;
    }
    const model = node.node;
    const label = model.label?.trim() ? model.label : model.name;
    const expanded = model.kind === "object" || model.kind === "array";
    const item = new vscode.TreeItem(
      label,
      expanded
        ? vscode.TreeItemCollapsibleState.Expanded
        : vscode.TreeItemCollapsibleState.None
    );
    item.iconPath = new vscode.ThemeIcon(KIND_ICONS[model.kind] ?? "question");
    item.description =
      model.kind === "array"
        ? `${kindLabel(model.kind)} · ${model.children?.length ?? 0}`
        : kindLabel(model.kind) +
          (model.nullable ? ` · ${tSidebar("modelNullable")}` : "");
    item.contextValue =
      model.kind === "object"
        ? "modelObject"
        : model.kind === "array"
          ? "modelArray"
          : "modelLeaf";
    const lines = [
      `\`${model.modelPath}\``,
      model.description ? model.description : undefined,
      model.nullable ? tSidebar("modelNullable") : undefined,
    ].filter(Boolean);
    item.tooltip = new vscode.MarkdownString(lines.join("\n\n"));
    item.command = {
      command:
        model.kind === "array"
          ? "rpt-studio.insertModelCollection"
          : "rpt-studio.insertField",
      title:
        model.kind === "array"
          ? tSidebar("modelInsertCollection")
          : tSidebar("modelInsertField"),
      arguments: [model],
    };
    return item;
  }

  public getChildren(element?: ModelNode): ModelNode[] {
    if (!element) {
      return this.sources.map((source) => ({ kind: "source", source }) as ModelNode);
    }
    if (element.kind === "source") {
      return [{ kind: "node", node: element.source.root }];
    }
    return (element.node.children ?? []).map(
      (child) => ({ kind: "node", node: child }) as ModelNode
    );
  }

  public dispose(): void {
    this.emitter.dispose();
  }
}
