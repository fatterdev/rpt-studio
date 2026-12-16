import * as vscode from "vscode";
import { tSidebar } from "./sidebarCopy";
import type { SidebarKey } from "./sidebarCopy";

type ActionGroup = "design" | "canvas" | "import" | "export" | "forms" | "deploy";

interface ActionNode {
  group: ActionGroup;
  command: string;
  title: string;
  icon: string;
  detail?: string;
}

interface ActionSpec {
  group: ActionGroup;
  command: string;
  title: SidebarKey;
  icon: string;
  detail?: SidebarKey;
}

// Command catalog grouped by workflow stage: design → canvas precision → import → export → deploy.
const NODES: ActionSpec[] = [
  { group: "design", command: "rpt-studio.openDesigner", title: "actionOpenDesigner", icon: "layout", detail: "actionOpenDesignerDetail" },
  { group: "design", command: "rpt-studio.saveReport", title: "actionSaveReport", icon: "save", detail: "actionSaveReportDetail" },
  { group: "design", command: "rpt-studio.revertReport", title: "actionRevertReport", icon: "discard", detail: "actionRevertReportDetail" },
  { group: "design", command: "rpt-studio.previewPaged", title: "actionPreviewPaged", icon: "eye", detail: "actionPreviewPagedDetail" },
  { group: "design", command: "rpt-studio.editSampleData", title: "actionEditSampleData", icon: "json", detail: "actionEditSampleDataDetail" },
  { group: "canvas", command: "rpt-studio.toggleGrid", title: "actionToggleGrid", icon: "layout-panel", detail: "actionToggleGridDetail" },
  { group: "canvas", command: "rpt-studio.cycleUnit", title: "actionCycleUnit", icon: "symbol-ruler", detail: "actionCycleUnitDetail" },
  { group: "import", command: "rpt-studio.importCrystal", title: "actionImportCrystal", icon: "import" },
  { group: "import", command: "rpt-studio.importRdl", title: "actionImportRdl", icon: "import" },
  { group: "import", command: "rpt-studio.importJrxml", title: "actionImportJrxml", icon: "import" },
  { group: "import", command: "rpt-studio.importBirt", title: "actionImportBirt", icon: "import" },
  { group: "import", command: "rpt-studio.importFrx", title: "actionImportFrx", icon: "import" },
  { group: "import", command: "rpt-studio.importMrt", title: "actionImportMrt", icon: "import" },
  { group: "import", command: "rpt-studio.importRepx", title: "actionImportRepx", icon: "import" },
  { group: "import", command: "rpt-studio.batchImport", title: "actionBatchImport", icon: "multiple-windows" },
  { group: "import", command: "rpt-studio.batchConvert", title: "actionBatchConvert", icon: "arrow-swap" },
  { group: "export", command: "rpt-studio.exportAs", title: "actionExportAs", icon: "export", detail: "actionExportAsDetail" },
  { group: "export", command: "rpt-studio.batchExport", title: "actionBatchExport", icon: "multiple-windows" },
  { group: "forms", command: "rpt-studio.convertToRptz", title: "actionConvertToRptz", icon: "archive", detail: "actionConvertToRptzDetail" },
  { group: "forms", command: "rpt-studio.convertToRpts", title: "actionConvertToRpts", icon: "file-code", detail: "actionConvertToRptsDetail" },
  { group: "forms", command: "rpt-studio.normalizeToFiles", title: "actionNormalizeToFiles", icon: "file-media", detail: "actionNormalizeToFilesDetail" },
  { group: "forms", command: "rpt-studio.normalizeToEmbedded", title: "actionNormalizeToEmbedded", icon: "symbol-color", detail: "actionNormalizeToEmbeddedDetail" },
  { group: "deploy", command: "rpt-studio.packageReport", title: "actionPackageReport", icon: "archive" },
  { group: "deploy", command: "rpt-studio.bundleRuntime", title: "actionBundleRuntime", icon: "package" },
  { group: "deploy", command: "rpt-studio.verifyRuntimeBundle", title: "actionVerifyRuntimeBundle", icon: "check" },
  { group: "deploy", command: "rpt-studio.buildAll", title: "actionBuildAll", icon: "multiple-windows" },
];

const GROUP_ICONS: Record<ActionGroup, string> = {
  design: "edit",
  canvas: "layout-panel",
  import: "import",
  export: "export",
  forms: "archive",
  deploy: "package",
};

const GROUP_LABELS: Record<ActionGroup, SidebarKey> = {
  design: "groupDesign",
  canvas: "groupCanvas",
  import: "groupImport",
  export: "groupExport",
  forms: "groupForms",
  deploy: "groupDeploy",
};

export class ActionsTreeProvider implements vscode.TreeDataProvider<ActionNode> {
  readonly onDidChangeTreeData: vscode.Event<ActionNode | undefined | void> | undefined =
    undefined;

  public getTreeItem(node: ActionNode): vscode.TreeItem {
    const item = new vscode.TreeItem(node.title);
    item.iconPath = new vscode.ThemeIcon(node.icon);
    if (node.command) {
      item.command = { command: node.command, title: node.title };
      if (node.detail) {
        item.tooltip = new vscode.MarkdownString(`**${node.title}**\n\n${node.detail}`);
      }
    } else {
      item.collapsibleState = vscode.TreeItemCollapsibleState.Expanded;
    }
    return item;
  }

  public getChildren(element?: ActionNode): ActionNode[] {
    if (!element) {
      const groups: ActionNode[] = [];
      for (const node of NODES) {
        if (!groups.some((g) => g.group === node.group)) {
          groups.push({
            group: node.group,
            command: "",
            title: tSidebar(GROUP_LABELS[node.group]),
            icon: GROUP_ICONS[node.group] ?? "folder",
          });
        }
      }
      return groups;
    }
    return NODES.filter((n) => n.group === element.group).map((node) => ({
      group: node.group,
      command: node.command,
      title: tSidebar(node.title),
      icon: node.icon,
      detail: node.detail ? tSidebar(node.detail) : undefined,
    }));
  }
}
