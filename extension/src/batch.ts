import * as vscode from "vscode";
import * as nodePath from "node:path";
import type { ExportOptions, Exporter, ExportedFile } from "./exporters";
import { listExporters } from "./exporters";
import {
  IR_FILENAME,
  canonicalIrText,
  fileExists,
  loadIrFrom,
  workspaceRoot,
} from "./irStore";
import { importFileFilters, listImporters, routeByExtension, routeByProbe } from "./importers";
import { tHost } from "./hostCopy";
import { showError } from "./hostErrors";
import { DesignerPanel } from "./designerPanel";
import { displayPath } from "./userCopy";
import { ensureBatchProject } from "./project/host";
import type { ImportResult, Importer } from "./importers/types";
import type { IrLossDecision, ProjectIR } from "./ir";
import { reapplyLossDecisions } from "./lossLedger";
import { writeLossLedgerTo } from "./lossLedgerFile";
import { redactForLog } from "./redaction";
import { logEvent } from "./hostLog";
import {
  BatchImportWorker,
  BatchWorkerAbortedError,
  BatchWorkerUnavailableError,
  isBatchWorkerSupported,
  isWorkerImporterId,
  resolveBatchTimeoutMs,
} from "./batchWorker";
import {
  ReportsetRef,
  batchExportRootPath,
  canonicalConflict,
  classifyReportsetUris,
  loadReportset,
  reportsetPath,
} from "./reportset";
import {
  BatchLossCount,
  BatchResumeState,
  BatchRun,
  BatchRunAccumulator,
  BatchRunEntry,
  BatchRunKind,
  BatchRunStatus,
  LoadedBatchRun,
  appendEntryFileAsync,
  assignOutputStems,
  collectImportFilesTree,
  createRunDirSync,
  emptyRunCounts,
  finalRunStatus,
  legacyBatchReport,
  listRuns,
  lossBreakdown,
  planSourceResume,
  resumeSkipList,
  summarizeRun,
  writeRunJsonFileAsync,
} from "./batchRun";

export type BatchEntry = BatchRunEntry;

export interface BatchReport {
  startedAt: string;
  finishedAt: string;
  cancelled?: boolean;
  entries: BatchEntry[];
}

type OverwritePolicy = "overwriteAll" | "skipAll" | "ask";

interface OverwriteState {
  policy?: OverwritePolicy;
}

interface BatchProject {
  label: string;
  pathLabel: string;
  ref: ReportsetRef;
  exportRoot: vscode.Uri;
}

interface ActiveRun {
  run: BatchRun;
  dir: string;
  entries: BatchRunEntry[];
  accumulator: BatchRunAccumulator;
  lastRunJsonWriteAt: number;
}

const RUN_JSON_THROTTLE_MS = 500;
const RUN_JSON_EVERY_ENTRIES = 25;

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function basename(uri: vscode.Uri): string {
  return uri.path.split("/").pop() ?? "file";
}

function batchDirName(): string {
  return vscode.workspace.getConfiguration("rpt-studio").get<string>("batchDir") || "imports";
}

function batchTimeoutMs(): number {
  let configured: unknown;
  try {
    configured = vscode.workspace
      .getConfiguration("rpt-studio")
      .get<number>("batchTimeoutMs");
  } catch {
    configured = undefined;
  }
  return resolveBatchTimeoutMs(configured, process.env);
}

function exportOptions(): ExportOptions {
  return {
    razorNamespace: vscode.workspace.getConfiguration("rpt-studio").get<string>("razorModelNamespace"),
  };
}

function countLosses(result: ImportResult): number {
  // WP2: the ledger is the single source of loss information.
  return result.ir.losses?.length ?? 0;
}

function yieldToEventLoop(): Promise<void> {
  // Cooperative yield between items so VS Code can paint progress and deliver
  // the Cancel click. Batch imports also run their synchronous wasm in a
  // worker thread (batchWorker.ts) with a per-file timeout.
  return new Promise((resolve) => setImmediate(resolve));
}

function refreshBatchRuns(): void {
  void vscode.commands.executeCommand("rpt-studio.refreshBatchRuns").then(
    () => undefined,
    () => undefined
  );
}

export async function importOne(
  importer: Importer,
  bytes: Uint8Array,
  sourceName: string
): Promise<ImportResult> {
  const probe = await importer.probe(bytes);
  if (!probe.isReport) {
    throw new Error(
      tHost("importNotRecognized", {
        importer: importer.name,
        reason: probe.reason ?? tHost("importUnrecognizedInput"),
      })
    );
  }
  return importer.import(bytes, sourceName);
}

/**
 * Batch-only import executor: runs probe/import in the vendored-wasm worker
 * thread with a per-file timeout and falls back to the in-process importer
 * when the worker cannot be used (packaging path issue, tests/mocks, or an
 * unavailable worker thread). Single-item `importOne` stays unchanged.
 */
class BatchImportExecutor {
  private worker: BatchImportWorker | undefined;
  private workerDisabled = false;
  private disposed = false;

  constructor(
    private readonly extensionPath: string,
    private readonly timeoutMs: number
  ) {}

  private workerInstance(): BatchImportWorker | undefined {
    if (this.disposed || this.workerDisabled) {
      return undefined;
    }
    if (!this.worker) {
      if (!isBatchWorkerSupported(this.extensionPath)) {
        this.workerDisabled = true;
        return undefined;
      }
      this.worker = new BatchImportWorker({ extensionPath: this.extensionPath });
    }
    return this.worker;
  }

  private disableWorker(): void {
    this.workerDisabled = true;
    const worker = this.worker;
    this.worker = undefined;
    worker?.dispose();
  }

  /** Terminates the active worker thread immediately (cancel). */
  public abort(): void {
    this.worker?.abortPending();
  }

  /** Terminates the worker thread at run finish. */
  public dispose(): void {
    if (this.disposed) {
      return;
    }
    this.disposed = true;
    const worker = this.worker;
    this.worker = undefined;
    worker?.dispose();
  }

