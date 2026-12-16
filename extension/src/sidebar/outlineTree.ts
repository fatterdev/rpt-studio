import * as vscode from "vscode";
import { IrNode, ProjectIR, ROOT_NODE_ID } from "../ir";
import { tSidebar } from "./sidebarCopy";

export interface OutlineNode {
  id: string;
  kind: IrNode["kind"];
  label: string;
  /** The author-written label, if any (rename action default). */
  customLabel?: string;
  detail?: string;
  parentId: string | null;
  contextValue: string;
  /** Containers expand; leaves are terminal. */
  container: boolean;
  /** The Page pseudo-node is expanded on load; other containers start folded. */
  root: boolean;
}

interface OutlineTree {
  roots: OutlineNode[];
  children: Map<string, OutlineNode[]>;
  byId: Map<string, OutlineNode>;
  parentById: Map<string, string | null>;
}

// Native structure tree (replaces the old in-canvas outline): sections, repeats
// and conditionals nest their children, click selects the block in the canvas.
// v2: labels come from the node (`label` first, kind-specific fallback) and
// inert roles are shown as provenance in the label/tooltip (rpts-v2 §6).
//
// D017 / WP30: this is a real hierarchy — `getParent` walks the actual parent
// chain (not the old flat-tree `undefined` contract), so `reveal` expands the
// ancestors of a selected block. The context actions (rename, duplicate,
// delete, wrap in repeat, bind field) ride on `contextValue`.
export class OutlineTreeProvider implements vscode.TreeDataProvider<OutlineNode> {
  private readonly emitter = new vscode.EventEmitter<OutlineNode | undefined | void>();
  readonly onDidChangeTreeData = this.emitter.event;

  private tree: OutlineTree = emptyTree();
  private view: vscode.TreeView<OutlineNode> | undefined;

  public attach(view: vscode.TreeView<OutlineNode>): void {
    this.view = view;
  }

  public refresh(ir: ProjectIR | undefined): void {
    this.tree = ir ? buildOutline(ir) : emptyTree();
    this.emitter.fire();
    if (!this.view) {
      return;
    }
    this.view.message = ir ? undefined : tSidebar("emptyOutline");
  }

  public select(id: string | null): void {
    if (!this.view || !id) {
      return;
    }
    const node = this.tree.byId.get(id);
    if (node) {
      void this.view.reveal(node, { select: true, focus: false, expand: true });
    }
  }

  public getTreeItem(node: OutlineNode): vscode.TreeItem {
    const state = !node.container
      ? vscode.TreeItemCollapsibleState.None
      : node.root
        ? vscode.TreeItemCollapsibleState.Expanded
        : vscode.TreeItemCollapsibleState.Collapsed;
    const item = new vscode.TreeItem(node.label, state);
    // Stable identity across refreshes: VS Code keeps expansion/selection.
    item.id = node.id;
    item.iconPath = new vscode.ThemeIcon(iconForKind(node));
    item.command = {
      command: "rpt-studio.selectBlock",
      title: tSidebar("selectInCanvas"),
      arguments: [node.id],
    };
    item.contextValue = node.contextValue;
    item.tooltip = node.detail ?? `${node.kind} · ${node.id}`;
    return item;
  }

  public getChildren(element?: OutlineNode): OutlineNode[] {
    if (!element) {
      return this.tree.roots;
    }
    return this.tree.children.get(element.id) ?? [];
  }

  // `TreeView.reveal` walks `getParent` up to the root; a real hierarchy answers
  // the actual parent (the Page pseudo-node is the top-level parent).
  public getParent(node: OutlineNode): OutlineNode | undefined {
    const parentId = this.tree.parentById.get(node.id);
    return parentId ? this.tree.byId.get(parentId) : undefined;
  }

  public dispose(): void {
    this.emitter.dispose();
  }
}

function emptyTree(): OutlineTree {
  return {
    roots: [],
    children: new Map(),
    byId: new Map(),
    parentById: new Map(),
  };
}

function iconForKind(node: OutlineNode): string {
  switch (node.kind) {
    case "section":
      return "layout";
    case "text":
      return "text-size";
    case "field":
      return "tag";
    case "repeat":
      return "repeat";
    case "conditional":
      return "filter";
    case "image":
      return "file-media";
    case "table":
      return "table";
    case "checkbox":
      return "checkbox";
    case "barcode":
      return "symbol-keyword";
    case "crosstab":
      return "table";
    case "chart":
      return "graph-line";
    case "gauge":
      return "dashboard";
    case "sparkline":
      return "pulse";
    case "map":
      return "globe";
  }
}

