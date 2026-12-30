import * as vscode from "vscode";
import { IrNode, ProjectIR } from "../ir";
import { tSidebar } from "./sidebarCopy";

interface Usage {
  id: string;
  container: string;
}

interface RepeatUsage {
  path: string;
  alias: string;
  usages: Usage[];
}

interface ConditionUsage {
  fieldPath: string;
  operator: string;
  value: string;
  usages: Usage[];
}

interface DataSourceUsage {
  id: string;
  kind: string;
  description?: string;
  fields: string[];
}

export type RefsNode =
  | {
      kind: "group";
      group: "bindings" | "repeats" | "conditions" | "dataSources" | "unused";
      label: string;
      icon: string;
    }
  | { kind: "binding"; path: string; usages: Usage[] }
  | { kind: "usage"; label: string; id: string }
  | { kind: "repeat"; data: RepeatUsage }
  | { kind: "condition"; data: ConditionUsage }
  | { kind: "datasource"; data: DataSourceUsage }
  | { kind: "datasourceField"; path: string; sourceId: string }
  | { kind: "unused"; path: string };

// Field references of the current reportset: bound fields with their usage
// sites, repeat collections, conditions, the read-only declarative data
// sources, and declared fields never bound. v2 reads the inline node fields.
export class RefsTreeProvider implements vscode.TreeDataProvider<RefsNode> {
  private readonly emitter = new vscode.EventEmitter<RefsNode | undefined | void>();
  readonly onDidChangeTreeData = this.emitter.event;

  private ir: ProjectIR | undefined;
  private view: vscode.TreeView<RefsNode> | undefined;

  public attach(view: vscode.TreeView<RefsNode>): void {
    this.view = view;
    view.description = tSidebar("refsScope");
  }

  public refresh(ir: ProjectIR | undefined): void {
    this.ir = ir;
    this.emitter.fire();
    if (!this.view) {
      return;
    }
    this.view.description = tSidebar("refsScope");
    if (!ir) {
      this.view.message = tSidebar("emptyRefs");
      this.view.badge = undefined;
      return;
    }
    this.view.message = undefined;
    this.view.badge = {
      value: new Set(this.bindings(ir).map((b) => b.path)).size,
      tooltip: tSidebar("distinctBoundPaths"),
    };
  }

