import * as vscode from "vscode";
import * as fs from "node:fs";
import * as nodePath from "node:path";
import {
  BatchLossCount,
  BatchRunEntry,
  BatchRunKind,
  BatchRunSummary,
  LoadedBatchRun,
  compareRunsByRecency,
  listRunDirs,
  readRunDir,
} from "../batchRun";
import { Locale } from "../i18n";
import { workspaceRoot } from "../irStore";
import { lossCatalogCopy, lossStatusLabel } from "../lossCopy";
import { SidebarKey, sidebarLocale, tSidebar } from "./sidebarCopy";

export type BatchNode =
  | { kind: "run"; loaded: LoadedBatchRun }
  | { kind: "summary"; loaded: LoadedBatchRun }
  | { kind: "group"; group: "losses" | "failed" | "entries"; loaded: LoadedBatchRun }
  | { kind: "loss"; loaded: LoadedBatchRun; loss: BatchLossCount }
  | { kind: "failed"; loaded: LoadedBatchRun; entry: BatchRunEntry }
  | { kind: "entry"; loaded: LoadedBatchRun; entry: BatchRunEntry };

interface CachedRun {
  runMtimeMs: number;
  runSize: number;
  entriesMtimeMs: number;
  entriesSize: number;
  loaded: LoadedBatchRun;
}

function batchDirName(): string {
  return (
    vscode.workspace.getConfiguration("rpt-studio").get<string>("batchDir") ||
    "imports"
  );
}

/** `<workspace>/<batchDir>/runs`, or undefined without a workspace. */
export function batchRunsRoot(): string | undefined {
  const root = workspaceRoot();
  return root ? nodePath.join(root.fsPath, batchDirName(), "runs") : undefined;
}

const KIND_KEY: Record<BatchRunKind, SidebarKey> = {
  import: "batchRunKindImport",
  export: "batchRunKindExport",
  convert: "batchRunKindConvert",
};

function statusKey(status: BatchRunSummary["status"]): SidebarKey {
  switch (status) {
    case "running":
      return "batchRunStatusRunning";
    case "cancelled":
      return "batchRunStatusCancelled";
    case "failed":
      return "batchRunStatusFailed";
    default:
      return "batchRunStatusCompleted";
  }
}

function statusIcon(status: BatchRunSummary["status"]): vscode.ThemeIcon {
  switch (status) {
    case "running":
      return new vscode.ThemeIcon("sync~spin");
    case "cancelled":
      return new vscode.ThemeIcon("circle-slash");
    case "failed":
      return new vscode.ThemeIcon(
        "error",
        new vscode.ThemeColor("problemsErrorIcon.foreground")
      );
    default:
      return new vscode.ThemeIcon("check");
  }
}

function entryStatusKey(entry: BatchRunEntry): SidebarKey {
  if (!entry.ok) {
    return "batchRunEntryFailed";
  }
  if (entry.skipped) {
    return "batchRunEntrySkipped";
  }
  return "batchRunEntrySucceeded";
}

function entryIcon(entry: BatchRunEntry): vscode.ThemeIcon {
  if (!entry.ok) {
    return new vscode.ThemeIcon(
      "error",
      new vscode.ThemeColor("problemsErrorIcon.foreground")
    );
  }
  if (entry.skipped) {
    return new vscode.ThemeIcon("debug-step-over");
  }
  return new vscode.ThemeIcon("check");
}

function entryLabel(entry: BatchRunEntry): string {
  return entry.exporter ? `${entry.source} → ${entry.exporter}` : entry.source;
}

function entryDescription(entry: BatchRunEntry): string {
  const parts = [tSidebar(entryStatusKey(entry))];
  if (typeof entry.lossCount === "number" && entry.lossCount > 0) {
    parts.push(tSidebar("batchRunLossCount", { count: entry.lossCount }));
  }
  if (entry.error) {
    parts.push(entry.error);
  } else if (entry.target) {
    parts.push(entry.target);
  }
  return parts.join(" · ");
}

function lossStatusText(status: string, locale: Locale): string {
  if (status === "open" || status === "outOfScope") {
    return lossStatusLabel(status, locale);
  }
  return status;
}

