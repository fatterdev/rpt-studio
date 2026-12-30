import * as vscode from "vscode";
import { ProjectIR, walkNodes } from "../ir";
import { displayPath, formShort } from "../userCopy";
import { workspaceRoot } from "../irStore";
import { tSidebar } from "./sidebarCopy";
import { countNodes, ReportsetEntry, scanReportsets } from "./workspaceScan";
import { workingReportset } from "./workingSet";

// Workspace reportsets: the three canonical forms (file/container/sealed) and
// the read-only legacy layout. The working one is tagged; ambiguity and form
// errors are loud (warning icon + the open command refuses).
export class ReportsetsTreeProvider implements vscode.TreeDataProvider<ReportsetEntry> {
  private readonly emitter = new vscode.EventEmitter<ReportsetEntry | undefined | void>();
  readonly onDidChangeTreeData = this.emitter.event;

  private entries: ReportsetEntry[] = [];
  private workingUri: vscode.Uri | undefined;

  constructor(
    private readonly context: vscode.ExtensionContext,
    private readonly onRefreshed?: (entryCount: number) => void
  ) {}

  public async refresh(): Promise<void> {
    this.entries = await scanReportsets();
    this.workingUri = await workingReportset(this.context);
    this.emitter.fire();
    this.onRefreshed?.(this.entries.length);
  }

  public getTreeItem(entry: ReportsetEntry): vscode.TreeItem {
    const canonical = entry.sealed ?? entry.manifest;
    const isWorking =
      !!canonical && !!this.workingUri && canonical.toString() === this.workingUri.toString();
    const sections = entry.ir ? countNodes(entry.ir) : 0;
    const item = new vscode.TreeItem(entry.id);
    const form = entry.ambiguous
      ? tSidebar("formAmbiguous")
      : entry.error
        ? tSidebar("formError")
        : formShort(entry.form);
    const nodes =
      sections === 1
        ? tSidebar("nodeOne", { count: sections })
        : tSidebar("nodeMany", { count: sections });
    item.description = isWorking
      ? tSidebar("reportsetCurrent", { form, nodes })
      : tSidebar("reportsetPlain", { form, nodes });
    item.iconPath = entry.ambiguous || entry.error
      ? new vscode.ThemeIcon(
          "warning",
          new vscode.ThemeColor("problemsWarningIcon.foreground")
        )
      : new vscode.ThemeIcon(
          entry.form === "sealed"
            ? "archive"
            : entry.form === "container"
              ? "folder"
              : entry.form === "legacy"
                ? "history"
                : "file-code"
        );
    item.contextValue = entry.ambiguous
      ? "reportsetAmbiguous"
      : isWorking
        ? "reportsetWorking"
        : "reportset";
    item.command = {
      command: "rpt-studio.openReportset",
      title: tSidebar("openReportset"),
      arguments: [entry],
    };
    const tooltip = new vscode.MarkdownString();
    tooltip.appendMarkdown(
      `**${entry.ir?.meta.name ?? entry.id}**${entry.isWorkspaceRoot ? tSidebar("workspaceRootSuffix") : ""}\n\n`
    );
    const rootPath = workspaceRoot()?.fsPath;
    if (entry.ambiguous) {
      tooltip.appendMarkdown(
        tSidebar("ambiguousTooltip", {
          a: displayPath(entry.ambiguous.rpts.fsPath, rootPath),
          b: displayPath(entry.ambiguous.sealed.fsPath, rootPath),
        }) + "\n\n"
      );
    }
    if (entry.error) {
      tooltip.appendMarkdown(tSidebar("errorTooltip", { error: entry.error }) + "\n\n");
    }
    const dataNodes = entry.ir
      ? countWhere(entry.ir, (node) => node.data !== undefined || node.totalId !== undefined)
      : 0;
    const repeatNodes = entry.ir ? countWhere(entry.ir, (node) => node.repeat !== undefined) : 0;
    tooltip.appendMarkdown(
      tSidebar("statsLine", {
        data:
          dataNodes === 1
            ? tSidebar("dataNodeOne", { count: dataNodes })
            : tSidebar("dataNodeMany", { count: dataNodes }),
        repeats:
          repeatNodes === 1
            ? tSidebar("repeatNodeOne", { count: repeatNodes })
            : tSidebar("repeatNodeMany", { count: repeatNodes }),
      }) + "\n\n"
    );
    tooltip.appendMarkdown(
      `\`${displayPath(entry.sealed?.fsPath ?? entry.manifest?.fsPath ?? entry.root.fsPath, rootPath)}\``
    );
    item.tooltip = tooltip;
    return item;
  }

  public getChildren(): ReportsetEntry[] {
    return this.entries;
  }

  public dispose(): void {
    this.emitter.dispose();
  }
}

function countWhere(ir: ProjectIR, predicate: (node: import("../ir").IrNode) => boolean): number {
  let count = 0;
  walkNodes(ir, (node) => {
    if (predicate(node)) {
      count += 1;
    }
  });
  return count;
}
