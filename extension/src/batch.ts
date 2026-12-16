import * as vscode from "vscode";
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
import type { ImportResult, Importer } from "./importers/types";
import type { IrLossDecision, ProjectIR } from "./ir";
import { reapplyLossDecisions } from "./lossLedger";
import { writeLossLedgerTo } from "./lossLedgerFile";
import { redactForLog } from "./redaction";
import { logEvent } from "./hostLog";
import {
  ReportsetRef,
  batchExportRootPath,
  canonicalConflict,
  classifyReportsetUris,
  loadReportset,
  reportsetPath,
} from "./reportset";

export interface BatchEntry {
  source: string;
  kind: "import" | "export" | "convert";
  importer?: string;
  exporter?: string;
  ok: boolean;
  skipped?: boolean;
  target?: string;
  lossCount?: number;
  error?: string;
}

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

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function basename(uri: vscode.Uri): string {
  return uri.path.split("/").pop() ?? "file";
}

function stemOf(sourceName: string): string {
  const dot = sourceName.lastIndexOf(".");
  return dot > 0 ? sourceName.slice(0, dot) : sourceName;
}

function batchDirName(): string {
  return vscode.workspace.getConfiguration("rpt-studio").get<string>("batchDir") || "imports";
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
  report: BatchReport,
  action: string
): Promise<void> {
  const entries = report.entries;
  const succeeded = entries.filter((e) => e.ok && !e.skipped).length;
  const skipped = entries.filter((e) => e.skipped).length;
  const failed = entries.filter((e) => !e.ok).length;
  const cancelledSuffix = report.cancelled ? tHost("batchCancelledSuffix") : "";
  const selection = await vscode.window.showInformationMessage(
    tHost("batchSummary", {
      action,
      cancelled: cancelledSuffix,
      succeeded,
      skipped,
      failed,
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
  sourceName: string
): Promise<Importer | undefined> {
  return (await routeByExtension(importers, sourceName)) ?? (await routeByProbe(importers, bytes));
}

export async function batchImport(extensionUri: vscode.Uri): Promise<void> {
  const root = await requireWorkspaceRoot();
  if (!root) {
    return;
  }
  const dirName = batchDirName();
  const batchDir = vscode.Uri.joinPath(root, dirName);
  const pick = await vscode.window.showOpenDialog({
    canSelectMany: true,
    filters: importFileFilters(),
    openLabel: tHost("batchAddToBatch"),
    title: tHost("batchImportTitle"),
  });
  if (!pick || pick.length === 0) {
    return;
  }
  const importers = listImporters(extensionUri);
  const report: BatchReport = { startedAt: new Date().toISOString(), finishedAt: "", entries: [] };
  const state: OverwriteState = {};
  await vscode.window.withProgress(
    { location: vscode.ProgressLocation.Notification, title: tHost("batchImportProgress"), cancellable: true },
    async (progress, token) => {
      const step = 100 / pick.length;
      for (let i = 0; i < pick.length; i += 1) {
        if (token.isCancellationRequested) {
          report.cancelled = true;
          break;
        }
        const file = pick[i];
        const sourceName = basename(file);
        progress.report({
          message: tHost("batchProgress", {
            name: sourceName,
            index: i + 1,
            total: pick.length,
          }),
          increment: step,
        });
        let importerId: string | undefined;
        try {
          const { bytes, sourceName: name } = await readSource(file);
          const importer = await routeImporter(importers, bytes, name);
          if (!importer) {
            throw new Error(tHost("batchNoImporter"));
          }
          importerId = importer.id;
          const stem = stemOf(name) === "report" ? "report-import" : stemOf(name);
          const projectDir = vscode.Uri.joinPath(batchDir, stem);
          // One canonical form: an existing sealed/container form of the same
          // id is a loud conflict, never a second form written beside it.
          const conflict =
            (await canonicalConflict(projectDir, stem)) ??
            (await canonicalConflict(batchDir, stem));
          if (conflict) {
            throw new Error(conflict);
          }
          const targetLabel = `${dirName}/${stem}/${stem}.rpts`;
          const action = await applyPolicy(targetLabel, await fileExists(projectDir), state);
          if (action === "abort") {
            report.cancelled = true;
            break;
          }
          if (action === "skip") {
            report.entries.push({
              source: sourceName,
              kind: "import",
              importer: importer.id,
              ok: true,
              skipped: true,
              target: targetLabel,
            });
            continue;
          }
          const importStartedAt = Date.now();
          logEvent("info", "import.started", () => ({
            importer: importer.id,
            source: sourceName,
            batch: true,
          }));
          const result = await importOne(importer, bytes, name);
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
          report.entries.push({
            source: sourceName,
            kind: "import",
            importer: importer.id,
            ok: true,
            target: targetLabel,
            lossCount: countLosses(result),
          });
        } catch (err) {
          logEvent("warn", "import.failed", () => ({
            importer: importerId,
            source: sourceName,
            error: errorMessage(err),
            batch: true,
          }));
          report.entries.push({
            source: sourceName,
            kind: "import",
            importer: importerId,
            ok: false,
            error: errorMessage(err),
          });
        }
      }
      report.finishedAt = new Date().toISOString();
    }
  );
  const reportFile = await writeBatchReport(batchDir, "batch-import-report.json", report);
  await showBatchSummary(reportFile, report, tHost("batchActionImport"));
}

async function readDirectory(dir: vscode.Uri): Promise<[string, vscode.FileType][]> {
  try {
    return await vscode.workspace.fs.readDirectory(dir);
  } catch {
    return [];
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
  const options = exportOptions();
  const report: BatchReport = { startedAt: new Date().toISOString(), finishedAt: "", entries: [] };
  const state: OverwriteState = {};
  const total = pickedProjects.length * exporters.length;
  await vscode.window.withProgress(
    { location: vscode.ProgressLocation.Notification, title: tHost("batchExportProgress"), cancellable: true },
    async (progress, token) => {
      const step = 100 / total;
      let done = 0;
      for (const { project } of pickedProjects) {
        if (token.isCancellationRequested) {
          report.cancelled = true;
          break;
        }
        let ir: ProjectIR;
        try {
          const loaded = await loadReportset(project.ref);
          ir = loaded.ir;
        } catch (err) {
          done += exporters.length;
          for (const exporter of exporters) {
            report.entries.push({
              source: project.label,
              kind: "export",
              exporter: exporter.id,
              ok: false,
              error: errorMessage(err),
            });
          }
          continue;
        }
        for (const exporter of exporters) {
          if (token.isCancellationRequested) {
            report.cancelled = true;
            break;
          }
          done += 1;
          progress.report({
            message: tHost("batchProgressArrow", {
              label: project.label,
              exporter: exporter.id,
              index: done,
              total,
            }),
            increment: step,
          });
          const outDir = vscode.Uri.joinPath(project.exportRoot, "export", exporter.id);
          const targetLabel = `${project.pathLabel}export/${exporter.id}/`;
          try {
            const action = await applyPolicy(targetLabel, await fileExists(outDir), state);
            if (action === "abort") {
              report.cancelled = true;
              break;
            }
            if (action === "skip") {
              report.entries.push({
                source: project.label,
                kind: "export",
                exporter: exporter.id,
                ok: true,
                skipped: true,
                target: targetLabel,
              });
              continue;
            }
            await exportOne(ir, exporter, outDir, options);
            logEvent("info", "export", () => ({
              exporter: exporter.id,
              files: 1,
              reportset: project.label,
              batch: true,
            }));
            report.entries.push({
              source: project.label,
              kind: "export",
              exporter: exporter.id,
              ok: true,
              target: targetLabel,
            });
          } catch (err) {
            logEvent("warn", "export.failed", () => ({
              exporter: exporter.id,
              reportset: project.label,
              error: errorMessage(err),
              batch: true,
            }));
            report.entries.push({
              source: project.label,
              kind: "export",
              exporter: exporter.id,
              ok: false,
              target: targetLabel,
              error: errorMessage(err),
            });
          }
        }
        if (report.cancelled) {
          break;
        }
      }
      report.finishedAt = new Date().toISOString();
    }
  );
  const reportFile = await writeBatchReport(root, "batch-export-report.json", report);
  await showBatchSummary(reportFile, report, tHost("batchActionExport"));
}

export async function batchConvert(extensionUri: vscode.Uri): Promise<void> {
  const root = await requireWorkspaceRoot();
  if (!root) {
    return;
  }
  const dirName = batchDirName();
  const batchDir = vscode.Uri.joinPath(root, dirName);
  const pick = await vscode.window.showOpenDialog({
    canSelectMany: true,
    filters: importFileFilters(),
    openLabel: tHost("batchAddToBatch"),
    title: tHost("batchConvertTitle"),
  });
  if (!pick || pick.length === 0) {
    return;
  }
  const exporters = await pickExporters(extensionUri);
  if (!exporters || exporters.length === 0) {
    return;
  }
  const importers = listImporters(extensionUri);
  const options = exportOptions();
  const report: BatchReport = { startedAt: new Date().toISOString(), finishedAt: "", entries: [] };
  const state: OverwriteState = {};
  await vscode.window.withProgress(
    { location: vscode.ProgressLocation.Notification, title: tHost("batchConvertProgress"), cancellable: true },
    async (progress, token) => {
      const step = 100 / pick.length;
      for (let i = 0; i < pick.length; i += 1) {
        if (token.isCancellationRequested) {
          report.cancelled = true;
          break;
        }
        const file = pick[i];
        const sourceName = basename(file);
        progress.report({
          message: tHost("batchProgress", {
            name: sourceName,
            index: i + 1,
            total: pick.length,
          }),
          increment: step,
        });
        let importerId: string | undefined;
        try {
          const { bytes, sourceName: name } = await readSource(file);
          const importer = await routeImporter(importers, bytes, name);
          if (!importer) {
            throw new Error(tHost("batchNoImporter"));
          }
          importerId = importer.id;
          const stem = stemOf(name) === "report" ? "report-import" : stemOf(name);
          const projectDir = vscode.Uri.joinPath(batchDir, stem);
          // One canonical form: an existing sealed/container form of the same
          // id is a loud conflict, never a second form written beside it.
          const conflict =
            (await canonicalConflict(projectDir, stem)) ??
            (await canonicalConflict(batchDir, stem));
          if (conflict) {
            throw new Error(conflict);
          }
          const targetLabel = `${dirName}/${stem}/${stem}.rpts`;
          const action = await applyPolicy(targetLabel, await fileExists(projectDir), state);
          if (action === "abort") {
            report.cancelled = true;
            break;
          }
          if (action === "skip") {
            report.entries.push({
              source: sourceName,
              kind: "convert",
              importer: importer.id,
              ok: true,
              skipped: true,
              target: targetLabel,
            });
            continue;
          }
          const importStartedAt = Date.now();
          logEvent("info", "import.started", () => ({
            importer: importer.id,
            source: sourceName,
            batch: true,
          }));
          const result = await importOne(importer, bytes, name);
          logEvent("info", "import.finished", () => ({
            importer: importer.id,
            source: sourceName,
            losses: countLosses(result),
            ms: Date.now() - importStartedAt,
            batch: true,
          }));
          // WP12: same decision replay as batch import.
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
          const losses = countLosses(result);
          for (const exporter of exporters) {
            const entry: BatchEntry = {
              source: sourceName,
              kind: "convert",
              importer: importer.id,
              exporter: exporter.id,
              ok: false,
              lossCount: losses,
            };
            try {
              await exportOne(
                result.ir,
                exporter,
                vscode.Uri.joinPath(projectDir, "export", exporter.id),
                options
              );
              entry.ok = true;
              entry.target = `${targetLabel}export/${exporter.id}/`;
              logEvent("info", "export", () => ({
                exporter: exporter.id,
                files: 1,
                reportset: sourceName,
                batch: true,
              }));
            } catch (err) {
              entry.error = errorMessage(err);
              logEvent("warn", "export.failed", () => ({
                exporter: exporter.id,
                reportset: sourceName,
                error: errorMessage(err),
                batch: true,
              }));
            }
            report.entries.push(entry);
          }
        } catch (err) {
          logEvent("warn", "import.failed", () => ({
            importer: importerId,
            source: sourceName,
            error: errorMessage(err),
            batch: true,
          }));
          report.entries.push({
            source: sourceName,
            kind: "convert",
            importer: importerId,
            ok: false,
            error: errorMessage(err),
          });
        }
      }
      report.finishedAt = new Date().toISOString();
    }
  );
  const reportFile = await writeBatchReport(batchDir, "batch-convert-report.json", report);
  await showBatchSummary(reportFile, report, tHost("batchActionConvert"));
}