function fileStamp(file: string): { mtimeMs: number; size: number } {
  try {
    const stat = fs.statSync(file);
    return { mtimeMs: stat.mtimeMs, size: stat.size };
  } catch {
    return { mtimeMs: -1, size: -1 };
  }
}

export class BatchRunsTreeProvider implements vscode.TreeDataProvider<BatchNode> {
  private readonly emitter = new vscode.EventEmitter<BatchNode | undefined | void>();
  readonly onDidChangeTreeData = this.emitter.event;

  private runs: LoadedBatchRun[] = [];
  private cache = new Map<string, CachedRun>();
  private view: vscode.TreeView<BatchNode> | undefined;

  public attach(view: vscode.TreeView<BatchNode>): void {
    this.view = view;
    this.updateView();
  }

  /**
   * Incremental refresh: only run directories whose run.json/entries.jsonl
   * stamp changed are reparsed; unchanged runs come from the cache. The
   * extension debounces watcher events and run.json writes are throttled, so
   * this stays cheap even during a large batch.
   */
  public refresh(): void {
    const runsRoot = batchRunsRoot();
    if (!runsRoot) {
      this.runs = [];
      this.cache.clear();
      this.emitter.fire();
      this.updateView();
      return;
    }
    const nextCache = new Map<string, CachedRun>();
    const loadedRuns: LoadedBatchRun[] = [];
    for (const name of listRunDirs(runsRoot)) {
      const dir = nodePath.join(runsRoot, name);
      const runStamp = fileStamp(nodePath.join(dir, "run.json"));
      const entriesStamp = fileStamp(nodePath.join(dir, "entries.jsonl"));
      const cached = this.cache.get(dir);
      if (
        cached &&
        cached.runMtimeMs === runStamp.mtimeMs &&
        cached.runSize === runStamp.size &&
        cached.entriesMtimeMs === entriesStamp.mtimeMs &&
        cached.entriesSize === entriesStamp.size
      ) {
        nextCache.set(dir, cached);
        loadedRuns.push(cached.loaded);
      } else {
        const loaded = readRunDir(dir);
        nextCache.set(dir, {
          runMtimeMs: runStamp.mtimeMs,
          runSize: runStamp.size,
          entriesMtimeMs: entriesStamp.mtimeMs,
          entriesSize: entriesStamp.size,
          loaded,
        });
        loadedRuns.push(loaded);
      }
    }
    loadedRuns.sort(compareRunsByRecency);
    this.cache = nextCache;
    this.runs = loadedRuns;
    this.emitter.fire();
    this.updateView();
  }

  private updateView(): void {
    if (!this.view) {
      return;
    }
    const hasWorkspace = !!workspaceRoot();
    this.view.message = !hasWorkspace
      ? tSidebar("emptyBatchRunsNoWorkspace")
      : this.runs.length === 0
        ? tSidebar("emptyBatchRuns")
        : undefined;
    // Badge reflects active runs when present, otherwise the latest run — not
    // every historical failure forever.
    const active = this.runs.filter((run) => run.summary.status === "running");
    const relevant = active.length > 0 ? active : this.runs.slice(0, 1);
    const failed = relevant.reduce((sum, run) => sum + run.summary.failed, 0);
    this.view.badge =
      failed > 0
        ? { value: failed, tooltip: tSidebar("batchRunFailedBadge", { count: failed }) }
        : undefined;
  }