function buildOutline(ir: ProjectIR): OutlineTree {
  const roots: OutlineNode[] = [];
  const children = new Map<string, OutlineNode[]>();
  const byId = new Map<string, OutlineNode>();
  const parentById = new Map<string, string | null>();

  const opLabel = (op: string): string =>
    op === "equals"
      ? "=="
      : op === "notEquals"
        ? "!="
        : op === "falsy"
          ? tSidebar("opFalsy")
          : tSidebar("opTruthy");

  const add = (node: OutlineNode, parentId: string | null): void => {
    byId.set(node.id, node);
    parentById.set(node.id, parentId);
    if (parentId === null) {
      roots.push(node);
    } else {
      const list = children.get(parentId) ?? [];
      list.push(node);
      children.set(parentId, list);
    }
  };

  const walk = (node: IrNode, parentId: string): OutlineNode => {
    const detail = [
      node.kind,
      node.id,
      node.role ? tSidebar("rolePrefix", { role: node.role }) : undefined,
      node.notes ? tSidebar("notesPrefix", { notes: truncate(node.notes, 60) }) : undefined,
    ]
      .filter(Boolean)
      .join(" · ");
    const childNodes = node.children ?? [];
    const container = childNodes.length > 0;
    const contextValue =
      node.kind === "field" || node.kind === "checkbox" || node.kind === "barcode"
        ? "outlineItem outlineBinding"
        : "outlineItem";
    let outline: OutlineNode;
    switch (node.kind) {
      case "section": {
        const role = node.role ? ` [${node.role}]` : "";
        outline = {
          id: node.id,
          kind: node.kind,
          label: node.label ?? `${tSidebar("kindSection")}${role}`,
          detail,
          parentId,
          contextValue,
          container,
          root: false,
        };
        break;
      }
      case "text":
        outline = {
          id: node.id,
          kind: node.kind,
          label:
            node.label ??
            tSidebar("textLabel", {
              text: node.text ? `"${truncate(node.text, 40)}"` : tSidebar("emptyText"),
            }),
          detail,
          parentId,
          contextValue,
          container: false,
          root: false,
        };
        break;
      case "field": {
        const path =
          node.data?.fieldPath || (node.totalId ? `total:${node.totalId}` : tSidebar("unsetPath"));
        outline = {
          id: node.id,
          kind: node.kind,
          label: node.label ?? tSidebar("fieldLabel", { path }),
          detail,
          parentId,
          contextValue,
          container: false,
          root: false,
        };
        break;
      }
      case "checkbox": {
        const path = node.data?.fieldPath || tSidebar("unsetPath");
        outline = {
          id: node.id,
          kind: node.kind,
          label: node.label ?? tSidebar("checkboxLabel", { path }),
          detail,
          parentId,
          contextValue,
          container: false,
          root: false,
        };
        break;
      }
      case "barcode": {
        const path = node.data?.fieldPath || tSidebar("unsetPath");
        outline = {
          id: node.id,
          kind: node.kind,
          label:
            node.label ??
            tSidebar("barcodeLabel", { symbology: node.barcode?.symbology ?? "?", path }),
          detail,
          parentId,
          contextValue,
          container: false,
          root: false,
        };
        break;
      }
      case "image": {
        const source = node.image?.source;
        const form = source
          ? source.startsWith("data:")
            ? tSidebar("embeddedDataUri")
            : source
          : tSidebar("noData");
        outline = {
          id: node.id,
          kind: node.kind,
          label: node.label ?? tSidebar("imageLabel", { source: truncate(form, 48) }),
          detail,
          parentId,
          contextValue,
          container: false,
          root: false,
        };
        break;
      }
      case "crosstab":
        outline = {
          id: node.id,
          kind: node.kind,
          label:
            node.label ??
            tSidebar("crosstabLabel", {
              agg: node.crosstab?.agg ?? "?",
              rows: node.crosstab?.rowKeyPath || "?",
              cols: node.crosstab?.colKeyPath || "?",
            }),
          detail,
          parentId,
          contextValue,
          container: false,
          root: false,
        };
        break;
      case "chart":
        outline = {
          id: node.id,
          kind: node.kind,
          label:
            node.label ??
            tSidebar("chartLabel", {
              kind: node.chart?.kind ?? "?",
              category: node.chart?.categoryPath || "?",
            }),
          detail,
          parentId,
          contextValue,
          container: false,
          root: false,
        };
        break;
      case "table":
        outline = {
          id: node.id,
          kind: node.kind,
          label: node.label ?? tSidebar("kindTable"),
          detail,
          parentId,
          contextValue,
          container: false,
          root: false,
        };
        break;
      case "repeat":
        outline = {
          id: node.id,
          kind: node.kind,
          label:
            node.label ??
            tSidebar("repeatLabel", {
              collection: node.repeat?.collectionPath || "?",
              alias: node.repeat?.alias || "?",
            }),
          detail,
          parentId,
          contextValue,
          container,
          root: false,
        };
        break;
      case "conditional": {
        const condition = node.condition;
        const op = condition?.operator ?? "truthy";
        const value =
          condition?.value !== undefined && op !== "truthy" && op !== "falsy"
            ? ` ${condition.value}`
            : "";
        outline = {
          id: node.id,
          kind: node.kind,
          label:
            node.label ??
            tSidebar("conditionalLabel", {
              path: condition?.fieldPath || "?",
              op: opLabel(op),
              value,
            }),
          detail,
          parentId,
          contextValue,
          container,
          root: false,
        };
        break;
      }
      default:
        // The CE3 visual kinds (gauge/sparkline/map) and any additive kind:
        // the outline shows the node's own label (never invented content).
        outline = {
          id: node.id,
          kind: node.kind,
          label: node.label ?? node.kind,
          detail,
          parentId,
          contextValue,
          container,
          root: false,
        };
        break;
    }
    outline.customLabel = node.label;
    add(outline, parentId);
    if (container) {
      for (const child of childNodes) {
        walk(child, node.id);
      }
    }
    return outline;
  };

  // Page pseudo-node first: the page model is part of the structure and
  // selecting it opens the Page group in Props.
  const page: OutlineNode = {
    id: ROOT_NODE_ID,
    kind: "section",
    label: tSidebar("pageLabel"),
    detail: "pageSetup · root",
    parentId: null,
    contextValue: "outlinePage",
    container: true,
    root: true,
  };
  add(page, null);
  for (const child of ir.document.kind === "section" ? ir.document.children ?? [] : [ir.document]) {
    walk(child, page.id);
  }

  return { roots, children, byId, parentById };
}

function truncate(text: string, max = 40): string {
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}