  public async runImport(
    importer: Importer,
    bytes: Uint8Array,
    sourceName: string
  ): Promise<ImportResult> {
    const worker = this.workerInstance();
    if (!worker) {
      return importOne(importer, bytes, sourceName);
    }
    try {
      const response = await worker.importFile({
        importerId: importer.id,
        bytes,
        sourceName,
        timeoutMs: this.timeoutMs,
      });
      if (response.ok && typeof response.resultJson === "string") {
        return JSON.parse(response.resultJson) as ImportResult;
      }
      if (response.kind === "not-report") {
        // The worker wasm rejected the input (or the importer is a test
        // double): mirror the in-process probe error without running the
        // import itself off-thread.
        return importOne(importer, bytes, sourceName);
      }
      if (response.kind === "init-error") {
        this.disableWorker();
        return importOne(importer, bytes, sourceName);
      }
      throw new Error(response.error || "import failed in the batch worker");
    } catch (err) {
      if (err instanceof BatchWorkerUnavailableError) {
        this.disableWorker();
        return importOne(importer, bytes, sourceName);
      }
      throw err;
    }
  }

  public async probeImporters(
    importers: Importer[],
    bytes: Uint8Array
  ): Promise<{ handled: boolean; importer?: Importer }> {
    if (importers.some((importer) => !isWorkerImporterId(importer.id))) {
      return { handled: false };
    }
    const worker = this.workerInstance();
    if (!worker) {
      return { handled: false };
    }
    try {
      const response = await worker.probeImporters({
        importerIds: importers.map((importer) => importer.id),
        bytes,
        timeoutMs: this.timeoutMs,
      });
      if (response.ok && response.importerId) {
        return {
          handled: true,
          importer: importers.find((importer) => importer.id === response.importerId),
        };
      }
      if (response.kind === "not-found" || response.kind === "not-report") {
        return { handled: true };
      }
      if (response.kind === "init-error") {
        this.disableWorker();
        return { handled: false };
      }
      if (response.kind === "error") {
        throw new Error(response.error || "probe failed in the batch worker");
      }
      return { handled: false };
    } catch (err) {
      if (err instanceof BatchWorkerUnavailableError) {
        this.disableWorker();
        return { handled: false };
      }
      throw err;
    }
  }
}

async function writeExportedFiles(outDir: vscode.Uri, files: ExportedFile[]): Promise<void> {
  await vscode.workspace.fs.createDirectory(outDir);
  for (const file of files) {
    if (!file.path || file.path.includes("..") || file.path.startsWith("/") || file.path.includes("\\")) {
      throw new Error(tHost("exportUnsafePath", { path: file.path }));
    }
    await vscode.workspace.fs.writeFile(
      vscode.Uri.joinPath(outDir, file.path),
      Buffer.from(file.content, "utf8")
    );
  }
}

export async function exportOne(
  ir: ProjectIR,
  exporter: Exporter,
  outDir: vscode.Uri,
  options: ExportOptions
): Promise<ExportedFile[]> {
  const result = exporter.export(ir, options);
  if (!result.ok) {
    // D018 / CE5: an unsupported construct fails the export; no file is
    // written and the structured errors ride the thrown message.
    const details = result.errors
      .map((error) => `${error.code}: ${error.message}`)
      .join("; ");
    throw new Error(details || tHost("exportFailed", { message: "export failed" }));
  }
  await writeExportedFiles(outDir, result.files);
  return result.files;
}

async function pickOverwritePolicy(label: string): Promise<OverwritePolicy | undefined> {
  const choice = await vscode.window.showWarningMessage(
    tHost("batchOverwritePolicyPrompt", { label }),
    { modal: true },
    tHost("batchOverwriteAll"),
    tHost("batchSkipAll"),
    tHost("batchAskEach")
  );
  if (choice === tHost("batchOverwriteAll")) {
    return "overwriteAll";
  }
  if (choice === tHost("batchSkipAll")) {
    return "skipAll";
  }
  if (choice === tHost("batchAskEach")) {
    return "ask";
  }
  return undefined;
}

async function applyPolicy(
  label: string,
  exists: boolean,
  state: OverwriteState
): Promise<"write" | "skip" | "abort"> {
  if (!exists || state.policy === "overwriteAll") {
    return "write";
  }
  if (state.policy === undefined) {
    state.policy = await pickOverwritePolicy(label);
    if (state.policy === undefined) {
      return "abort";
    }
  }
  if (state.policy === "skipAll") {
    return "skip";
  }
  const perItem = await vscode.window.showWarningMessage(
    tHost("batchOverwritePrompt", { label }),
    { modal: true },
    tHost("actionOverwrite"),
    tHost("actionSkip")
  );
  return perItem === tHost("actionOverwrite") ? "write" : "skip";
}

async function writeBatchReport(
  dir: vscode.Uri,
  name: string,
  report: BatchReport
): Promise<vscode.Uri> {
  await vscode.workspace.fs.createDirectory(dir);
  const file = vscode.Uri.joinPath(dir, name);
  await vscode.workspace.fs.writeFile(
    file,
    Buffer.from(JSON.stringify(report, null, 2) + "\n", "utf8")
  );
  return file;
}

async function showBatchSummary(
  reportFile: vscode.Uri,
  active: ActiveRun,
  action: string
): Promise<void> {
  const summary = summarizeRun(active.run, active.entries);
  const cancelledSuffix =
    active.run.status === "cancelled" ? tHost("batchCancelledSuffix") : "";
  const selection = await vscode.window.showInformationMessage(
    tHost("batchSummary", {
      action,
      cancelled: cancelledSuffix,
      files: summary.files,
      succeeded: summary.succeeded,
      skipped: summary.skipped,
      failed: summary.failed,
      losses: summary.losses,
    }),
    tHost("batchOpenReport")
  );
  if (selection === tHost("batchOpenReport")) {
    await vscode.window.showTextDocument(reportFile);
  }
}

async function requireWorkspaceRoot(): Promise<vscode.Uri | undefined> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
  }
  return root;
}