  public getTreeItem(node: RefsNode): vscode.TreeItem {
    switch (node.kind) {
      case "group": {
        const item = new vscode.TreeItem(node.label, vscode.TreeItemCollapsibleState.Expanded);
        item.iconPath = new vscode.ThemeIcon(node.icon);
        return item;
      }
      case "binding": {
        const item = new vscode.TreeItem(node.path, vscode.TreeItemCollapsibleState.Expanded);
        item.iconPath = new vscode.ThemeIcon("tag");
        item.description =
          node.usages.length === 1
            ? tSidebar("useOne", { count: node.usages.length })
            : tSidebar("useMany", { count: node.usages.length });
        item.tooltip = new vscode.MarkdownString(
          tSidebar("boundFieldTooltip", { path: node.path })
        );
        item.contextValue = "refsBinding";
        item.command = {
          command: "rpt-studio.insertField",
          title: tSidebar("insertFieldTitle"),
          arguments: [node.path],
        };
        return item;
      }
      case "usage": {
        const item = new vscode.TreeItem(tSidebar("inContainer", { container: node.label }));
        item.iconPath = new vscode.ThemeIcon("target");
        item.command = {
          command: "rpt-studio.selectBlock",
          title: tSidebar("selectInCanvas"),
          arguments: [node.id],
        };
        item.tooltip = tSidebar("selectInCanvasTooltip");
        return item;
      }
      case "repeat": {
        const item = new vscode.TreeItem(
          tSidebar("pathAsAlias", {
            path: node.data.path || "?",
            alias: node.data.alias || "?",
          }),
          vscode.TreeItemCollapsibleState.Expanded
        );
        item.iconPath = new vscode.ThemeIcon("repeat");
        item.description =
          node.data.usages.length === 1
            ? tSidebar("fieldOne", { count: node.data.usages.length })
            : tSidebar("fieldMany", { count: node.data.usages.length });
        return item;
      }
      case "condition": {
        const label = `${node.data.fieldPath || "?"} ${node.data.operator}${node.data.value ? ` ${node.data.value}` : ""}`;
        const item = new vscode.TreeItem(label, vscode.TreeItemCollapsibleState.Expanded);
        item.iconPath = new vscode.ThemeIcon("filter");
        item.description =
          node.data.usages.length === 1
            ? tSidebar("fieldOne", { count: node.data.usages.length })
            : tSidebar("fieldMany", { count: node.data.usages.length });
        return item;
      }
      case "datasource": {
        const item = new vscode.TreeItem(
          `${node.data.id} — ${node.data.kind}`,
          node.data.fields.length > 0
            ? vscode.TreeItemCollapsibleState.Expanded
            : vscode.TreeItemCollapsibleState.None
        );
        item.iconPath = new vscode.ThemeIcon("database");
        item.description =
          node.data.fields.length === 1
            ? tSidebar("fieldOne", { count: node.data.fields.length })
            : tSidebar("fieldMany", { count: node.data.fields.length });
        item.tooltip = node.data.description
          ? new vscode.MarkdownString(
              tSidebar("declarativeSource", {
                id: node.data.id,
                kind: node.data.kind,
                description: node.data.description,
              })
            )
          : tSidebar("inertDataSource");
        return item;
      }
      case "datasourceField": {
        const item = new vscode.TreeItem(node.path);
        item.iconPath = new vscode.ThemeIcon("symbol-field");
        item.description = tSidebar("sourceLabel", { source: node.sourceId });
        item.contextValue = "refsField";
        item.tooltip = new vscode.MarkdownString(
          tSidebar("declaredFieldTooltip", { path: node.path, source: node.sourceId })
        );
        item.command = {
          command: "rpt-studio.insertField",
          title: tSidebar("insertFieldTitle"),
          arguments: [node.path],
        };
        return item;
      }
      case "unused": {
        const item = new vscode.TreeItem(node.path);
        item.iconPath = new vscode.ThemeIcon("warning");
        item.description = tSidebar("declaredNeverBound");
        item.contextValue = "refsUnused";
        item.tooltip = new vscode.MarkdownString(
          tSidebar("unboundFieldTooltip", { path: node.path })
        );
        item.command = {
          command: "rpt-studio.insertField",
          title: tSidebar("insertFieldTitle"),
          arguments: [node.path],
        };
        return item;
      }
    }
  }

  public getChildren(element?: RefsNode): RefsNode[] {
    if (!this.ir) {
      return [];
    }
    if (!element) {
      const { bindings, repeats, conditions, dataSources, unused } = this.model(this.ir);
      const groups: RefsNode[] = [];
      if (bindings.length > 0) {
        groups.push({
          kind: "group",
          group: "bindings",
          label: tSidebar("groupBindings"),
          icon: "symbol-variable",
        });
      }
      if (repeats.length > 0) {
        groups.push({
          kind: "group",
          group: "repeats",
          label: tSidebar("groupRepeats"),
          icon: "repeat",
        });
      }
      if (conditions.length > 0) {
        groups.push({
          kind: "group",
          group: "conditions",
          label: tSidebar("groupConditions"),
          icon: "filter",
        });
      }
      if (dataSources.length > 0) {
        groups.push({
          kind: "group",
          group: "dataSources",
          label: tSidebar("groupDataSources"),
          icon: "database",
        });
      }
      if (unused.length > 0) {
        groups.push({
          kind: "group",
          group: "unused",
          label: tSidebar("groupUnused"),
          icon: "warning",
        });
      }
      return groups;
    }
    const ir = this.ir;
    const { bindings, repeats, conditions, dataSources, unused } = this.model(ir);
    switch (element.kind) {
      case "group":
        switch (element.group) {
          case "bindings":
            return bindings;
          case "repeats":
            return repeats.map((r) => ({ kind: "repeat", data: r }) as RefsNode);
          case "conditions":
            return conditions.map((c) => ({ kind: "condition", data: c }) as RefsNode);
          case "dataSources":
            return dataSources.map((source) => ({ kind: "datasource", data: source }) as RefsNode);
          case "unused":
            return unused.map((p) => ({ kind: "unused", path: p }) as RefsNode);
        }
        return [];
      case "binding":
        return element.usages.map(
          (u) => ({ kind: "usage", label: u.container, id: u.id }) as RefsNode
        );
      case "repeat":
        return element.data.usages.map(
          (u) => ({ kind: "usage", label: u.container, id: u.id }) as RefsNode
        );
      case "condition":
        return element.data.usages.map(
          (u) => ({ kind: "usage", label: u.container, id: u.id }) as RefsNode
        );
      case "datasource":
        return element.data.fields.map(
          (path) => ({ kind: "datasourceField", path, sourceId: element.data.id }) as RefsNode
        );
      default:
        return [];
    }
  }