  public getTreeItem(node: BatchNode): vscode.TreeItem {
    switch (node.kind) {
      case "run": {
        const { loaded } = node;
        const run = loaded.run;
        const kindLabel = tSidebar(KIND_KEY[run?.kind ?? "import"]);
        const status = loaded.summary.status;
        const item = new vscode.TreeItem(
          `${kindLabel} ${loaded.id}`,
          vscode.TreeItemCollapsibleState.Collapsed
        );
        item.description = `${tSidebar(statusKey(status))} · ${tSidebar("batchRunCountsShort", {
          succeeded: loaded.summary.succeeded,
          skipped: loaded.summary.skipped,
          failed: loaded.summary.failed,
          losses: loaded.summary.losses,
        })}`;
        item.iconPath = statusIcon(status);
        item.contextValue = "batchRun";
        const tooltip: string[] = [`${kindLabel} ${loaded.id}`];
        if (run?.startedAt) {
          tooltip.push(
            tSidebar("batchRunTooltipStarted", { time: run.startedAt })
          );
        }
        if (run?.finishedAt) {
          tooltip.push(
            tSidebar("batchRunTooltipFinished", { time: run.finishedAt })
          );
        }
        tooltip.push(
          tSidebar("batchRunCounts", {
            files: loaded.summary.files,
            succeeded: loaded.summary.succeeded,
            skipped: loaded.summary.skipped,
            failed: loaded.summary.failed,
            losses: loaded.summary.losses,
          })
        );
        if (loaded.warning) {
          tooltip.push(tSidebar("batchRunCorruptWarning"));
        }
        item.tooltip = tooltip.join("\n");
        item.command = {
          command: "rpt-studio.openBatchRun",
          title: tSidebar("batchRunOpenRun"),
          arguments: [node],
        };
        return item;
      }
      case "summary": {
        const { loaded } = node;
        const item = new vscode.TreeItem(
          tSidebar("batchRunSummary"),
          vscode.TreeItemCollapsibleState.None
        );
        item.description = tSidebar("batchRunCounts", {
          files: loaded.summary.files,
          succeeded: loaded.summary.succeeded,
          skipped: loaded.summary.skipped,
          failed: loaded.summary.failed,
          losses: loaded.summary.losses,
        });
        item.iconPath = new vscode.ThemeIcon("list-tree");
        item.command = {
          command: "rpt-studio.openBatchRun",
          title: tSidebar("batchRunOpenRun"),
          arguments: [node],
        };
        return item;
      }
      case "group": {
        const item = new vscode.TreeItem(
          tSidebar(
            node.group === "losses"
              ? "batchRunLosses"
              : node.group === "failed"
                ? "batchRunFailures"
                : "batchRunEntries"
          ),
          node.group === "entries"
            ? vscode.TreeItemCollapsibleState.Collapsed
            : vscode.TreeItemCollapsibleState.Expanded
        );
        const summary = node.loaded.summary;
        item.description =
          node.group === "losses"
            ? `${summary.lossCatalog.length}`
            : node.group === "failed"
              ? `${summary.failedEntries.length}`
              : `${node.loaded.entries.length}`;
        item.iconPath = new vscode.ThemeIcon(
          node.group === "losses"
            ? "warning"
            : node.group === "failed"
              ? "error"
              : "list-flat"
        );
        item.contextValue = `batchGroup-${node.group}`;
        return item;
      }
      case "loss": {
        const locale = sidebarLocale();
        const copy = lossCatalogCopy(node.loss.catalogId, locale);
        const statusText = lossStatusText(node.loss.status, locale);
        const countText = tSidebar("batchRunLossCount", {
          count: node.loss.count,
        });
        const item = new vscode.TreeItem(
          copy.title,
          vscode.TreeItemCollapsibleState.None
        );
        item.description = `${statusText} · ${countText}`;
        item.tooltip = tSidebar("batchRunLossTooltip", {
          title: copy.title,
          explanation: copy.explanation,
          status: statusText,
          count: countText,
          catalogId: node.loss.catalogId,
        });
        item.iconPath = new vscode.ThemeIcon("warning");
        item.command = {
          command: "rpt-studio.openBatchRun",
          title: tSidebar("batchRunOpenRun"),
          arguments: [node],
        };
        return item;
      }
      case "failed":
      case "entry": {
        const entry = node.entry;
        const item = new vscode.TreeItem(
          entryLabel(entry),
          vscode.TreeItemCollapsibleState.None
        );
        item.description = entryDescription(entry);
        item.iconPath = entryIcon(entry);
        const lines = [
          entryLabel(entry),
          `${tSidebar(entryStatusKey(entry))}${entry.target ? ` · ${entry.target}` : ""}`,
        ];
        if (typeof entry.lossCount === "number" && entry.lossCount > 0) {
          lines.push(tSidebar("batchRunLossCount", { count: entry.lossCount }));
        }
        if (entry.error) {
          lines.push(entry.error);
        }
        item.tooltip = lines.join("\n");
        item.contextValue = entry.ok ? "batchEntry" : "batchEntryFailed";
        item.command = {
          command: "rpt-studio.openBatchEntry",
          title: tSidebar("batchRunOpenEntry"),
          arguments: [node],
        };
        return item;
      }
    }
  }