async function pickExporters(extensionUri: vscode.Uri): Promise<Exporter[] | undefined> {
  const picked = await vscode.window.showQuickPick(
    listExporters(extensionUri).map((e) => ({ label: e.name, description: e.id, exporter: e })),
    { canPickMany: true, placeHolder: tHost("batchChooseTargets") }
  );
  return picked?.map((p) => p.exporter);
}

async function readSource(file: vscode.Uri): Promise<{ bytes: Uint8Array; sourceName: string }> {
  const bytes = new Uint8Array(await vscode.workspace.fs.readFile(file));
  return { bytes, sourceName: basename(file) };
}

async function routeImporter(
  importers: Importer[],
  bytes: Uint8Array,
  sourceName: string,
  executor?: BatchImportExecutor
): Promise<Importer | undefined> {
  const byExtension = await routeByExtension(importers, sourceName);
  if (byExtension) {
    return byExtension;
  }
  if (executor) {
    const probed = await executor.probeImporters(importers, bytes);
    if (probed.handled) {
      return probed.importer;
    }
  }
  return routeByProbe(importers, bytes);
}

// ── first-class batch run persistence (W3) ──────────────────────────────────

async function startRun(
  batchDir: vscode.Uri,
  kind: BatchRunKind,
  planned: number
): Promise<ActiveRun> {
  const runsRoot = nodePath.join(batchDir.fsPath, "runs");
  const { id: runId, dir } = createRunDirSync(runsRoot, kind);
  const run: BatchRun = {
    schemaVersion: 1,
    id: runId,
    kind,
    status: "running",
    startedAt: new Date().toISOString(),
    planned,
    counts: emptyRunCounts(),
  };
  const active: ActiveRun = {
    run,
    dir,
    entries: [],
    accumulator: new BatchRunAccumulator(),
    lastRunJsonWriteAt: 0,
  };
  await writeRunJson(active);
  refreshBatchRuns();
  return active;
}

async function writeRunJson(active: ActiveRun): Promise<void> {
  active.run = { ...active.run, counts: active.accumulator.counts() };
  await writeRunJsonFileAsync(active.dir, active.run);
  active.lastRunJsonWriteAt = Date.now();
}

async function recordEntry(active: ActiveRun, entry: BatchRunEntry): Promise<void> {
  await appendEntryFileAsync(active.dir, entry);
  active.entries.push(entry);
  active.accumulator.add(entry);
  const now = Date.now();
  // run.json is written at start/end and throttled in between; entries.jsonl
  // is the incremental source of truth, so a crash never loses progress.
  if (
    now - active.lastRunJsonWriteAt >= RUN_JSON_THROTTLE_MS ||
    active.entries.length % RUN_JSON_EVERY_ENTRIES === 0
  ) {
    await writeRunJson(active);
  }
}

async function finalizeBatchRun(
  active: ActiveRun,
  failure: unknown,
  cancelled: boolean,
  reportDir: vscode.Uri,
  reportName: string,
  actionLabel: string
): Promise<void> {
  const status: BatchRunStatus =
    failure !== undefined
      ? "failed"
      : finalRunStatus(cancelled, active.accumulator.counts());
  active.run = {
    ...active.run,
    status,
    ...(status === "cancelled" ? { cancelled: true } : {}),
    finishedAt: new Date().toISOString(),
    counts: active.accumulator.counts(),
  };
  try {
    await writeRunJsonFileAsync(active.dir, active.run);
  } catch (err) {
    console.warn(
      redactForLog(`rpt-studio: cannot write batch run status: ${errorMessage(err)}`)
    );
  }
  const report = legacyBatchReport(active.run, active.entries);
  let reportFile: vscode.Uri | undefined;
  try {
    reportFile = await writeBatchReport(reportDir, reportName, report);
  } catch (err) {
    console.warn(
      redactForLog(`rpt-studio: cannot write batch report: ${errorMessage(err)}`)
    );
  }
  refreshBatchRuns();
  if (failure !== undefined) {
    logEvent("warn", "export.failed", () => ({
      exporter: "batch",
      error: errorMessage(failure),
      batch: true,
    }));
    void showError("errorPrefixed", { message: errorMessage(failure) });
    return;
  }
  if (reportFile) {
    await showBatchSummary(reportFile, active, actionLabel);
  }
}

async function offerResume(
  batchDir: vscode.Uri,
  kind: BatchRunKind,
  actionLabel: string
): Promise<{ cancelled: boolean; skip?: BatchResumeState }> {
  let runs: LoadedBatchRun[] = [];
  try {
    runs = listRuns(nodePath.join(batchDir.fsPath, "runs"));
  } catch {
    runs = [];
  }
  const latest = runs.find((loaded) => loaded.run?.kind === kind);
  if (!latest?.run) {
    return { cancelled: false };
  }
  if (latest.warning) {
    console.warn(
      redactForLog(
        `rpt-studio: batch run ${latest.id} has an unreadable run.json; resuming from entries.jsonl`
      )
    );
  }
  if (latest.run.status === "completed" && latest.summary.failed === 0) {
    return { cancelled: false };
  }
  const skip = resumeSkipList(latest.entries);
  if (skip.sources.length === 0 && skip.entries.length === 0) {
    return { cancelled: false };
  }
  const count = skip.sources.length || skip.entries.length;
  const picked = await vscode.window.showQuickPick(
    [
      {
        label: tHost("batchResumeAction"),
        description: tHost("batchResumeOffer", { action: actionLabel, count }),
        resume: true,
      },
      { label: tHost("batchStartNewAction"), resume: false },
    ],
    { placeHolder: tHost("batchResumePlaceholder") }
  );
  if (!picked) {
    return { cancelled: true };
  }
  return picked.resume ? { cancelled: false, skip } : { cancelled: false };
}

function sourceRelativePath(file: vscode.Uri): string {
  const relative = vscode.workspace.asRelativePath(file, false);
  return relative.split("\\").join("/");
}