  private bindings(ir: ProjectIR): { nodeId: string; path: string }[] {
    const bindings: { nodeId: string; path: string }[] = [];
    const walk = (node: IrNode): void => {
      const path = node.data?.fieldPath;
      if (path) {
        bindings.push({ nodeId: node.id, path });
      }
      for (const child of node.children ?? []) {
        walk(child);
      }
    };
    walk(ir.document);
    return bindings;
  }

  private model(ir: ProjectIR): {
    bindings: RefsNode[];
    repeats: RepeatUsage[];
    conditions: ConditionUsage[];
    dataSources: DataSourceUsage[];
    unused: string[];
  } {
    const bindingsByPath = new Map<string, Usage[]>();
    const repeats: RepeatUsage[] = [];
    const conditions: ConditionUsage[] = [];

    const opLabel = (op: string): string => {
      if (op === "equals") return "==";
      if (op === "notEquals") return "!=";
      if (op === "falsy") return tSidebar("opFalsy");
      return tSidebar("opTruthy");
    };

    const walk = (
      node: IrNode,
      container: string,
      scope?: { repeat?: RepeatUsage; condition?: ConditionUsage }
    ): void => {
      const path = node.data?.fieldPath;
      if (path) {
        const usage: Usage = { id: node.id, container };
        const list = bindingsByPath.get(path) ?? [];
        list.push(usage);
        bindingsByPath.set(path, list);
        scope?.repeat?.usages.push(usage);
        scope?.condition?.usages.push(usage);
      }
      switch (node.kind) {
        case "section": {
          for (const child of node.children ?? []) {
            walk(child, container, scope);
          }
          break;
        }
        case "repeat": {
          const entry: RepeatUsage = {
            path: node.repeat?.collectionPath ?? "",
            alias: node.repeat?.alias ?? "",
            usages: [],
          };
          repeats.push(entry);
          for (const child of node.children ?? []) {
            walk(
              child,
              tSidebar("repeatContainer", {
                path: entry.path || "?",
                alias: entry.alias || "?",
              }),
              { ...scope, repeat: entry }
            );
          }
          break;
        }
        case "conditional": {
          const entry: ConditionUsage = {
            fieldPath: node.condition?.fieldPath ?? "",
            operator: opLabel(node.condition?.operator ?? "truthy"),
            value: node.condition?.value !== undefined ? String(node.condition.value) : "",
            usages: [],
          };
          conditions.push(entry);
          for (const child of node.children ?? []) {
            walk(
              child,
              tSidebar("ifContainer", {
                path: entry.fieldPath || "?",
                op: entry.operator,
                value: entry.value ? ` ${entry.value}` : "",
              }),
              { ...scope, condition: entry }
            );
          }
          break;
        }
        default:
          break;
      }
    };

    for (const child of ir.document.kind === "section" ? ir.document.children ?? [] : [ir.document]) {
      walk(child, tSidebar("rootScope"));
    }

    const bindings: RefsNode[] = [...bindingsByPath.entries()]
      .sort((a, b) => a[0].localeCompare(b[0]))
      .map(([path, usages]) => ({ kind: "binding", path, usages }) as RefsNode);

    const boundPaths = new Set(bindingsByPath.keys());
    const unused = ir.fields
      .map((f) => f.path)
      .filter((path) => !boundPaths.has(path));

    const dataSources: DataSourceUsage[] = ir.dataSources.map((source) => ({
      id: source.id,
      kind: source.kind,
      description: source.description,
      fields: ir.fields.filter((f) => f.sourceId === source.id).map((f) => f.path),
    }));

    return { bindings, repeats, conditions, dataSources, unused };
  }

  public dispose(): void {
    this.emitter.dispose();
  }
}