  public getChildren(element?: BatchNode): BatchNode[] {
    if (!element) {
      return this.runs.map((loaded) => ({ kind: "run" as const, loaded }));
    }
    if (element.kind === "run") {
      const { loaded } = element;
      const summary = loaded.summary;
      const children: BatchNode[] = [{ kind: "summary", loaded }];
      if (summary.lossCatalog.length > 0) {
        children.push({ kind: "group", group: "losses", loaded });
      }
      if (summary.failedEntries.length > 0) {
        children.push({ kind: "group", group: "failed", loaded });
      }
      if (loaded.entries.length > 0) {
        children.push({ kind: "group", group: "entries", loaded });
      }
      return children;
    }
    if (element.kind === "group") {
      const { loaded } = element;
      if (element.group === "losses") {
        return loaded.summary.lossCatalog.map((loss) => ({
          kind: "loss" as const,
          loaded,
          loss,
        }));
      }
      if (element.group === "failed") {
        return loaded.summary.failedEntries.map((entry) => ({
          kind: "failed" as const,
          loaded,
          entry,
        }));
      }
      return loaded.entries.map((entry) => ({
        kind: "entry" as const,
        loaded,
        entry,
      }));
    }
    return [];
  }

  public dispose(): void {
    this.emitter.dispose();
  }
}

function loadedFromArg(arg: unknown): LoadedBatchRun | undefined {
  if (!arg || typeof arg !== "object") {
    return undefined;
  }
  const record = arg as { loaded?: LoadedBatchRun; dir?: string };
  if (record.loaded && typeof record.loaded.dir === "string") {
    return record.loaded;
  }
  if (typeof record.dir === "string") {
    return { dir: record.dir } as LoadedBatchRun;
  }
  return undefined;
}

function entryFromArg(arg: unknown): BatchRunEntry | undefined {
  if (!arg || typeof arg !== "object") {
    return undefined;
  }
  const entry = (arg as { entry?: BatchRunEntry }).entry;
  return entry && typeof entry === "object" ? entry : undefined;
}

async function openFileOrFallback(primary: string, fallback: string): Promise<void> {
  try {
    const stat = await vscode.workspace.fs.stat(vscode.Uri.file(primary));
    if ((stat.type & vscode.FileType.File) !== 0) {
      await vscode.commands.executeCommand("vscode.open", vscode.Uri.file(primary));
      return;
    }
  } catch {
    // fall through to the fallback path
  }
  try {
    await vscode.commands.executeCommand("vscode.open", vscode.Uri.file(fallback));
  } catch {
    // the run directory may have been deleted; nothing to open
  }
}

/** `rpt-studio.openBatchRun`: opens the run's run.json (or entries.jsonl). */
export async function openBatchRunCommand(arg?: unknown): Promise<void> {
  const loaded = loadedFromArg(arg);
  if (!loaded) {
    return;
  }
  await openFileOrFallback(
    nodePath.join(loaded.dir, "run.json"),
    nodePath.join(loaded.dir, "entries.jsonl")
  );
}

/**
 * `rpt-studio.openBatchEntry`: opens the entry's target file when it exists,
 * otherwise falls back to the run JSON (directory targets, missing outputs).
 */
export async function openBatchEntryCommand(arg?: unknown): Promise<void> {
  const loaded = loadedFromArg(arg);
  const entry = entryFromArg(arg);
  if (!loaded) {
    return;
  }
  if (entry?.target) {
    const root = workspaceRoot();
    const targetPath = nodePath.isAbsolute(entry.target)
      ? entry.target
      : root
        ? nodePath.join(root.fsPath, entry.target)
        : entry.target;
    try {
      const stat = await vscode.workspace.fs.stat(vscode.Uri.file(targetPath));
      if ((stat.type & vscode.FileType.File) !== 0) {
        await vscode.commands.executeCommand(
          "vscode.open",
          vscode.Uri.file(targetPath)
        );
        return;
      }
    } catch {
      // missing target: fall back to the run JSON
    }
  }
  await openBatchRunCommand(arg);
}