function countBasenames(files: vscode.Uri[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const file of files) {
    const key = basename(file).toLowerCase();
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return counts;
}

function legacyBasenameIsUnique(
  counts: Map<string, number>,
  sourceName: string
): boolean {
  return (counts.get(sourceName.toLowerCase()) ?? 1) === 1;
}

async function loadExistingProjectIr(
  projectDir: vscode.Uri,
  stem: string
): Promise<ProjectIR | undefined> {
  return (
    (await loadIrFrom(vscode.Uri.joinPath(projectDir, `${stem}.rpts`))) ??
    (await loadIrFrom(vscode.Uri.joinPath(projectDir, IR_FILENAME)))
  );
}

function dedupeUris(uris: vscode.Uri[]): vscode.Uri[] {
  const seen = new Set<string>();
  const result: vscode.Uri[] = [];
  for (const uri of uris) {
    const key = uri.toString();
    if (!seen.has(key)) {
      seen.add(key);
      result.push(uri);
    }
  }
  return result;
}

async function readDirectory(dir: vscode.Uri): Promise<[string, vscode.FileType][]> {
  try {
    return await vscode.workspace.fs.readDirectory(dir);
  } catch {
    return [];
  }
}

export async function collectImportFiles(folder: vscode.Uri): Promise<vscode.Uri[]> {
  const allowed = new Set(
    Object.values(importFileFilters())
      .flat()
      .map((ext) => ext.toLowerCase())
  );
  return collectImportFilesTree(
    folder,
    async (dir) =>
      (await readDirectory(dir)).map(([name, type]) => ({
        name,
        type,
        path: vscode.Uri.joinPath(dir, name),
      })),
    allowed
  );
}

type SourcePickerItem = vscode.QuickPickItem & { mode: "files" | "folder" };

/**
 * Source picker for batch import/convert: explicit "Select files…" keeps the
 * multi-file dialog, "Select folder…" recursively collects supported legacy
 * reports (filtered by the importer extensions, sorted deterministically).
 */
async function pickBatchSources(title: string): Promise<vscode.Uri[] | undefined> {
  const choice = await vscode.window.showQuickPick<SourcePickerItem>(
    [
      {
        label: tHost("batchSelectFiles"),
        description: tHost("batchSelectFilesDescription"),
        mode: "files",
      },
      {
        label: tHost("batchSelectFolder"),
        description: tHost("batchSelectFolderDescription"),
        mode: "folder",
      },
    ],
    { placeHolder: tHost("batchSourcePickerTitle") }
  );
  if (!choice) {
    return undefined;
  }
  if (choice.mode === "files") {
    const pick = await vscode.window.showOpenDialog({
      canSelectMany: true,
      filters: importFileFilters(),
      openLabel: tHost("batchAddToBatch"),
      title,
    });
    return pick && pick.length > 0 ? pick : undefined;
  }
  const folderPick = await vscode.window.showOpenDialog({
    canSelectFolders: true,
    canSelectFiles: false,
    canSelectMany: false,
    openLabel: tHost("batchSelectFolder"),
    title: tHost("batchFolderPickTitle"),
  });
  const folder = folderPick?.[0];
  if (!folder) {
    return undefined;
  }
  const files = await collectImportFiles(folder);
  if (files.length === 0) {
    void vscode.window.showWarningMessage(tHost("batchNoSources"));
    return undefined;
  }
  return files;
}

function planStems(files: vscode.Uri[]): Record<string, string> {
  return assignOutputStems(
    files.map((file, index) => ({
      key: String(index),
      name: basename(file),
      path: file.fsPath,
    }))
  );
}

export async function batchImport(extensionUri: vscode.Uri): Promise<void> {
  const root = await requireWorkspaceRoot();
  if (!root) {
    return;
  }
  const dirName = batchDirName();
  const batchDir = vscode.Uri.joinPath(root, dirName);
  const picked = await pickBatchSources(tHost("batchImportTitle"));
  if (!picked || picked.length === 0) {
    return;
  }
  const pick = dedupeUris(picked);
  const resumeChoice = await offerResume(batchDir, "import", tHost("batchActionImport"));
  if (resumeChoice.cancelled) {
    return;
  }
  const resume = resumeChoice.skip;
  const importers = listImporters(extensionUri);
  const executor = new BatchImportExecutor(extensionUri.fsPath, batchTimeoutMs());
  const stems = planStems(pick);
  const basenameCounts = countBasenames(pick);
  const active = await startRun(batchDir, "import", pick.length);
  const state: OverwriteState = {};
  let cancelled = false;
  let succeededFiles = 0;
  let failedFiles = 0;
  let failure: unknown;
  let cancelListener: vscode.Disposable | undefined;
  try {
    await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Notification, title: tHost("batchImportProgress"), cancellable: true },
      async (progress, token) => {
        cancelListener =
          typeof token.onCancellationRequested === "function"
            ? token.onCancellationRequested(() => {
                cancelled = true;
                executor.abort();
              })
            : undefined;
        const step = 100 / pick.length;
        for (let i = 0; i < pick.length; i += 1) {
          if (token.isCancellationRequested) {
            cancelled = true;
            break;
          }
          const file = pick[i];
          const sourceName = basename(file);
          const sourcePath = sourceRelativePath(file);
          const itemStartedAt = Date.now();
          progress.report({
            message: tHost("batchProgress", {
              name: sourceName,
              index: i + 1,
              total: pick.length,
              succeeded: succeededFiles,
              failed: failedFiles,
            }),
            increment: step,
          });
          const stem = stems[String(i)];
          const targetLabel = `${dirName}/${stem}/${stem}.rpts`;
          const plan = planSourceResume(
            resume,
            "import",
            sourcePath,
            sourceName,
            [],
            legacyBasenameIsUnique(basenameCounts, sourceName)
          );
          if (plan.matchedSource) {
            await recordEntry(active, {
              source: sourceName,
              sourcePath,
              kind: "import",
              ok: true,
              skipped: true,
              resumed: true,
              target: targetLabel,
              elapsedMs: Date.now() - itemStartedAt,
            });
            await yieldToEventLoop();
            continue;
          }
          let importerId: string | undefined;
          try {
            const { bytes, sourceName: name } = await readSource(file);
            const importer = await routeImporter(importers, bytes, name, executor);
            if (!importer) {
              throw new Error(tHost("batchNoImporter"));
            }
            importerId = importer.id;
            const projectDir = vscode.Uri.joinPath(batchDir, stem);
            // One canonical form: an existing sealed/container form of the same
            // id is a loud conflict, never a second form written beside it.
            const conflict =
              (await canonicalConflict(projectDir, stem)) ??
              (await canonicalConflict(batchDir, stem));
            if (conflict) {
              throw new Error(conflict);
            }
            const action = await applyPolicy(targetLabel, await fileExists(projectDir), state);
            if (action === "abort") {
              cancelled = true;
              break;
            }
            if (action === "skip") {
              await recordEntry(active, {
                source: sourceName,
                sourcePath,
                kind: "import",
                importer: importer.id,
                ok: true,
                skipped: true,
                target: targetLabel,
                elapsedMs: Date.now() - itemStartedAt,
              });
              await yieldToEventLoop();
              continue;
            }
            const importStartedAt = Date.now();
            logEvent("info", "import.started", () => ({
              importer: importer.id,
              source: sourceName,
              batch: true,
            }));
            const result = await executor.runImport(importer, bytes, name);
            logEvent("info", "import.finished", () => ({
              importer: importer.id,
              source: sourceName,
              losses: countLosses(result),
              ms: Date.now() - importStartedAt,
              batch: true,
            }));
            // WP12: the previous project's decisions replay when their
            // occurrence returns; orphans stay in the ledger. The old
            // `report.rpts` layout stays readable for existing workspaces.
            const previous =
              (await loadIrFrom(vscode.Uri.joinPath(projectDir, `${stem}.rpts`))) ??
              (await loadIrFrom(vscode.Uri.joinPath(projectDir, IR_FILENAME)));
            const decisions: IrLossDecision[] = previous?.decisions ?? [];
            if (decisions.length) {
              result.ir = reapplyLossDecisions(result.ir, decisions);
            }
            await vscode.workspace.fs.createDirectory(projectDir);
            await vscode.workspace.fs.writeFile(
              vscode.Uri.joinPath(projectDir, `${stem}.rpts`),
              Buffer.from(canonicalIrText(result.ir), "utf8")
            );
            await writeLossLedgerTo(projectDir, result.ir);
            await vscode.workspace.fs.writeFile(
              vscode.Uri.joinPath(projectDir, "import-report.json"),
              Buffer.from(JSON.stringify(result.ir.losses ?? [], null, 2), "utf8")
            );
            await recordEntry(active, {
              source: sourceName,
              sourcePath,
              kind: "import",
              importer: importer.id,
              ok: true,
              target: targetLabel,
              lossCount: countLosses(result),
              losses: lossBreakdown(result.ir.losses),
              elapsedMs: Date.now() - itemStartedAt,
            });
            succeededFiles += 1;
          } catch (err) {
            if (cancelled || err instanceof BatchWorkerAbortedError) {
              cancelled = true;
              break;
            }
            failedFiles += 1;
            logEvent("warn", "import.failed", () => ({
              importer: importerId,
              source: sourceName,
              error: errorMessage(err),
              batch: true,
            }));
            await recordEntry(active, {
              source: sourceName,
              sourcePath,
              kind: "import",
              ...(importerId ? { importer: importerId } : {}),
              ok: false,
              target: targetLabel,
              error: errorMessage(err),
              elapsedMs: Date.now() - itemStartedAt,
            });
          }
          await yieldToEventLoop();
        }
      }
    );
  } catch (err) {
    failure = err;
  } finally {
    cancelListener?.dispose();
    executor.dispose();
    await finalizeBatchRun(
      active,
      failure,
      cancelled,
      batchDir,
      "batch-import-report.json",
      tHost("batchActionImport")
    );
  }
}

/**
 * Discovers reportset projects for batch export: the workspace root reportset,
 * the batch projects (`<batchDir>/<stem>/<stem>.rpts`, container form
 * `<batchDir>/<stem>/<stem>.rpts/<stem>.rpts`) and sealed files
 * (`<batchDir>/<stem>.rptz`). Legacy `report.rpts` stays readable through the
 * classifier; ambiguity/form errors are skipped loudly (never silently
 * preferred).
 */
async function discoverProjects(root: vscode.Uri, dirName: string): Promise<BatchProject[]> {
  const paths: vscode.Uri[] = [];
  const collect = async (dir: vscode.Uri): Promise<void> => {
    for (const [name, type] of await readDirectory(dir)) {
      const path = vscode.Uri.joinPath(dir, name);
      if (type === vscode.FileType.File) {
        if (
          name.endsWith(".rpts") ||
          name.endsWith(".rptz") ||
          name === "report.rptstudio.json"
        ) {
          paths.push(path);
        }
      } else if (type === vscode.FileType.Directory && name.endsWith(".rpts")) {
        const manifest = vscode.Uri.joinPath(path, name);
        if (await fileExists(manifest)) {
          paths.push(manifest);
        }
      }
    }
  };
  await collect(root);
  const batchDir = vscode.Uri.joinPath(root, dirName);
  for (const [name, type] of await readDirectory(batchDir)) {
    if (name === "runs") {
      continue;
    }
    const path = vscode.Uri.joinPath(batchDir, name);
    if (type === vscode.FileType.File) {
      if (
        name.endsWith(".rpts") ||
        name.endsWith(".rptz") ||
        name === "report.rptstudio.json"
      ) {
        paths.push(path);
      }
    } else if (type === vscode.FileType.Directory) {
      if (name.endsWith(".rpts")) {
        const manifest = vscode.Uri.joinPath(path, name);
        if (await fileExists(manifest)) {
          paths.push(manifest);
        }
      } else {
        await collect(path);
      }
    }
  }

  const projects: BatchProject[] = [];
  for (const candidate of classifyReportsetUris(paths, root)) {
    if (candidate.error) {
      console.warn(
        redactForLog(`rpt-studio: batch export skips ${candidate.id}: ${candidate.error}`)
      );
      continue;
    }
    if (candidate.ambiguous) {
      console.warn(
        redactForLog(
          `rpt-studio: batch export skips ambiguous reportset ${candidate.id}; resolve the two forms first`
        )
      );
      continue;
    }
    const exportRoot = vscode.Uri.file(
      batchExportRootPath(candidate.form, candidate.root.fsPath, candidate.id)
    );
    const relative = vscode.workspace.asRelativePath(reportsetPath(candidate), false);
    const slash = relative.lastIndexOf("/");
    const parentLabel = slash >= 0 ? relative.slice(0, slash + 1) : "";
    projects.push({
      label: relative,
      // Sealed exports live under `<parent>/<id>/export/…`; file/container
      // forms keep their project folder (`<parent>/export/…`).
      pathLabel:
        candidate.form === "sealed"
          ? `${parentLabel}${candidate.id}/`
          : parentLabel,
      ref: candidate,
      exportRoot,
    });
  }
  return projects;
}

export async function batchExport(extensionUri: vscode.Uri): Promise<void> {
  const root = await requireWorkspaceRoot();
  if (!root) {
    return;
  }
  const dirName = batchDirName();
  const batchDir = vscode.Uri.joinPath(root, dirName);
  const projects = await discoverProjects(root, dirName);
  if (projects.length === 0) {
    void vscode.window.showWarningMessage(
      tHost("batchNoReportsets", { dir: dirName })
    );
    return;
  }
  const pickedProjects = await vscode.window.showQuickPick(
    projects.map((p) => ({ label: p.label, project: p })),
    { canPickMany: true, placeHolder: tHost("batchChooseProjects") }
  );
  if (!pickedProjects || pickedProjects.length === 0) {
    return;
  }
  const exporters = await pickExporters(extensionUri);
  if (!exporters || exporters.length === 0) {
    return;
  }
  const resumeChoice = await offerResume(batchDir, "export", tHost("batchActionExport"));
  if (resumeChoice.cancelled) {
    return;
  }
  const resume = resumeChoice.skip;
  const options = exportOptions();
  const exporterIds = exporters.map((exporter) => exporter.id);
  const total = pickedProjects.length * exporters.length;
  const active = await startRun(batchDir, "export", pickedProjects.length);
  const state: OverwriteState = {};
  let cancelled = false;
  let succeededOps = 0;
  let failedOps = 0;
  let failure: unknown;
  try {
    await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Notification, title: tHost("batchExportProgress"), cancellable: true },
      async (progress, token) => {
        const step = 100 / total;
        let done = 0;
        for (const { project } of pickedProjects) {
          if (token.isCancellationRequested) {
            cancelled = true;
            break;
          }
          const sourceKey = project.label;
          const plan = planSourceResume(
            resume,
            "export",
            sourceKey,
            project.label,
            exporterIds,
            false
          );
          let ir: ProjectIR;
          try {
            const loaded = await loadReportset(project.ref);
            ir = loaded.ir;
          } catch (err) {
            done += exporters.length;
            failedOps += exporters.length;
            for (const exporter of exporters) {
              const targetLabel = `${project.pathLabel}export/${exporter.id}/`;
              if (plan.completedExporters.includes(exporter.id)) {
                await recordEntry(active, {
                  source: project.label,
                  sourcePath: sourceKey,
                  kind: "export",
                  exporter: exporter.id,
                  ok: true,
                  skipped: true,
                  resumed: true,
                  target: targetLabel,
                  elapsedMs: 0,
                });
              } else {
                await recordEntry(active, {
                  source: project.label,
                  sourcePath: sourceKey,
                  kind: "export",
                  exporter: exporter.id,
                  ok: false,
                  target: targetLabel,
                  error: errorMessage(err),
                  elapsedMs: 0,
                });
              }
            }
            await yieldToEventLoop();
            continue;
          }
          const losses = lossBreakdown(ir.losses);
          const lossCount = ir.losses?.length ?? 0;
          for (const exporter of exporters) {
            if (token.isCancellationRequested) {
              cancelled = true;
              break;
            }
            done += 1;
            const targetLabel = `${project.pathLabel}export/${exporter.id}/`;
            progress.report({
              message: tHost("batchProgressArrow", {
                label: project.label,
                exporter: exporter.id,
                index: done,
                total,
                succeeded: succeededOps,
                failed: failedOps,
              }),
              increment: step,
            });
            if (plan.completedExporters.includes(exporter.id)) {
              await recordEntry(active, {
                source: project.label,
                sourcePath: sourceKey,
                kind: "export",
                exporter: exporter.id,
                ok: true,
                skipped: true,
                resumed: true,
                target: targetLabel,
                lossCount,
                losses,
                elapsedMs: 0,
              });
              await yieldToEventLoop();
              continue;
            }
            const outDir = vscode.Uri.joinPath(project.exportRoot, "export", exporter.id);
            const exportStartedAt = Date.now();
            try {
              const action = await applyPolicy(targetLabel, await fileExists(outDir), state);
              if (action === "abort") {
                cancelled = true;
                break;
              }
              if (action === "skip") {
                await recordEntry(active, {
                  source: project.label,
                  sourcePath: sourceKey,
                  kind: "export",
                  exporter: exporter.id,
                  ok: true,
                  skipped: true,
                  target: targetLabel,
                  lossCount,
                  losses,
                  elapsedMs: Date.now() - exportStartedAt,
                });
                await yieldToEventLoop();
                continue;
              }
              await exportOne(ir, exporter, outDir, options);
              logEvent("info", "export", () => ({
                exporter: exporter.id,
                files: 1,
                reportset: project.label,
                batch: true,
              }));
              succeededOps += 1;
              await recordEntry(active, {
                source: project.label,
                sourcePath: sourceKey,
                kind: "export",
                exporter: exporter.id,
                ok: true,
                target: targetLabel,
                lossCount,
                losses,
                elapsedMs: Date.now() - exportStartedAt,
              });
            } catch (err) {
              failedOps += 1;
              logEvent("warn", "export.failed", () => ({
                exporter: exporter.id,
                reportset: project.label,
                error: errorMessage(err),
                batch: true,
              }));
              await recordEntry(active, {
                source: project.label,
                sourcePath: sourceKey,
                kind: "export",
                exporter: exporter.id,
                ok: false,
                target: targetLabel,
                error: errorMessage(err),
                lossCount,
                losses,
                elapsedMs: Date.now() - exportStartedAt,
              });
            }
            await yieldToEventLoop();
          }
          if (cancelled) {
            break;
          }
        }
      }
    );
  } catch (err) {
    failure = err;
  } finally {
    await finalizeBatchRun(
      active,
      failure,
      cancelled,
      root,
      "batch-export-report.json",
      tHost("batchActionExport")
    );
  }
}

export async function batchConvert(extensionUri: vscode.Uri): Promise<void> {
  const root = await requireWorkspaceRoot();
  if (!root) {
    return;
  }
  const dirName = batchDirName();
  const batchDir = vscode.Uri.joinPath(root, dirName);
  const picked = await pickBatchSources(tHost("batchConvertTitle"));
  if (!picked || picked.length === 0) {
    return;
  }
  const pick = dedupeUris(picked);
  const exporters = await pickExporters(extensionUri);
  if (!exporters || exporters.length === 0) {
    return;
  }
  const resumeChoice = await offerResume(batchDir, "convert", tHost("batchActionConvert"));
  if (resumeChoice.cancelled) {
    return;
  }
  const resume = resumeChoice.skip;
  const importers = listImporters(extensionUri);
  const executor = new BatchImportExecutor(extensionUri.fsPath, batchTimeoutMs());
  const options = exportOptions();
  const stems = planStems(pick);
  const basenameCounts = countBasenames(pick);
  const exporterIds = exporters.map((exporter) => exporter.id);
  const active = await startRun(batchDir, "convert", pick.length);
  const state: OverwriteState = {};
  let cancelled = false;
  let succeededFiles = 0;
  let skippedFiles = 0;
  let failedFiles = 0;
  let failure: unknown;
  let firstConvertedIr: ProjectIR | undefined;
  let cancelListener: vscode.Disposable | undefined;
  try {
    await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Notification, title: tHost("batchConvertProgress"), cancellable: true },
      async (progress, token) => {
        cancelListener =
          typeof token.onCancellationRequested === "function"
            ? token.onCancellationRequested(() => {
                cancelled = true;
                executor.abort();
              })
            : undefined;
        const step = 100 / pick.length;
        for (let i = 0; i < pick.length; i += 1) {
          if (token.isCancellationRequested) {
            cancelled = true;
            break;
          }
          const file = pick[i];
          const sourceName = basename(file);
          const sourcePath = sourceRelativePath(file);
          const itemStartedAt = Date.now();
          progress.report({
            message: tHost("batchProgress", {
              name: sourceName,
              index: i + 1,
              total: pick.length,
              succeeded: succeededFiles,
              failed: failedFiles,
            }),
            increment: step,
          });
          const stem = stems[String(i)];
          const rptsTargetLabel = `${dirName}/${stem}/${stem}.rpts`;
          const projectDir = vscode.Uri.joinPath(batchDir, stem);
          const plan = planSourceResume(
            resume,
            "convert",
            sourcePath,
            sourceName,
            exporterIds,
            legacyBasenameIsUnique(basenameCounts, sourceName)
          );
          if (plan.allExportersCompleted) {
            // Every currently selected exporter already completed in the
            // resumed run: carry forward one resumed row per exporter (so
            // chained resumes keep the per-exporter keys) and skip re-import.
            const existing = await loadExistingProjectIr(projectDir, stem);
            if (existing && !firstConvertedIr) {
              firstConvertedIr = existing;
            }
            const existingLosses = existing?.losses ?? [];
            const lossCount = existingLosses.length;
            const breakdown = lossBreakdown(existingLosses);
            for (const exporter of exporters) {
              await recordEntry(active, {
                source: sourceName,
                sourcePath,
                kind: "convert",
                exporter: exporter.id,
                ok: true,
                skipped: true,
                resumed: true,
                target: `${dirName}/${stem}/export/${exporter.id}/`,
                lossCount,
                losses: breakdown,
                elapsedMs: 0,
              });
            }
            skippedFiles += 1;
            await yieldToEventLoop();
            continue;
          }
          let importerId: string | undefined;
          try {
            let ir: ProjectIR;
            let losses: number;
            let breakdown: BatchLossCount[];
            let completedExporters: string[] = [];
            const existingProjectIr = await loadExistingProjectIr(projectDir, stem);
            if (plan.reuseExistingIr) {
              // Partial resume: reuse the existing project IR and skip the
              // re-import/overwrite prompt entirely, so an overwrite "Skip all"
              // policy can never swallow the remaining exporters.
              if (!existingProjectIr) {
                for (const exporter of exporters) {
                  if (plan.completedExporters.includes(exporter.id)) {
                    await recordEntry(active, {
                      source: sourceName,
                      sourcePath,
                      kind: "convert",
                      exporter: exporter.id,
                      ok: true,
                      skipped: true,
                      resumed: true,
                      target: `${dirName}/${stem}/export/${exporter.id}/`,
                      elapsedMs: 0,
                    });
                  }
                }
                throw new Error(
                  tHost("batchResumeIrMissing", { path: rptsTargetLabel })
                );
              }
              ir = existingProjectIr;
              if (!firstConvertedIr) {
                firstConvertedIr = existingProjectIr;
              }
              losses = existingProjectIr.losses?.length ?? 0;
              breakdown = lossBreakdown(existingProjectIr.losses);
              completedExporters = plan.completedExporters;
            } else if (plan.attemptedSource && existingProjectIr) {
              // The previous run already imported this source (for example the
              // import succeeded but every exporter failed): reuse its IR and
              // skip the re-import/overwrite prompt, retrying the missing
              // exporters only.
              ir = existingProjectIr;
              if (!firstConvertedIr) {
                firstConvertedIr = existingProjectIr;
              }
              losses = existingProjectIr.losses?.length ?? 0;
              breakdown = lossBreakdown(existingProjectIr.losses);
              completedExporters = plan.completedExporters;
            } else {
              const { bytes, sourceName: name } = await readSource(file);
              const importer = await routeImporter(importers, bytes, name, executor);
              if (!importer) {
                throw new Error(tHost("batchNoImporter"));
              }
              importerId = importer.id;
              // One canonical form: an existing sealed/container form of the
              // same id is a loud conflict, never a second form beside it.
              const conflict =
                (await canonicalConflict(projectDir, stem)) ??
                (await canonicalConflict(batchDir, stem));
              if (conflict) {
                throw new Error(conflict);
              }
              const action = await applyPolicy(
                rptsTargetLabel,
                await fileExists(projectDir),
                state
              );
              if (action === "abort") {
                cancelled = true;
                break;
              }
              if (action === "skip") {
                await recordEntry(active, {
                  source: sourceName,
                  sourcePath,
                  kind: "convert",
                  importer: importer.id,
                  ok: true,
                  skipped: true,
                  target: rptsTargetLabel,
                  elapsedMs: Date.now() - itemStartedAt,
                });
                skippedFiles += 1;
                await yieldToEventLoop();
                continue;
              }
              const importStartedAt = Date.now();
              logEvent("info", "import.started", () => ({
                importer: importer.id,
                source: sourceName,
                batch: true,
              }));
              const result = await executor.runImport(importer, bytes, name);
              logEvent("info", "import.finished", () => ({
                importer: importer.id,
                source: sourceName,
                losses: countLosses(result),
                ms: Date.now() - importStartedAt,
                batch: true,
              }));
              // WP12: same decision replay as batch import.
              const decisions: IrLossDecision[] =
                existingProjectIr?.decisions ?? [];
              if (decisions.length) {
                result.ir = reapplyLossDecisions(result.ir, decisions);
              }
              await vscode.workspace.fs.createDirectory(projectDir);
              await vscode.workspace.fs.writeFile(
                vscode.Uri.joinPath(projectDir, `${stem}.rpts`),
                Buffer.from(canonicalIrText(result.ir), "utf8")
              );
              await writeLossLedgerTo(projectDir, result.ir);
              await vscode.workspace.fs.writeFile(
                vscode.Uri.joinPath(projectDir, "import-report.json"),
                Buffer.from(JSON.stringify(result.ir.losses ?? [], null, 2), "utf8")
              );
              ir = result.ir;
              if (!firstConvertedIr) {
                firstConvertedIr = result.ir;
              }
              losses = countLosses(result);
              breakdown = lossBreakdown(result.ir.losses);
            }
            let fileFailed = false;
            let fileSucceeded = false;
            for (const exporter of exporters) {
              if (token.isCancellationRequested) {
                cancelled = true;
                break;
              }
              const exportTargetLabel = `${dirName}/${stem}/export/${exporter.id}/`;
              const exportStartedAt = Date.now();
              const entry: BatchRunEntry = {
                source: sourceName,
                sourcePath,
                kind: "convert",
                ...(importerId ? { importer: importerId } : {}),
                exporter: exporter.id,
                ok: false,
                target: exportTargetLabel,
                lossCount: losses,
                losses: breakdown,
              };
              if (completedExporters.includes(exporter.id)) {
                entry.ok = true;
                entry.skipped = true;
                entry.resumed = true;
                entry.elapsedMs = 0;
                await recordEntry(active, entry);
                await yieldToEventLoop();
                continue;
              }
              try {
                await exportOne(
                  ir,
                  exporter,
                  vscode.Uri.joinPath(projectDir, "export", exporter.id),
                  options
                );
                entry.ok = true;
                entry.elapsedMs = Date.now() - exportStartedAt;
                fileSucceeded = true;
                logEvent("info", "export", () => ({
                  exporter: exporter.id,
                  files: 1,
                  reportset: sourceName,
                  batch: true,
                }));
              } catch (err) {
                entry.error = errorMessage(err);
                entry.elapsedMs = Date.now() - exportStartedAt;
                fileFailed = true;
                logEvent("warn", "export.failed", () => ({
                  exporter: exporter.id,
                  reportset: sourceName,
                  error: errorMessage(err),
                  batch: true,
                }));
              }
              await recordEntry(active, entry);
              await yieldToEventLoop();
            }
            if (fileFailed) {
              failedFiles += 1;
            } else if (fileSucceeded) {
              succeededFiles += 1;
            } else {
              skippedFiles += 1;
            }
          } catch (err) {
            if (cancelled || err instanceof BatchWorkerAbortedError) {
              cancelled = true;
              break;
            }
            failedFiles += 1;
            logEvent("warn", "import.failed", () => ({
              importer: importerId,
              source: sourceName,
              error: errorMessage(err),
              batch: true,
            }));
            await recordEntry(active, {
              source: sourceName,
              sourcePath,
              kind: "convert",
              ...(importerId ? { importer: importerId } : {}),
              ok: false,
              target: rptsTargetLabel,
              error: errorMessage(err),
              elapsedMs: Date.now() - itemStartedAt,
            });
          }
          await yieldToEventLoop();
        }
      }
    );
  } catch (err) {
    failure = err;
  } finally {
    cancelListener?.dispose();
    executor.dispose();
    // D021 W5.5 (basic): batch convert seeds a project at its output root when
    // it wrote at least one report and no rpt-studio.toml exists yet. Existing
    // reports, batch run folders and report layouts are untouched.
    if (failure === undefined && firstConvertedIr) {
      try {
        const created = ensureBatchProject(batchDir.fsPath, {
          ir: firstConvertedIr,
        });
        if (created.created) {
          DesignerPanel.log?.appendLine(
            redactForLog(
              `rpt-studio batch convert: created project ${created.configPath}`
            )
          );
          logEvent("info", "export", () => ({
            exporter: "batch-project",
            files: created.modelPaths.length,
            batch: true,
          }));
          void vscode.window.showInformationMessage(
            tHost("batchProjectCreated", {
              path: displayPath(created.configPath, root.fsPath),
            })
          );
        }
      } catch (err) {
        console.warn(
          redactForLog(
            `rpt-studio: cannot create the batch project: ${errorMessage(err)}`
          )
        );
      }
    }
    await finalizeBatchRun(
      active,
      failure,
      cancelled,
      batchDir,
      "batch-convert-report.json",
      tHost("batchActionConvert")
    );
  }
}
