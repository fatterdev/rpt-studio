import * as vscode from "vscode";
import * as fs from "node:fs";
import * as path from "node:path";
import * as os from "node:os";
import { spawnSync } from "node:child_process";
import {
  HeuristicThenModelProvider,
  LayoutCheckResult,
  OpenAiCompatibleProvider,
  createHeuristicProvider,
  importerForSource,
  runAssistedImport,
} from "./aiImport";
import { getExporter, listExporters, type Exporter } from "./exporters";
import { DesignerPanel } from "./designerPanel";
import { DESIGNER_VIEW_TYPE, DesignerEditorProvider } from "./designerEditor";
import type { DesignerDocument } from "./designerDocument";
import { aliasForPath, dataSuggestions, fieldPathFromArg } from "./dataSuggestions";
import { applyOp, findNode } from "./canvasOps";
import { hasDataModel } from "./modelTree";
import {
  mapToDataModelCommand,
  modelFormatFor,
  pickDataSourceId,
  sourceIdFromName,
} from "./mappingCommand";
import { loadImportWasm } from "./importers/wasm";
import { LossesPanel } from "./lossesPanel";
import { PreviewPanel } from "./previewPanel";
import { PropsPanel } from "./propsPanel";
import { batchConvert, batchExport, batchImport, exportOne, importOne } from "./batch";
import {
  IR_FILENAME,
  LEGACY_IR_FILENAME,
  canonicalIrText,
  fileExists,
  loadIr,
  loadIrFrom,
  workspaceRoot,
} from "./irStore";
import { IrLossDecision, IrDataModel, ProjectIR, blankIr } from "./ir";
import { reapplyLossDecisions } from "./lossLedger";
import { writeLossLedgerTo } from "./lossLedgerFile";
import { createBirtImporter } from "./importers/birt";
import { createCrystalImporter } from "./importers/crystal";
import { createFrxImporter } from "./importers/frx";
import { createJrxmlImporter } from "./importers/jrxml";
import { createMrtImporter } from "./importers/mrt";
import { createRdlImporter } from "./importers/rdl";
import { createRepxImporter } from "./importers/repx";
import type { Importer, ImportResult } from "./importers/types";
import {
  PAGEDJS_CDN,
  bundleRuntimeAssets,
  readRuntimeSealed,
  renderRuntimePdf,
  supportedFormatVersions,
  verifyRuntimeTemplate,
  writeRuntimeBundle,
} from "./runtimeBundle";
import {
  dirtyEditorsUnder,
  outputId,
  preflightReports,
  siteIndex,
  SiteEntry,
} from "./buildAll";
import type { DirtyTabInput } from "./buildAll";
import {
  ReportsetEntry,
  isReportsetEntry,
  scanReportsetCandidates,
} from "./sidebar/workspaceScan";
import { setWorkingReportset, workingReportset } from "./sidebar/workingSet";
import { setHostCopyLocale, tHost } from "./hostCopy";
import { redactForLog } from "./redaction";
import { setErrorActionsLocale } from "./errorActions";
import { showError, showRecoveryError, showWarning, runRecovery } from "./hostErrors";
import { DiagnosticsBinding, DiagnosticsImport, diagnosticsBundle, diagnosticsMarkdown, parseImportReport } from "./diagnostics";
import { activeLogger, createHostLogger, logEvent, logLevelFromSetting, setActiveLogger } from "./hostLog";
import {
  CRASH_REPORTING_SETTING,
  crashFileName,
  crashFolder,
  crashReportEnabled,
  crashReportText,
  type CrashKind,
} from "./crashReport";
import { setSidebarCopyLocale } from "./sidebar/sidebarCopy";
import {
  LAYOUT_CONTEXT_KEYS,
  LAYOUT_PRESET_COPY,
  LAYOUT_STATE_KEY,
  layoutContextValues,
  normalizeLayout,
  type LayoutId,
} from "./layouts";
import { compileExpr, initCoreWasm, migrateReport, sampleData, validateReport } from "./coreWasm";
import { setProjectLocale, uiLocale } from "./locale";
import { CONFIG_FILE_NAME, configMargins, configTemplate, irPageSize, parseConfig } from "./config/parse";
import { ProjectConfigService } from "./config/service";
import { ConfigLensProvider } from "./config/lens";
import { configDiagnostics } from "./config/diagnostics";
import { StarterDefaults, StarterKind, StarterModel, buildStarter } from "./starters";
import { exportedFilePath, primaryExportedFile } from "./exportResult";
import {
  ReportsetCandidate,
  ReportsetRef,
  addReportsetAsset,
  ambiguityDeletionTargets,
  canonicalConflict,
  classifyReportsetUris,
  findReportsetCandidates,
  isWorkspaceRootReportset,
  loadReportset,
  manifestTextForPack,
  normalizeToEmbedded,
  normalizeToFiles,
  packReportsetToBytes,
  promoteFileToContainer,
  readReportsetSampleData,
  referencedAssetPaths,
  removeReportsetAsset,
  reportsetPath,
  SAMPLE_DATA_FILENAME,
  saveReportset,
  unpackReportsetToWorkspace,
  writeReportsetSampleData,
  writeStarterReportset,
} from "./reportset";
import { projectRootPath } from "./reportsetPaths";
import {
  hasModelRefs,
  materializeReportModels,
  projectFolderForRef,
  restoreLinkedModelRefs,
  sampleDataForReportset,
} from "./project/host";
import type { ProjectDiagnostic } from "./project/workspace";
import {
  AssetError,
  imageNodeIdsForSource,
  validateAsset,
} from "./assets";
import { ReportsetsTreeProvider } from "./sidebar/reportsetsTree";
import { ToolboxTreeProvider } from "./sidebar/toolboxTree";
import { RefsTreeProvider } from "./sidebar/refsTree";
import { FormulasTreeProvider } from "./sidebar/formulasTree";
import { OutlineTreeProvider } from "./sidebar/outlineTree";
import {
  collectFormulaInventory,
  formulaSnippet,
  isFormulaFieldPath,
  validateFormulaSource,
} from "./formulas";
import { ProblemsTreeProvider } from "./sidebar/problemsTree";
import { ModelTreeProvider } from "./sidebar/modelTree";
import { ActionsTreeProvider } from "./sidebar/actionsTree";
import {
  BatchRunsTreeProvider,
  openBatchEntryCommand,
  openBatchRunCommand,
} from "./sidebar/batchTree";
import { LOSS_LEDGER_FILENAME } from "./lossLedger";
import {
  actionOpenFile,
  actionOpenFolder,
  actionOpenImportReport,
  actionOpenLedger,
  actionReveal,
  alreadyFormText,
  ambiguityText,
  convertDoneText,
  displayPath,
  exportDoneText,
  formName,
  ledgerWrittenText,
  migratedText,
  normalizeEmbeddedText,
  normalizeFilesText,
  packageDoneText,
  promoteForAssetsPrompt,
  promoteModelPrompt,
  promotePrompt,
  removeSourcePrompt,
  sealedModelText,
  sealedSampleText,
  setUserCopyLocale,
  unpackPrompt,
} from "./userCopy";

function setting<T>(section: string): T | undefined {
  return vscode.workspace.getConfiguration("rpt-studio").get<T>(section);
}

async function pickExporter(
  extensionUri: vscode.Uri,
  preferredId?: string
): Promise<Exporter | undefined> {
  const preferred = preferredId ?? setting<string>("defaultExporter");
  if (preferred) {
    return getExporter(extensionUri, preferred);
  }
  const picked = await vscode.window.showQuickPick(
    listExporters(extensionUri).map((e) => ({ label: e.name, description: e.id, exporter: e })),
    { placeHolder: tHost("exportChooseTarget") }
  );
  return picked?.exporter;
}

function stemOfName(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot) : name;
}

function safeName(name: string): string {
  return name.replace(/[^\w.-]+/g, "-").replace(/^[.-]+|[.-]+$/g, "") || "report";
}



function ambiguityMessage(candidate: {
  id: string;
  ambiguous?: { rpts: vscode.Uri; sealed: vscode.Uri };
}): string {
  const both = candidate.ambiguous as { rpts: vscode.Uri; sealed: vscode.Uri };
  return ambiguityText(
    candidate.id,
    both.rpts.fsPath,
    both.sealed.fsPath,
    workspaceRoot()?.fsPath
  );
}

/**
 * Completes a single-path classification with the sealed-sibling check: the
 * working set stores one URI, but `orders.rpts` + `orders.rptz` in the same
 * parent is still the same id in two forms (loud ambiguity, rptz §9).
 */
async function detectSealedAmbiguity(
  candidate: ReportsetCandidate
): Promise<ReportsetCandidate> {
  if (candidate.ambiguous) {
    return candidate;
  }
  if (candidate.form === "sealed" && candidate.sealed) {
    const rpts = vscode.Uri.joinPath(candidate.root, `${candidate.id}.rpts`);
    if (await fileExists(rpts)) {
      return {
        ...candidate,
        ambiguous: { rpts, sealed: candidate.sealed },
      };
    }
    const folderName = candidate.root.path.split("/").pop() ?? "";
    if (candidate.id === folderName) {
      for (const legacyName of [IR_FILENAME, LEGACY_IR_FILENAME]) {
        const legacy = vscode.Uri.joinPath(candidate.root, legacyName);
        if (await fileExists(legacy)) {
          return {
            ...candidate,
            ambiguous: { rpts: legacy, sealed: candidate.sealed },
          };
        }
      }
    }
    return candidate;
  }
  const sealedDir =
    candidate.form === "container"
      ? vscode.Uri.joinPath(candidate.root, "..")
      : candidate.root;
  const sealed = vscode.Uri.joinPath(sealedDir, `${candidate.id}.rptz`);
  if (await fileExists(sealed)) {
    return {
      ...candidate,
      sealed,
      ambiguous: {
        rpts: candidate.manifest ?? candidate.root,
        sealed,
      },
    };
  }
  return candidate;
}

/** Resolves the reportset a command acts on: explicit arg → working set →
 * the workspace-root reportset (or the only reportset in the workspace). */
async function resolveReportsetRef(
  context: vscode.ExtensionContext,
  arg?: ReportsetEntry | ReportsetRef
): Promise<ReportsetRef | undefined> {
  if (arg) {
    const candidate = arg as ReportsetEntry;
    if (candidate.error) {
      throw new Error(candidate.error);
    }
    if (candidate.ambiguous) {
      throw new Error(ambiguityMessage(candidate));
    }
    return arg;
  }
  const stored = await workingReportset(context);
  if (stored) {
    const root = workspaceRoot();
    const candidates = root ? classifyReportsetUris([stored], root) : [];
    let candidate = candidates[0];
    if (candidate?.error) {
      throw new Error(candidate.error);
    }
    if (candidate) {
      candidate = await detectSealedAmbiguity(candidate);
      if (candidate.ambiguous) {
        throw new Error(ambiguityMessage(candidate));
      }
      return candidate;
    }
  }
  const root = workspaceRoot();
  if (!root) {
    return undefined;
  }
  const candidates = await scanReportsetCandidates();
  const rootCandidates = candidates.filter((candidate) =>
    isWorkspaceRootReportset(candidate, root)
  );
  if (rootCandidates.length === 1) {
    if (rootCandidates[0].error) {
      throw new Error(rootCandidates[0].error);
    }
    if (rootCandidates[0].ambiguous) {
      throw new Error(ambiguityMessage(rootCandidates[0]));
    }
    return rootCandidates[0];
  }
  if (candidates.length === 1) {
    if (candidates[0].error) {
      throw new Error(candidates[0].error);
    }
    if (candidates[0].ambiguous) {
      throw new Error(ambiguityMessage(candidates[0]));
    }
    return candidates[0];
  }
  return undefined;
}

interface LoadedForCommand {
  ref?: ReportsetRef;
  ir: ProjectIR;
  /** Original workspace IR before `modelRef` materialization. */
  sourceIr?: ProjectIR;
  /** `true` when the source IR carried project `modelRef`s. */
  linked?: boolean;
  assets: Record<string, string>;
  sampleData?: unknown;
  /** The reportset's own sample-data.json (excludes project fallback). */
  ownSampleData?: unknown;
  /** Exact manifest text (file/container/sealed) — preserved for v2 packs. */
  manifestText?: string;
  migrated: boolean;
  /** `true` when the IR/assets come from the live designer (canonical text). */
  live: boolean;
}

function projectFolderOf(ref: ReportsetRef): string {
  return projectFolderForRef({
    id: ref.id,
    form: ref.form,
    rootPath: ref.root.fsPath,
  });
}

function workspaceRootOf(ref: ReportsetRef): string {
  return workspaceRoot()?.fsPath ?? ref.root.fsPath;
}

function logProjectDiagnostics(
  where: string,
  diagnostics: ProjectDiagnostic[]
): void {
  for (const entry of diagnostics) {
    DesignerPanel.log?.appendLine(
      redactForLog(
        `rpt-studio ${where} ${entry.code} ${entry.path ?? ""}: ${entry.message}`
      )
    );
  }
}

function notifyProjectDiagnostics(
  ref: ReportsetRef | undefined,
  diagnostics: ProjectDiagnostic[]
): void {
  if (diagnostics.length === 0) {
    return;
  }
  void vscode.window.showWarningMessage(
    tHost("modelRefProblems", {
      reportset: ref?.id ?? "",
      count: diagnostics.length,
      message: diagnostics[0]?.message ?? "",
    })
  );
}

/** Materializes project `modelRef`s for preview/export/runtime/validation. */
function materializeForRef(
  ir: ProjectIR,
  ref: ReportsetRef | undefined,
  where: string,
  notify = false
): {
  ir: ProjectIR;
  sourceIr: ProjectIR;
  linked: boolean;
  errors: ProjectDiagnostic[];
} {
  if (!ref) {
    return { ir, sourceIr: ir, linked: false, errors: [] };
  }
  const linked = hasModelRefs(ir);
  const materialized = materializeReportModels(
    ir,
    projectFolderOf(ref),
    workspaceRootOf(ref)
  );
  if (materialized.errors.length > 0) {
    logProjectDiagnostics(where, materialized.errors);
    if (notify) {
      notifyProjectDiagnostics(ref, materialized.errors);
    }
  }
  return {
    ir: materialized.ir,
    sourceIr: ir,
    linked,
    errors: materialized.errors,
  };
}

/** D021 sample precedence for commands: report override > project sample. */
function effectiveSampleForRef(
  ref: ReportsetRef | undefined,
  reportSample: unknown,
  where: string
): unknown {
  if (!ref) {
    return reportSample;
  }
  const selection = sampleDataForReportset(
    projectFolderOf(ref),
    reportSample,
    undefined,
    workspaceRootOf(ref)
  );
  if (selection.error) {
    logProjectDiagnostics(where, [selection.error]);
  }
  if (selection.origin === "report" || selection.origin === "project") {
    return selection.data;
  }
  return undefined;
}

/** The live state of one ref, active view or background document. */
function liveDocumentState(ref: ReportsetRef): {
  ir: ProjectIR;
  sourceIr?: ProjectIR;
  linked?: boolean;
  assets: Record<string, string>;
  sampleData?: unknown;
  ownSampleData?: unknown;
  manifestText?: string;
  migrated: boolean;
  live: true;
} | undefined {
  const designer = DesignerPanel.current;
  if (designer?.isOn(ref)) {
    return {
      ir: designer.latestIr(),
      sourceIr: designer.workspaceIr(),
      linked: designer.linkedModelRefs(),
      assets: designer.assetsMap(),
      sampleData: designer.sampleDataValue(),
      ownSampleData: designer.ownSampleData(),
      migrated: false,
      live: true,
    };
  }
  const document = DesignerEditorProvider.current?.documentFor(ref);
  if (!document) {
    return undefined;
  }
  const linked = document.hasLinkedModelRefs();
  return {
    ir: document.ir,
    sourceIr: document.sourceIr,
    linked,
    assets: document.assets,
    sampleData: document.sampleData ?? document.projectSample,
    ownSampleData: document.sampleData,
    manifestText:
      document.dirty || document.migrated || linked
        ? undefined
        : document.manifestText,
    migrated: document.migrated,
    live: true,
  };
}

/** Loads the IR + assets a command renders/exports, preferring the live
 * designer state when it edits the same reportset. */
async function loadForCommand(
  context: vscode.ExtensionContext,
  arg?: ReportsetEntry | ReportsetRef
): Promise<LoadedForCommand | undefined> {
  const explicitRef = arg ? await resolveReportsetRef(context, arg) : undefined;
  if (!explicitRef) {
    const active = DesignerPanel.current?.sourceReportset();
    const live = active ? liveDocumentState(active) : undefined;
    if (active && live) {
      return { ref: active, ...live };
    }
  }
  const ref = explicitRef ?? (await resolveReportsetRef(context));
  if (ref) {
    const live = liveDocumentState(ref);
    if (live) {
      return { ref, ...live };
    }
    const loaded = await loadReportset(ref);
    if (loaded.migrated) {
      void vscode.window.showInformationMessage(migratedText());
    }
    const materialized = materializeForRef(loaded.ir, ref, "command", true);
    return {
      ref,
      ir: materialized.ir,
      sourceIr: materialized.sourceIr,
      linked: materialized.linked,
      assets: loaded.assets,
      sampleData: effectiveSampleForRef(ref, loaded.sampleData, "command"),
      ownSampleData: loaded.sampleData,
      manifestText: materialized.linked ? undefined : loaded.manifestText,
      migrated: loaded.migrated,
      live: false,
    };
  }
  const ir = await loadIr();
  if (!ir) {
    return undefined;
  }
  const root = workspaceRoot();
  if (root) {
    const fallbackRef: ReportsetRef = {
      id: "report",
      form: "file",
      root,
      manifest: vscode.Uri.joinPath(root, IR_FILENAME),
    };
    const materialized = materializeForRef(ir, fallbackRef, "command", true);
    return {
      ref: fallbackRef,
      ir: materialized.ir,
      sourceIr: materialized.sourceIr,
      linked: materialized.linked,
      assets: {},
      sampleData: effectiveSampleForRef(fallbackRef, undefined, "command"),
      ownSampleData: undefined,
      migrated: true,
      live: false,
    };
  }
  return { ir, assets: {}, migrated: true, live: false };
}

/** The current state of one ref, preferring the live designer when it edits
 * that exact reportset. */
async function loadRefState(ref: ReportsetRef): Promise<{
  ir: ProjectIR;
  sourceIr?: ProjectIR;
  linked?: boolean;
  assets: Record<string, string>;
  sampleData?: unknown;
  ownSampleData?: unknown;
  manifestText?: string;
  migrated: boolean;
  live: boolean;
}> {
  const live = liveDocumentState(ref);
  if (live) {
    return live;
  }
  const loaded = await loadReportset(ref);
  const materialized = materializeForRef(loaded.ir, ref, "command", true);
  return {
    ir: materialized.ir,
    sourceIr: materialized.sourceIr,
    linked: materialized.linked,
    assets: loaded.assets,
    sampleData: effectiveSampleForRef(ref, loaded.sampleData, "command"),
    ownSampleData: loaded.sampleData,
    manifestText: materialized.linked ? undefined : loaded.manifestText,
    migrated: loaded.migrated,
    live: false,
  };
}

async function exportAs(
  context: vscode.ExtensionContext,
  projectConfig: ProjectConfigService,
  arg?: ProjectIR | ReportsetEntry
): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  let ir: ProjectIR | undefined;
  let loaded: LoadedForCommand | undefined;
  if (arg && !isReportsetEntry(arg)) {
    ir = materializeForRef(
      arg,
      DesignerPanel.current?.sourceReportset(),
      "export",
      true
    ).ir;
  } else {
    try {
      loaded = await loadForCommand(context, arg);
      ir = loaded?.ir;
    } catch (err) {
      void showError("errorPrefixed", {
        message: err instanceof Error ? err.message : String(err),
      });
      return;
    }
  }
  if (!ir) {
    void showWarning("noReportsetPublish");
    return;
  }
  const ref = DesignerPanel.current?.sourceReportset() ?? loaded?.ref;
  const effective = ref
    ? projectConfig.effectiveConfig(ref.manifest ?? ref.root)
    : projectConfig.effectiveConfigForFolder(root);
  const config = effective.config;
  const exporter = await pickExporter(
    context.extensionUri,
    config?.export.defaultExporter
  );
  if (!exporter) {
    return;
  }
  const startedAt = Date.now();
  try {
    const outDir = vscode.Uri.joinPath(
      root,
      config?.export.outDir ?? "export",
      exporter.id
    );
    const files = await exportOne(
      ir,
      exporter,
      outDir,
      {
        razorNamespace:
          config?.export.razorNamespace ?? setting<string>("razorModelNamespace"),
      }
    );
    logEvent("info", "export", () => ({
      exporter: exporter.id,
      files: files.length,
      ms: Date.now() - startedAt,
    }));
    // D017 / WP31: the export result offers the two first-class actions.
    const primary = primaryExportedFile(files);
    const openFolder = actionOpenFolder();
    const openFile = actionOpenFile();
    const choice = await vscode.window.showInformationMessage(
      exportDoneText(files.length, outDir.fsPath, root.fsPath),
      openFolder,
      ...(primary ? [openFile] : [])
    );
    if (choice === openFolder) {
      await vscode.env.openExternal(outDir);
    } else if (choice === openFile && primary) {
      await vscode.window.showTextDocument(
        vscode.Uri.file(exportedFilePath(outDir.fsPath, primary))
      );
    }
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    logEvent("warn", "export.failed", () => ({
      exporter: exporter.id,
      error: message,
      ms: Date.now() - startedAt,
    }));
    void showError("exportFailed", { message });
  }
}

async function runImport(
  context: vscode.ExtensionContext,
  importer: Importer,
  filters: { [name: string]: string[] },
  kindLabel: string,
  fallbackName: string
): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  const pick = await vscode.window.showOpenDialog({
    canSelectMany: false,
    filters,
    openLabel: tHost("actionImport"),
  });
  const file = pick?.[0];
  if (!file) {
    return;
  }
  const bytes = await vscode.workspace.fs.readFile(file);
  const sourceName = file.path.split("/").pop() ?? fallbackName;
  const startedAt = Date.now();
  logEvent("info", "import.started", () => ({
    importer: importer.id,
    source: sourceName,
  }));
  let result: ImportResult;
  try {
    result = await importOne(importer, new Uint8Array(bytes), sourceName);
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    logEvent("warn", "import.failed", () => ({
      importer: importer.id,
      source: sourceName,
      error: message,
      ms: Date.now() - startedAt,
    }));
    void showError("importFailed", { message });
    return;
  }
  // New reportsets use the canonical file form inside their own project
  // folder (`<stem>/<stem>.rpts`); the legacy root `report.rpts` is never
  // written again (rpts-v2 §2.1).
  let stem = safeName(stemOfName(sourceName));
  if (stem === "report") {
    stem = "report-import";
    void vscode.window.showInformationMessage(
      tHost("importReservedStem")
    );
  }
  const projectDir = vscode.Uri.joinPath(root, stem);
  const target = vscode.Uri.joinPath(projectDir, `${stem}.rpts`);
  const conflict = await canonicalConflict(projectDir, stem);
  if (conflict) {
    logEvent("warn", "import.failed", () => ({
      importer: importer.id,
      source: sourceName,
      reason: "conflict",
      error: conflict,
      ms: Date.now() - startedAt,
    }));
    void showRecoveryError(conflict, ["newReportset", "runDiagnostics"]);
    return;
  }
  const legacyTargets = [
    vscode.Uri.joinPath(projectDir, IR_FILENAME),
    vscode.Uri.joinPath(root, IR_FILENAME),
    vscode.Uri.joinPath(root, LEGACY_IR_FILENAME),
  ];
  const hasCurrent = await fileExists(target);
  // Re-import decisions (D014 / WP12): the previous file's decisions replay
  // when their occurrence returns; orphans stay in the ledger.
  let previous: ProjectIR | undefined;
  for (const previousFile of [target, ...legacyTargets]) {
    previous = (await loadIrFrom(previousFile)) ?? previous;
    if (previous) {
      break;
    }
  }
  const previousDecisions: IrLossDecision[] = previous?.decisions ?? [];
  if (previousDecisions.length) {
    result.ir = reapplyLossDecisions(result.ir, previousDecisions);
  }
  if (hasCurrent) {
    const overwrite = await vscode.window.showWarningMessage(
      tHost("importOverwritePrompt", { path: `${stem}/${stem}.rpts` }),
      { modal: true },
      tHost("actionOverwrite")
    );
    if (overwrite !== tHost("actionOverwrite")) {
      logEvent("info", "import.finished", () => ({
        importer: importer.id,
        source: sourceName,
        cancelled: true,
        ms: Date.now() - startedAt,
      }));
      return;
    }
  }
  await vscode.workspace.fs.createDirectory(projectDir);
  await vscode.workspace.fs.writeFile(
    target,
    Buffer.from(canonicalIrText(result.ir), "utf8")
  );
  // WP12: loss-ledger.md is the deterministic projection of losses + decisions
  // (assets as sha256/media type/length, never base64 or a password).
  await writeLossLedgerTo(projectDir, result.ir);
  // WP2: import-report.json is the import's loss ledger (docs/FORMAT.md).
  const losses = result.ir.losses ?? [];
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(projectDir, "import-report.json"),
    Buffer.from(JSON.stringify(losses, null, 2), "utf8")
  );
  const ref: ReportsetRef = { id: stem, form: "file", root: projectDir, manifest: target };
  await setWorkingReportset(context, target);
  logEvent("info", "import.finished", () => ({
    importer: importer.id,
    source: sourceName,
    reportset: stem,
    losses: losses.length,
    ms: Date.now() - startedAt,
  }));
  if (losses.length === 0) {
    void vscode.window.showInformationMessage(
      tHost("importDoneClean", { source: sourceName })
    );
  } else {
    const detail = losses
      .slice(0, 8)
      .map((l) => `[${l.catalogId}] ${l.message ?? l.sourceRef}`)
      .join("\n");
    const openReport = actionOpenImportReport();
    const showLosses = tHost("actionOpenLosses");
    const open = await vscode.window.showWarningMessage(
      tHost("importDoneWithLosses", { source: sourceName, count: losses.length }),
      { modal: true, detail },
      openReport,
      showLosses
    );
    if (open === openReport) {
      await vscode.window.showTextDocument(
        vscode.Uri.joinPath(projectDir, "import-report.json")
      );
    } else if (open === showLosses) {
      await runRecovery("openLosses");
    }
  }
  await openDesignerForRef(context, ref);
}

async function importAssisted(context: vscode.ExtensionContext): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  const pick = await vscode.window.showOpenDialog({
    canSelectMany: false,
    filters: {
      "Legacy reports": ["rpt", "rdl", "jrxml", "rptdesign", "frx", "mrt", "repx"],
    },
    openLabel: tHost("actionImport"),
  });
  const file = pick?.[0];
  if (!file) {
    return;
  }
  const bytes = new Uint8Array(await vscode.workspace.fs.readFile(file));
  const sourceName = file.path.split("/").pop() ?? "report.rpt";
  const importerId = importerForSource(sourceName);
  if (!importerId) {
    void showError("importFailed", { message: `unsupported file ${sourceName}` });
    return;
  }
  let stem = safeName(stemOfName(sourceName));
  if (stem === "report") {
    stem = "report-import";
  }
  const projectDir = vscode.Uri.joinPath(root, stem);
  const target = vscode.Uri.joinPath(projectDir, `${stem}.rpts`);
  const conflict = await canonicalConflict(projectDir, stem);
  if (conflict) {
    void showRecoveryError(conflict, ["newReportset", "runDiagnostics"]);
    return;
  }
  if (await fileExists(target)) {
    const overwrite = await vscode.window.showWarningMessage(
      tHost("importOverwritePrompt", { path: `${stem}/${stem}.rpts` }),
      { modal: true },
      tHost("actionOverwrite")
    );
    if (overwrite !== tHost("actionOverwrite")) {
      return;
    }
  }
  const config = vscode.workspace.getConfiguration("rpt-studio");
  const providerKind = String(config.get<string>("ai.provider", "heuristic")).toLowerCase();
  const baseUrl = config.get<string>("ai.baseUrl", "http://127.0.0.1:8080/v1");
  const model = config.get<string>("ai.model", "qwen3.8-27b");
  const maxRounds = Math.max(1, Math.min(20, config.get<number>("ai.maxRounds", 4)));
  const layoutTool = (config.get<string>("ai.layoutTool", "") ?? "").trim();
  const modelProvider = new OpenAiCompatibleProvider({ baseUrl, model });
  const provider =
    providerKind === "openai" || providerKind === "openai-compatible" || providerKind === "llm"
      ? modelProvider
      : providerKind === "heuristic+openai" || providerKind === "auto"
        ? new HeuristicThenModelProvider(modelProvider)
        : createHeuristicProvider();
  const layoutCheck =
    layoutTool && importerId === "crystal"
      ? (ir: ProjectIR, round: number): LayoutCheckResult | undefined => {
          const candidate = path.join(
            os.tmpdir(),
            `rpt-studio-ai-${process.pid}-${round}.rpts`
          );
          try {
            fs.writeFileSync(candidate, JSON.stringify(ir), "utf8");
            const run = spawnSync(
              layoutTool,
              ["--original", file.fsPath, "--converted", candidate, "--json"],
              { encoding: "utf8", timeout: 180_000, maxBuffer: 16 * 1024 * 1024 }
            );
            if (run.status !== 0) {
              return undefined;
            }
            const parsed = JSON.parse(run.stdout) as {
              score: number;
              verdict: string;
              metrics?: Record<string, number>;
              issues?: unknown[];
            };
            return {
              score: parsed.score,
              verdict: parsed.verdict,
              missingTexts: parsed.metrics?.missingTexts,
              extraTexts: parsed.metrics?.extraTexts,
              movedTexts: parsed.metrics?.movedTexts,
              missingGeometry: parsed.metrics?.missingGeometry,
              extraGeometry: parsed.metrics?.extraGeometry,
              issues: (parsed.issues ?? [])
                .slice(0, 12)
                .map((issue) => JSON.stringify(issue)),
            };
          } catch {
            return undefined;
          } finally {
            try {
              fs.unlinkSync(candidate);
            } catch {
              // best effort cleanup
            }
          }
        }
      : undefined;
  let result: Awaited<ReturnType<typeof runAssistedImport>>;
  try {
    result = await vscode.window.withProgress(
      {
        location: vscode.ProgressLocation.Notification,
        title: tHost("aiImportProgress", { source: sourceName }),
        cancellable: false,
      },
      () =>
        runAssistedImport({
          bytes,
          sourceName,
          reportId: stem,
          importerId,
          provider,
          maxRounds,
          layoutCheck,
          log: (event, data) => {
            if (event === "ai.round.accepted") {
              const fields: Record<string, string | number | boolean | null | undefined> = {};
              for (const [key, value] of Object.entries(data ?? {})) {
                fields[key] =
                  typeof value === "string" ||
                  typeof value === "number" ||
                  typeof value === "boolean" ||
                  value == null
                    ? (value as string | number | boolean | null | undefined)
                    : JSON.stringify(value);
              }
              logEvent("info", "ai.round", fields);
            }
          },
        })
    );
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    logEvent("warn", "ai.import.failed", () => ({ source: sourceName, error: message }));

    void showError("aiImportFailed", { message });
    return;
  }
  await vscode.workspace.fs.createDirectory(projectDir);
  await vscode.workspace.fs.writeFile(target, Buffer.from(result.text, "utf8"));
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(projectDir, "loss-ledger.md"),
    Buffer.from(result.ledger, "utf8")
  );
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(projectDir, "import-report.json"),
    Buffer.from(JSON.stringify(result.ir.losses ?? [], null, 2), "utf8")
  );
  const reportPath = vscode.Uri.joinPath(projectDir, "ai-import-report.json");
  await vscode.workspace.fs.writeFile(
    reportPath,
    Buffer.from(JSON.stringify(result.report, null, 2), "utf8")
  );
  const ref: ReportsetRef = { id: stem, form: "file", root: projectDir, manifest: target };
  await setWorkingReportset(context, target);
  logEvent("info", "ai.import.finished", () => ({
    source: sourceName,
    reportset: stem,
    rounds: result.report.rounds.length,
    resolved: result.report.resolvedLosses.length,
    openLosses: result.report.remainingOpenLosses.length,
  }));
  const openReport = tHost("aiImportOpenReport");
  const choice = await vscode.window.showInformationMessage(
    tHost("aiImportDone", {
      source: sourceName,
      rounds: result.report.rounds.length,
      resolved: result.report.resolvedLosses.length,
      open: result.report.remainingOpenLosses.length,
    }),
    openReport
  );
  if (choice === openReport) {
    await vscode.window.showTextDocument(reportPath);
  }
  await openDesignerForRef(context, ref);
}

async function bundleRuntime(
  context: vscode.ExtensionContext,
  projectConfig: ProjectConfigService
): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  let loaded: LoadedForCommand | undefined;
  try {
    loaded = await loadForCommand(context);
  } catch (err) {
    void showError("errorPrefixed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  const ir = loaded?.ir;
  if (!ir) {
    void showWarning("noReportsetPublish");
    return;
  }
  let assets: Awaited<ReturnType<typeof bundleRuntimeAssets>>;
  const startedAt = Date.now();
  try {
    assets = await bundleRuntimeAssets(context.extensionUri, ir);
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    logEvent("warn", "export.failed", () => ({
      exporter: "runtime-bundle",
      error: message,
      ms: Date.now() - startedAt,
    }));
    void showError("runtimeNotBuilt", { message });
    return;
  }
  let templateText: string;
  let sealed: Uint8Array;
  try {
    // `template.rpts` and the sealed `template.rptz` must be the same bytes:
    // preserve an unedited v2 manifest exactly, canonicalize a live/migrated one.
    const manifestText = manifestTextForPack(
      loaded && loaded.manifestText !== undefined
        ? { migrated: loaded.migrated, manifestText: loaded.manifestText }
        : undefined,
      !!loaded?.live
    );
    templateText = manifestText ?? canonicalIrText(ir);
    const ref: ReportsetRef =
      loaded?.ref ??
      ({ id: "report", form: "file", root, manifest: vscode.Uri.joinPath(root, IR_FILENAME) } as ReportsetRef);
    sealed = await packReportsetToBytes(
      ref,
      ir,
      loaded?.assets ?? {},
      loaded?.sampleData,
      templateText
    );
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    logEvent("warn", "export.failed", () => ({
      exporter: "runtime-bundle",
      error: message,
      ms: Date.now() - startedAt,
    }));
    void showError("runtimeBundleFailed", { message });
    return;
  }
  const outDir = vscode.Uri.joinPath(
    root,
    projectConfig.effectiveConfig(
      loaded?.ref?.manifest ?? loaded?.ref?.root ?? root
    ).config?.bundle.outDir ?? "export/runtime"
  );
  const bundleConfig = projectConfig.effectiveConfig(
    loaded?.ref?.manifest ?? loaded?.ref?.root ?? root
  ).config;
  const pagedjsUrl =
    bundleConfig?.bundle.pagedjs === "cdn" ? PAGEDJS_CDN : "./paged.polyfill.js";
  const fileCount = await writeRuntimeBundle(outDir, {
    ir,
    assets,
    reportsetAssets: loaded?.assets ?? {},
    sampleData: loaded?.sampleData ?? assets.sampleData,
    templateText,
    sealed,
    pagedjsUrl,
  });
  await vscode.commands.executeCommand("revealInExplorer", outDir);
  logEvent("info", "export", () => ({
    exporter: "runtime-bundle",
    files: fileCount,
    ms: Date.now() - startedAt,
  }));
  void vscode.window.showInformationMessage(tHost("runtimeBundleDone"));
}

function importCrystal(context: vscode.ExtensionContext): Promise<void> {
  return runImport(
    context,
    createCrystalImporter(context.extensionUri),
    { [tHost("importFilterCrystal")]: ["rpt"] },
    "Crystal report",
    "report.rpt"
  );
}

function importRdl(context: vscode.ExtensionContext): Promise<void> {
  return runImport(
    context,
    createRdlImporter(context.extensionUri),
    { [tHost("importFilterRdl")]: ["rdl"] },
    "SSRS report",
    "report.rdl"
  );
}

function importJrxml(context: vscode.ExtensionContext): Promise<void> {
  return runImport(
    context,
    createJrxmlImporter(context.extensionUri),
    { [tHost("importFilterJrxml")]: ["jrxml"] },
    "JasperReports report",
    "report.jrxml"
  );
}

function importBirt(context: vscode.ExtensionContext): Promise<void> {
  return runImport(
    context,
    createBirtImporter(context.extensionUri),
    { [tHost("importFilterBirt")]: ["rptdesign"] },
    "BIRT report design",
    "report.rptdesign"
  );
}

function importFrx(context: vscode.ExtensionContext): Promise<void> {
  return runImport(
    context,
    createFrxImporter(context.extensionUri),
    { [tHost("importFilterFrx")]: ["frx"] },
    "FastReport report",
    "report.frx"
  );
}

function importMrt(context: vscode.ExtensionContext): Promise<void> {
  return runImport(
    context,
    createMrtImporter(context.extensionUri),
    { [tHost("importFilterMrt")]: ["mrt"] },
    "Stimulsoft report",
    "report.mrt"
  );
}

function importRepx(context: vscode.ExtensionContext): Promise<void> {
  return runImport(
    context,
    createRepxImporter(context.extensionUri),
    { [tHost("importFilterRepx")]: ["repx"] },
    "DevExpress report layout",
    "report.repx"
  );
}

// ── PR10 support surface ────────────────────────────────────────────────────

/** Reads the last import's loss ledger; never its payloads or source text. */
async function readLastImport(ref: ReportsetRef | undefined): Promise<DiagnosticsImport> {
  if (!ref) {
    return { path: "(none)", available: false, reason: "no active reportset", entries: [] };
  }
  const root = workspaceRoot();
  if (ref.form === "sealed") {
    return {
      path: displayPath(ref.sealed?.fsPath ?? ref.root.fsPath, root?.fsPath),
      available: false,
      reason: "packed reportset — import-report.json is not stored in .rptz",
      entries: [],
    };
  }
  const file = vscode.Uri.joinPath(ref.root, "import-report.json");
  const relative = displayPath(file.fsPath, root?.fsPath);
  try {
    const bytes = await vscode.workspace.fs.readFile(file);
    const parsed = parseImportReport(Buffer.from(bytes).toString("utf8"));
    if (parsed.error) {
      return { path: relative, available: false, reason: parsed.error, entries: [] };
    }
    return {
      path: relative,
      available: true,
      entries: parsed.entries,
      total: parsed.total,
    };
  } catch {
    return { path: relative, available: false, reason: "not found", entries: [] };
  }
}

/**
 * PR10/PR12 diagnostics: versions, OS, toolchain, the active reportset path
 * (no contents), the loss summary, the last import report, the validation/
 * binding findings and the log locations. The same data is copied as a
 * Markdown block and written as a reviewable folder bundle (README, versions,
 * loss summary, binding diagnostics, host log, manifest with hashes). Both are
 * redacted by the shared PR8 helper; there is no report content, sample data or
 * network call. The folder is never uploaded: the user reviews it and decides.
 */
async function diagnosticsCommand(context: vscode.ExtensionContext): Promise<void> {
  const root = workspaceRoot();
  let ref: ReportsetRef | undefined;
  let ir: ProjectIR | undefined;
  let migrated = false;
  let reportsetError: string | undefined;
  try {
    ref = await resolveReportsetRef(context);
    if (ref) {
      const live = liveDocumentState(ref);
      if (live) {
        ir = live.ir;
      } else {
        const loaded = await loadReportset(ref);
        ir = materializeForRef(loaded.ir, ref, "diagnostics").ir;
        migrated = loaded.migrated;
      }
    }
  } catch (err) {
    reportsetError = err instanceof Error ? err.message : String(err);
  }
  let wasmVersions: string | undefined;
  try {
    wasmVersions = supportedFormatVersions(context.extensionUri);
  } catch {
    // The wasm facade is a build artifact; diagnostics stay useful without it.
  }
  const bindings: DiagnosticsBinding[] = [];
  if (ir) {
    try {
      const validation = validateReport(JSON.stringify(ir));
      for (const finding of [...validation.errors, ...validation.warnings]) {
        bindings.push({
          severity: finding.severity,
          code: finding.code,
          message: finding.message,
          path: finding.path,
        });
      }
    } catch (err) {
      // Validation itself failed: record the reason instead of pretending the
      // reportset is clean.
      bindings.push({
        severity: "warning",
        code: "diagnostics.validation",
        message: err instanceof Error ? err.message : String(err),
      });
    }
  }
  const pkg = context.extension.packageJSON as { version?: string };
  const input = {
    generatedAt: new Date().toISOString(),
    extension: {
      name: context.extension.id,
      version: pkg.version ?? "unknown",
    },
    vscode: { version: vscode.version, language: vscode.env.language },
    os: { platform: os.platform(), release: os.release(), arch: process.arch },
    toolchain: {
      node: process.versions.node,
      electron: process.versions.electron,
      chrome: process.versions.chrome,
      v8: process.versions.v8,
      wasmFormatVersions: wasmVersions,
    },
    workspace: {
      folders: vscode.workspace.workspaceFolders?.length ?? 0,
      name: vscode.workspace.workspaceFolders?.[0]?.name,
    },
    reportset: ref
      ? {
          id: ref.id,
          form: ref.form,
          path: displayPath(
            ref.manifest?.fsPath ?? ref.sealed?.fsPath ?? ref.root.fsPath,
            root?.fsPath
          ),
          schemaVersion: ir?.schemaVersion,
          layout: ir?.layout,
          migrated,
        }
      : undefined,
    reportsetError,
    losses: (ir?.losses ?? []).map((loss) => ({
      catalogId: loss.catalogId,
      status: loss.status,
      sourceRef: loss.sourceRef,
      message: loss.message,
    })),
    decisions: ir?.decisions?.length ?? 0,
    lastImport: await readLastImport(ref),
    logs: {
      outputChannel: "rpt-studio",
      logFolder: context.logUri.fsPath,
      storageFolder: context.globalStorageUri.fsPath,
      developerTools: "Help → Toggle Developer Tools → Console",
    },
  };
  const report = diagnosticsMarkdown(input);
  const bundle = diagnosticsBundle({
    ...input,
    logLines: activeLogger()?.snapshot() ?? [],
    bindings,
  });
  let bundleFolder: vscode.Uri | undefined;
  try {
    bundleFolder = vscode.Uri.joinPath(
      context.globalStorageUri,
      "diagnostics",
      bundle.folderName
    );
    await vscode.workspace.fs.createDirectory(bundleFolder);
    for (const file of bundle.files) {
      await vscode.workspace.fs.writeFile(
        vscode.Uri.joinPath(bundleFolder, file.name),
        Buffer.from(file.text, "utf8")
      );
    }
    logEvent("info", "diagnostics.bundle", () => ({
      folder: bundle.folderName,
      files: bundle.files.length,
    }));
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    logEvent("warn", "diagnostics.failed", () => ({ error: message }));
    void showError("diagnosticsBundleFailed", { message });
    bundleFolder = undefined;
  }
  await vscode.env.clipboard.writeText(report);
  const document = await vscode.workspace.openTextDocument({
    content: report,
    language: "markdown",
  });
  await vscode.window.showTextDocument(document, { preview: true });
  const openFolder = tHost("actionOpenDiagnosticsFolder");
  const copy = tHost("actionCopyDiagnostics");
  const logs = tHost("actionOpenLogFolder");
  const choice = await vscode.window.showInformationMessage(
    bundleFolder
      ? tHost("diagnosticsBundleWritten", { path: bundleFolder.fsPath })
      : tHost("diagnosticsCopied"),
    ...(bundleFolder ? [openFolder] : []),
    copy,
    logs
  );
  if (bundleFolder && choice === openFolder) {
    await vscode.commands.executeCommand("revealFileInOS", bundleFolder);
  } else if (choice === copy) {
    await vscode.env.clipboard.writeText(report);
  } else if (choice === logs) {
    try {
      await vscode.commands.executeCommand("revealFileInOS", context.logUri);
    } catch {
      // The log folder is also printed in the bundle.
    }
  }
}

async function loadWorkingIr(context: vscode.ExtensionContext): Promise<ProjectIR | undefined> {
  try {
    const ref = await resolveReportsetRef(context);
    if (ref) {
      const loaded = await loadReportset(ref);
      return materializeForRef(loaded.ir, ref, "working").ir;
    }
  } catch {
    // Ambiguity/form errors surface from the commands that act on the
    // reportset; the derived views simply stay empty.
  }
  return loadIr();
}

/**
 * WP28: opens an existing reportset in the custom editor (all four forms;
 * a legacy save promotes and the provider reopens the canonical resource).
 */
async function openDesignerForRef(
  context: vscode.ExtensionContext,
  ref: ReportsetRef
): Promise<void> {
  await setWorkingReportset(context, reportsetPath(ref));
  await vscode.commands.executeCommand(
    "vscode.openWith",
    reportsetPath(ref),
    DESIGNER_VIEW_TYPE
  );
}

/** Opens a reportset in the designer (refuses ambiguity loudly). */
async function openReportset(
  context: vscode.ExtensionContext,
  entry?: ReportsetEntry
): Promise<void> {
  if (!entry) {
    return;
  }
  if (entry.error) {
    void showError("errorPrefixed", { message: entry.error });
    return;
  }
  if (entry.ambiguous) {
    const choice = await vscode.window.showErrorMessage(
      ambiguityMessage(entry),
      tHost("actionResolve")
    );
    if (choice === tHost("actionResolve")) {
      await vscode.commands.executeCommand(
        "rpt-studio.resolveReportsetAmbiguity",
        entry
      );
    }
    return;
  }
  let loaded: Awaited<ReturnType<typeof loadReportset>>;
  try {
    loaded = await loadReportset(entry);
  } catch (err) {
    void showError("reportsetOpenFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  if (loaded.migrated) {
    void vscode.window.showInformationMessage(
      migratedText()
    );
  }
  await openDesignerForRef(context, entry);
  void vscode.commands.executeCommand("rpt-studio.refreshReportsets");
}

// ── WP21 reportset commands ─────────────────────────────────────────────────

async function openDesignerCommand(
  context: vscode.ExtensionContext,
  projectConfig: ProjectConfigService,
  arg?: ProjectIR | ReportsetEntry | ReportsetRef
): Promise<void> {
  if (!vscode.workspace.workspaceFolders?.length) {
    void showError("openFolderFirst");
    return;
  }
  if (isReportsetEntry(arg)) {
    await openReportset(context, arg);
    return;
  }
  if (arg && "form" in arg && "root" in arg) {
    const ref = arg as ReportsetRef;
    try {
      const loaded = await loadReportset(ref);
      if (loaded.migrated) {
        void vscode.window.showInformationMessage(
          migratedText()
        );
      }
      await openDesignerForRef(context, ref);
      void vscode.commands.executeCommand("rpt-studio.refreshReportsets");
    } catch (err) {
      void showError("reportsetOpenFailed", {
        message: err instanceof Error ? err.message : String(err),
      });
    }
    return;
  }
  if (arg) {
    const choice = await vscode.window.showInformationMessage(
      tHost("designerNeedsReportset"),
      tHost("actionNewReportset")
    );
    if (choice === tHost("actionNewReportset")) {
      await newReportsetCommand(context, projectConfig);
    }
    return;
  }
  try {
    const ref = await resolveReportsetRef(context);
    if (ref) {
      const loaded = await loadReportset(ref);
      if (loaded.migrated) {
        void vscode.window.showInformationMessage(
          migratedText()
        );
      }
      await openDesignerForRef(context, ref);
      void vscode.commands.executeCommand("rpt-studio.refreshReportsets");
      return;
    }
  } catch (err) {
    void showError("errorPrefixed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  // No reportset yet: the platform-owned editor needs a resource, so the
  // create flow asks for a name first (the old blank panel is retired).
  await newReportsetCommand(context, projectConfig);
}

async function previewPagedCommand(
  context: vscode.ExtensionContext,
  arg?: ProjectIR | ReportsetEntry | ReportsetRef
): Promise<void> {
  if (!vscode.workspace.workspaceFolders?.length) {
    void showError("openFolderFirst");
    return;
  }
  if (arg && !isReportsetEntry(arg) && !("form" in arg)) {
    const materialized = materializeForRef(
      arg as ProjectIR,
      DesignerPanel.current?.sourceReportset(),
      "preview",
      true
    );
    await PreviewPanel.show(
      context.extensionUri,
      materialized.ir,
      DesignerPanel.current?.assetsMap() ?? {},
      DesignerPanel.current?.sampleDataValue()
    );
    return;
  }
  try {
    const loaded = await loadForCommand(
      context,
      arg as ReportsetEntry | ReportsetRef | undefined
    );
    await PreviewPanel.show(
      context.extensionUri,
      loaded?.ir,
      loaded?.assets ?? {},
      loaded?.sampleData
    );
  } catch (err) {
    void showError("errorPrefixed", {
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

async function setWorkingCommand(
  context: vscode.ExtensionContext,
  entry?: ReportsetEntry | ReportsetRef
): Promise<void> {
  if (!entry) {
    return;
  }
  const candidate = entry as ReportsetEntry;
  if (candidate.error) {
    void showError("errorPrefixed", { message: candidate.error });
    return;
  }
  if (candidate.ambiguous) {
    const choice = await vscode.window.showErrorMessage(
      ambiguityMessage(candidate),
      tHost("actionResolve")
    );
    if (choice === tHost("actionResolve")) {
      await vscode.commands.executeCommand("rpt-studio.resolveReportsetAmbiguity", candidate);
    }
    return;
  }
  await setWorkingReportset(context, reportsetPath(entry));
  await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
}

// ── D020 / WP33: image assets ────────────────────────────────────────────────

/** The host-side picker/asset command arguments (the canvas badge or Props). */
function imageAssetArg(arg: unknown): { id?: string; source?: string } {
  if (!arg || typeof arg !== "object") {
    return {};
  }
  const record = arg as Record<string, unknown>;
  return {
    id: typeof record.id === "string" ? record.id : undefined,
    source: typeof record.source === "string" ? record.source : undefined,
  };
}

/** The active designer's custom document (asset writes ride the document). */
function liveDesignerDocument(): DesignerDocument | undefined {
  const designer = DesignerPanel.current;
  if (!designer) {
    return undefined;
  }
  return DesignerEditorProvider.current?.documentFor(designer.sourceReportset());
}

/**
 * Adds the picked image to the reportset and binds it to the target Image
 * block (one `image.source` edit = one undo step). The file form is promoted
 * first (explicit prompt); the sealed form repacks on save; dedupe by content
 * hash reuses the existing asset. D018: an unsupported/oversized pick is a
 * typed error, never a silent no-op.
 */
async function addImageAssetCommand(
  context: vscode.ExtensionContext,
  arg?: unknown
): Promise<void> {
  const designer = DesignerPanel.current;
  if (!designer) {
    void showWarning("assetNoDesigner");
    return;
  }
  const request = imageAssetArg(arg);
  const targetId = request.id ?? designer.selectedImageId();
  if (!targetId) {
    void showWarning("assetSelectImage");
    return;
  }
  const target = findNode(designer.latestIr(), targetId);
  if (!target || target.kind !== "image") {
    void showWarning("assetSelectImage");
    return;
  }
  const picked = await vscode.window.showOpenDialog({
    canSelectMany: false,
    openLabel: tHost("assetChooseTitle"),
    filters: {
      [tHost("assetFilterImages")]: ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"],
      [tHost("assetFilterAll")]: ["*"],
    },
  });
  if (!picked?.length) {
    return;
  }
  const file = picked[0];
  const name = file.fsPath.split(/[\\/]/).pop() ?? "image";
  let bytes: Uint8Array;
  try {
    bytes = await vscode.workspace.fs.readFile(file);
  } catch (err) {
    void showError("assetAddFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  try {
    validateAsset(name, bytes);
  } catch (err) {
    if (err instanceof AssetError) {
      void showError("errorPrefixed", { message: err.message });
      return;
    }
    throw err;
  }

  let ref = designer.sourceReportset();
  let document = liveDesignerDocument();
  if (!document) {
    void showWarning("assetNoDesigner");
    return;
  }
  if (ref.form === "file" || ref.form === "legacy") {
    const confirm = await vscode.window.showWarningMessage(
      promoteForAssetsPrompt(ref.id),
      { modal: true },
      tHost("actionPromote")
    );
    if (confirm !== tHost("actionPromote")) {
      return; // no promotion, no write: the command cancels cleanly
    }
    try {
      DesignerEditorProvider.current?.suppressReconcile(reportsetPath(ref));
      const target = await promoteFileToContainer(
        ref,
        document.workspaceIr(),
        document.assets,
        document.sampleData
      );
      await setWorkingReportset(context, reportsetPath(target));
      await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
      await DesignerEditorProvider.current?.reopenAll(ref, target);
    } catch (err) {
      void showError("assetAddFailed", {
        message: err instanceof Error ? err.message : String(err),
      });
      return;
    }
    const reopened = DesignerPanel.current;
    const reopenedDocument = liveDesignerDocument();
    if (!reopened || !reopenedDocument) {
      return;
    }
    await addAssetToPanel(reopened, reopenedDocument, targetId, name, bytes);
    return;
  }
  await addAssetToPanel(designer, document, targetId, name, bytes);
}

async function addAssetToPanel(
  designer: DesignerPanel,
  document: DesignerDocument,
  targetId: string,
  name: string,
  bytes: Uint8Array
): Promise<void> {
  const ref = designer.sourceReportset();
  let added;
  try {
    added = await addReportsetAsset(ref, designer.assetsMap(), bytes, name);
  } catch (err) {
    void showError("assetAddFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  if (added.created) {
    document.addAsset(added.path, added.assets[added.path]);
  }
  if (!designer.applyImageSource(targetId, added.path)) {
    if (added.created) {
      document.removeAsset(added.path);
    }
    void showWarning("assetSelectImage");
    return;
  }
  if (!added.pdfSafe) {
    void vscode.window.showWarningMessage(
      tHost("assetPdfUnsafe", { format: added.format.toUpperCase() })
    );
  }
  void vscode.window.showInformationMessage(
    tHost(added.created ? "assetAdded" : "assetReused", { path: added.path })
  );
}

/** Reveal the asset file in the OS file manager (container forms only). */
async function revealImageAssetCommand(arg?: unknown): Promise<void> {
  const designer = DesignerPanel.current;
  if (!designer) {
    void showWarning("assetNoDesigner");
    return;
  }
  const request = imageAssetArg(arg);
  const source =
    request.source ??
    (designer.selectedImageId()
      ? findNode(designer.latestIr(), designer.selectedImageId() as string)?.image?.source
      : undefined);
  if (!source || source.startsWith("data:")) {
    void showWarning("assetNoSource");
    return;
  }
  const ref = designer.sourceReportset();
  if (ref.form === "sealed") {
    const choice = await vscode.window.showInformationMessage(
      tHost("assetRevealSealed"),
      tHost("actionUnpackEllipsis")
    );
    if (choice === tHost("actionUnpackEllipsis")) {
      await vscode.commands.executeCommand("rpt-studio.convertToRpts", ref);
    }
    return;
  }
  const uri = vscode.Uri.joinPath(ref.root, source);
  try {
    await vscode.workspace.fs.stat(uri);
  } catch {
    void showWarning("assetNoSource");
    return;
  }
  await vscode.commands.executeCommand("revealFileInOS", uri);
}

/**
 * Deletes one asset from the reportset. A still-referenced asset is refused
 * (D018: no dangling path); the user replaces the image on its blocks first.
 * The sealed form cannot reveal/delete individual entries — unpack first.
 */
async function deleteImageAssetCommand(arg?: unknown): Promise<void> {
  const designer = DesignerPanel.current;
  if (!designer) {
    void showWarning("assetNoDesigner");
    return;
  }
  const request = imageAssetArg(arg);
  const source =
    request.source ??
    (designer.selectedImageId()
      ? findNode(designer.latestIr(), designer.selectedImageId() as string)?.image?.source
      : undefined);
  if (!source || source.startsWith("data:")) {
    void showWarning("assetNoSource");
    return;
  }
  const usedBy = imageNodeIdsForSource(designer.latestIr(), source);
  if (usedBy.length > 0) {
    void showWarning("assetDeleteReferenced", { count: usedBy.length });
    return;
  }
  const ref = designer.sourceReportset();
  if (ref.form === "sealed") {
    const choice = await vscode.window.showInformationMessage(
      tHost("assetRevealSealed"),
      tHost("actionUnpackEllipsis")
    );
    if (choice === tHost("actionUnpackEllipsis")) {
      await vscode.commands.executeCommand("rpt-studio.convertToRpts", ref);
    }
    return;
  }
  const confirm = await vscode.window.showWarningMessage(
    tHost("assetDeletePrompt", { path: source }),
    { modal: true },
    tHost("actionRemove")
  );
  if (confirm !== tHost("actionRemove")) {
    return;
  }
  const document = liveDesignerDocument();
  if (!document) {
    return;
  }
  try {
    await removeReportsetAsset(ref, designer.assetsMap(), source);
    document.removeAsset(source);
  } catch (err) {
    void showError("assetAddFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  void vscode.window.showInformationMessage(tHost("assetDeleted", { path: source }));
}

// ── D020 / WP34: project configuration ───────────────────────────────────────

/** `rpt-studio.createProjectConfig`: write the commented starter at the root. */
async function createProjectConfigCommand(): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  const target = vscode.Uri.joinPath(root, CONFIG_FILE_NAME);
  let exists = false;
  try {
    await vscode.workspace.fs.stat(target);
    exists = true;
  } catch {
    exists = false;
  }
  if (exists) {
    const confirm = await vscode.window.showWarningMessage(
      tHost("configOverwritePrompt", { path: CONFIG_FILE_NAME }),
      { modal: true },
      tHost("actionOverwrite")
    );
    if (confirm !== tHost("actionOverwrite")) {
      return;
    }
  }
  try {
    await vscode.workspace.fs.writeFile(
      target,
      Buffer.from(configTemplate(), "utf8")
    );
    await vscode.window.showTextDocument(target);
    void vscode.window.showInformationMessage(
      tHost("configCreated", { path: CONFIG_FILE_NAME })
    );
  } catch (err) {
    void showError("errorPrefixed", {
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

// ── D020 / WP35: starter wizard ─────────────────────────────────────────────

interface StarterPick extends vscode.QuickPickItem {
  starter?: StarterKind;
}

interface ModelSource {
  model: StarterModel;
  sample?: unknown;
  defaultName: string;
}

function starterDefaults(
  projectConfig: ProjectConfigService,
  root: vscode.Uri
): StarterDefaults {
  const effective = projectConfig.effectiveConfigForFolder(root);
  const config = effective.config;
  return {
    pageSize: config?.defaults.pageSize
      ? irPageSize(config.defaults.pageSize, config.defaults.orientation)
      : undefined,
    margins: config ? configMargins(config) : undefined,
    grid: config?.defaults.grid,
  };
}

async function pickStarterKind(): Promise<StarterKind | undefined> {
  const items: StarterPick[] = [
    {
      label: tHost("starterBlank"),
      description: tHost("starterBlankDescription"),
      starter: "blank",
    },
    {
      label: tHost("starterSample"),
      description: tHost("starterSampleDescription"),
      starter: "sample",
    },
    {
      label: tHost("starterModel"),
      description: tHost("starterModelDescription"),
      starter: "model",
    },
    {
      label: tHost("starterTemplate"),
      description: tHost("starterTemplateDescription"),
      starter: "template",
    },
  ];
  const picked = await vscode.window.showQuickPick(items, {
    placeHolder: tHost("starterPick"),
    matchOnDescription: true,
  });
  return picked?.starter;
}

/** The data-model format of a picked file (extension first, then JSON shape). */
function modelFormatForFile(name: string, text: string): string {
  const lower = name.toLowerCase();
  if (lower.endsWith(".xsd")) {
    return "xsd";
  }
  if (lower.endsWith(".xml")) {
    return "xml";
  }
  if (lower.endsWith(".csv")) {
    return "csv";
  }
  if (lower.endsWith(".tsv")) {
    return "tsv";
  }
  if (lower.includes("dataset")) {
    return "dataset";
  }
  if (lower.includes("schema")) {
    return "json-schema";
  }
  const trimmed = text.trimStart();
  if (trimmed.startsWith("{")) {
    try {
      const parsed = JSON.parse(text) as Record<string, unknown>;
      if (
        parsed &&
        typeof parsed === "object" &&
        ("$schema" in parsed || "properties" in parsed || "type" in parsed)
      ) {
        return "json-schema";
      }
    } catch {
      // not JSON: the core reports the parse failure with its own message
    }
  }
  return "json-sample";
}

const MODEL_FORMAT_KIND: Record<string, string> = {
  "json-schema": "json",
  "json-sample": "json",
  xsd: "xsd",
  xml: "xml",
  csv: "csv",
  tsv: "csv",
  dataset: "dataset",
};

function sourceIdFor(name: string): string {
  const stem = name.replace(/^.*[\\/]/, "").replace(/\.[^.]+$/, "");
  const safe = stem.replace(/[^A-Za-z0-9_-]+/g, "-").replace(/^-+|-+$/g, "");
  return safe || "data";
}

async function importModelFile(
  context: vscode.ExtensionContext,
  file: vscode.Uri
): Promise<ModelSource | undefined> {
  let bytes: Uint8Array;
  try {
    bytes = await vscode.workspace.fs.readFile(file);
  } catch (err) {
    void showError("starterImportFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return undefined;
  }
  const name = file.fsPath.split(/[\\/]/).pop() ?? "model";
  const text = Buffer.from(bytes).toString("utf8");
  const format = modelFormatForFile(name, text);
  try {
    const model = JSON.parse(
      loadImportWasm(context.extensionUri).import_data_model(format, bytes)
    ) as import("./ir").IrDataModel;
    const sourceId = sourceIdFor(name);
    const sourceKind = MODEL_FORMAT_KIND[format] ?? "dataset";
    const sample =
      format === "json-sample"
        ? (JSON.parse(text) as unknown)
        : (JSON.parse(
            loadImportWasm(context.extensionUri).model_sample_data(
              JSON.stringify({
                ...blankIr(),
                dataSources: [{ id: sourceId, kind: sourceKind, model }],
              })
            )
          ) as unknown);
    return {
      model: {
        sourceId,
        kind: sourceKind,
        model,
      },
      sample,
      defaultName: sourceId,
    };
  } catch (err) {
    void showError("starterImportFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return undefined;
  }
}

async function pickModelSource(
  context: vscode.ExtensionContext
): Promise<ModelSource | undefined> {
  const open = DesignerPanel.current?.latestIr();
  const openModel = open?.dataSources.find((source) => !!source.model);
  type Item = vscode.QuickPickItem & { action: "open" | "file" };
  const items: Item[] = [];
  if (openModel?.model) {
    items.push({
      label: tHost("starterUseOpenModel", { id: openModel.id }),
      description: openModel.kind,
      action: "open",
    });
  }
  items.push({ label: tHost("starterImportModel"), action: "file" });
  const picked = await vscode.window.showQuickPick(items, {
    placeHolder: tHost("starterPickModel"),
  });
  if (!picked) {
    return undefined;
  }
  if (picked.action === "open" && openModel?.model) {
    const sample =
      DesignerPanel.current?.sampleDataValue() ??
      (JSON.parse(
        loadImportWasm(context.extensionUri).model_sample_data(JSON.stringify(open))
      ) as unknown);
    return {
      model: {
        sourceId: openModel.id,
        kind: openModel.kind,
        model: openModel.model,
      },
      sample,
      defaultName: openModel.id,
    };
  }
  const pickedFiles = await vscode.window.showOpenDialog({
    canSelectMany: false,
    openLabel: tHost("starterImportModel"),
    filters: {
      [tHost("starterModelFilter")]: ["json", "xsd", "xml", "csv", "tsv"],
      [tHost("assetFilterAll")]: ["*"],
    },
  });
  if (!pickedFiles?.length) {
    return undefined;
  }
  return importModelFile(context, pickedFiles[0]);
}

async function pickSampleFile(
  context: vscode.ExtensionContext
): Promise<ModelSource | undefined> {
  const picked = await vscode.window.showOpenDialog({
    canSelectMany: false,
    openLabel: tHost("starterSample"),
    filters: {
      [tHost("starterSampleFilter")]: ["json"],
      [tHost("assetFilterAll")]: ["*"],
    },
  });
  if (!picked?.length) {
    return undefined;
  }
  return importModelFile(context, picked[0]);
}

interface TemplatePick extends vscode.QuickPickItem {
  file?: vscode.Uri;
}

async function pickTemplate(
  context: vscode.ExtensionContext
): Promise<{ ir: import("./ir").ProjectIR; name: string } | undefined> {
  const folder = vscode.Uri.joinPath(context.extensionUri, "templates", "starters");
  let entries: [string, vscode.FileType][] = [];
  try {
    entries = await vscode.workspace.fs.readDirectory(folder);
  } catch {
    entries = [];
  }
  const items: TemplatePick[] = entries
    .filter(([name, type]) => type === vscode.FileType.File && name.endsWith(".rpts"))
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([name]) => ({
      label: name.replace(/\.rpts$/, ""),
      file: vscode.Uri.joinPath(folder, name),
    }));
  if (items.length === 0) {
    void showWarning("starterNoTemplates");
    return undefined;
  }
  const picked = await vscode.window.showQuickPick(items, {
    placeHolder: tHost("starterPickTemplate"),
  });
  if (!picked?.file) {
    return undefined;
  }
  try {
    const text = Buffer.from(await vscode.workspace.fs.readFile(picked.file)).toString("utf8");
    const migrated = migrateReport(text);
    return { ir: migrated.ir, name: String(picked.label) };
  } catch (err) {
    void showError("starterImportFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return undefined;
  }
}

// ── D020 / WP36: config surfaces ────────────────────────────────────────────

/** `rpt-studio.openBundleFolder`: reveal the configured runtime bundle folder. */
// ── D020 / WP37: verify the runtime bundle ──────────────────────────────────

/**
 * `rpt-studio.verifyRuntimeBundle`: renders the bundle's `template.rpts` with
 * the deterministic sample through the host wasm (HTML + byte-direct PDF) and
 * reports pages/bytes/warnings/errors. A broken template is a structured
 * failure, never a crash.
 */
async function verifyRuntimeBundleCommand(
  context: vscode.ExtensionContext,
  projectConfig: ProjectConfigService
): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  const outDir = vscode.Uri.joinPath(
    root,
    projectConfig.effectiveConfigForFolder(root).config?.bundle.outDir ??
      "export/runtime"
  );
  const templateUri = vscode.Uri.joinPath(outDir, "template.rpts");
  let templateText: string;
  try {
    templateText = Buffer.from(
      await vscode.workspace.fs.readFile(templateUri)
    ).toString("utf8");
  } catch {
    void showError("runtimeVerifyMissing", { path: templateUri.fsPath });
    return;
  }
  // D020 / WP42: the sealed alternative must carry the same manifest.
  // D020 / WP44: and it must render from its own packed assets.
  let sealed: ReturnType<typeof readRuntimeSealed> | undefined;
  try {
    const sealedBytes = await vscode.workspace.fs.readFile(
      vscode.Uri.joinPath(outDir, "template.rptz")
    );
    sealed = readRuntimeSealed(context.extensionUri, sealedBytes);
    if (sealed.manifest !== templateText) {
      void showError("runtimeVerifySealedMismatch");
      return;
    }
  } catch {
    // An absent/unreadable sealed file is reported by the bundle writer; the
    // rpts verification below still runs.
  }
  let data: unknown;
  try {
    data = sampleData(templateText);
  } catch (err) {
    void showError("runtimeVerifyFailed", {
      count: 1,
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  // D020 / WP44: the sample's external images travel in assets.json.
  let assets: Record<string, string> = {};
  try {
    assets = JSON.parse(
      Buffer.from(
        await vscode.workspace.fs.readFile(
          vscode.Uri.joinPath(outDir, "assets.json")
        )
      ).toString("utf8")
    ) as Record<string, string>;
  } catch {
    assets = {};
  }
  let result: ReturnType<typeof verifyRuntimeTemplate>;
  try {
    result = verifyRuntimeTemplate(context.extensionUri, templateText, data, {
      assets,
    });
  } catch (err) {
    void showError("runtimeVerifyFailed", {
      count: 1,
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  let remoteScript = false;
  try {
    const index = Buffer.from(
      await vscode.workspace.fs.readFile(vscode.Uri.joinPath(outDir, "index.html"))
    ).toString("utf8");
    remoteScript = /<script[^>]+src=["']https?:/.test(index);
  } catch {
    remoteScript = false;
  }
  if (result.errors.length > 0) {
    for (const error of result.errors) {
      DesignerPanel.log?.appendLine(
        `rpt-studio verify: ${error.code} ${error.nodeId ?? ""} ${error.message}`
      );
    }
    void showError("runtimeVerifyFailed", {
      count: result.errors.length,
      message: result.errors[0]?.message ?? "",
    });
    return;
  }
  if (sealed) {
    let sealedResult: ReturnType<typeof verifyRuntimeTemplate>;
    try {
      sealedResult = verifyRuntimeTemplate(
        context.extensionUri,
        sealed.manifest,
        sealed.sampleData ?? data,
        { assets: sealed.assets }
      );
    } catch (err) {
      void showError("runtimeVerifySealedFailed", {
        count: 1,
        message: err instanceof Error ? err.message : String(err),
      });
      return;
    }
    if (!sealedResult.ok) {
      for (const error of sealedResult.errors) {
        DesignerPanel.log?.appendLine(
          `rpt-studio verify sealed: ${error.code} ${error.nodeId ?? ""} ${error.message}`
        );
      }
      void showError("runtimeVerifySealedFailed", {
        count: sealedResult.errors.length,
        message: sealedResult.errors[0]?.message ?? "",
      });
      return;
    }
  }
  for (const warning of result.warnings) {
    DesignerPanel.log?.appendLine(
      `rpt-studio verify: warning ${warning.code} ${warning.nodeId ?? ""} ${warning.message}`
    );
  }
  const openFolder = tHost("actionOpenBundleFolder");
  const choice = await vscode.window.showInformationMessage(
    tHost("runtimeVerifyOk", {
      pages: result.pages,
      bytes: result.pdfBytes,
      warnings: result.warnings.length,
    }),
    openFolder
  );
  if (choice === openFolder) {
    await openBundleFolderCommand(projectConfig);
  }
  if (result.warnings.length > 0) {
    void vscode.window.showWarningMessage(
      tHost("runtimeVerifyWarnings", { count: result.warnings.length })
    );
  }
  if (remoteScript) {
    void showWarning("runtimeVerifyRemote");
  }
}

// ── D020 / WP38: build all reportsets ───────────────────────────────────────

/**
 * `rpt-studio.buildAll`: finds the reportsets under `[build] root`, blocks on
 * output-name collisions, then builds each into `export/site/<id>/` (runtime
 * bundle + optional byte-direct PDF) with a cancellable progress and a partial
 * failure summary. A broken reportset is skipped, never a silent omission.
 */
async function buildAllCommand(
  context: vscode.ExtensionContext,
  projectConfig: ProjectConfigService
): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  const effective = projectConfig.effectiveConfigForFolder(root);
  const buildConfig = effective.config?.build;
  const pagedjsUrl =
    effective.config?.bundle.pagedjs === "cdn" ? PAGEDJS_CDN : "./paged.polyfill.js";

  let candidates: Awaited<ReturnType<typeof findReportsetCandidates>>;
  try {
    candidates = await findReportsetCandidates(root, buildConfig);
  } catch (err) {
    void showError("buildAllFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  if (candidates.length === 0) {
    void showWarning("buildAllNothing");
    return;
  }

  // D020 quality follow-up: the old `workspace.textDocuments` check never saw
  // the custom designer documents, so unsaved canvas edits were built from the
  // stale disk copy. Read the workbench tabs instead, scoped to the build root.
  const collectDirtyTabs = (): DirtyTabInput[] => {
    const tabs: DirtyTabInput[] = [];
    for (const group of vscode.window.tabGroups.all) {
      for (const tab of group.tabs) {
        if (!tab.isDirty) {
          continue;
        }
        if (tab.input instanceof vscode.TabInputCustom) {
          tabs.push({ uri: tab.input.uri.fsPath, isDirty: true, kind: "custom" });
        } else if (tab.input instanceof vscode.TabInputText) {
          tabs.push({ uri: tab.input.uri.fsPath, isDirty: true, kind: "text" });
        }
      }
    }
    return tabs;
  };
  const isWindows = process.platform === "win32";
  const dirty = dirtyEditorsUnder(collectDirtyTabs(), root.fsPath, isWindows);
  if (dirty.length > 0) {
    type DirtyChoice = vscode.QuickPickItem & { save: boolean };
    const choice = await vscode.window.showQuickPick<DirtyChoice>(
      [
        {
          label: tHost("actionSaveAndBuild"),
          description: tHost("buildAllDirtyPrompt", { count: dirty.length }),
          detail: dirty.map((editor) => editor.label).join("\n"),
          save: true,
        },
        { label: tHost("actionCancel"), save: false },
      ],
      {
        title: tHost("buildAllDirtyTitle"),
        placeHolder: tHost("buildAllDirtyPrompt", { count: dirty.length }),
        ignoreFocusOut: true,
      }
    );
    if (!choice?.save) {
      return;
    }
    // The workbench save command does not resolve when a custom editor is
    // saved (the save itself completes, the promise stays pending), so save
    // the live designer documents through their provider (force = the tab is
    // dirty) and text editors through workspace.save.
    for (const editor of dirty) {
      const uri = vscode.Uri.file(editor.path);
      if (editor.kind === "custom") {
        const provider = DesignerEditorProvider.current;
        const ref = provider?.refForUri(uri);
        const saved = ref
          ? await provider!.saveDocumentFor(ref, true, "build-all", false)
          : false;
        if (!saved) {
          void showError("buildAllSaveFailed", { paths: editor.label });
          return;
        }
      } else {
        const saved = await vscode.workspace.save(uri);
        if (!saved) {
          void showError("buildAllSaveFailed", { paths: editor.label });
          return;
        }
      }
    }
  }

  // A dirty save can promote a legacy workspace-root reportset to its canonical
  // sibling (`report.rpts` → `<workspace>.rpts`); re-scan so the build uses the
  // canonical file, never the legacy copy.
  try {
    candidates = await findReportsetCandidates(root, buildConfig);
  } catch (err) {
    void showError("buildAllFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  if (candidates.length === 0) {
    void showWarning("buildAllNothing");
    return;
  }

  type TargetItem = vscode.QuickPickItem & { pdf: boolean };
  const target = await vscode.window.showQuickPick<TargetItem>(
    [
      { label: tHost("buildAllHtml"), description: tHost("buildAllHtmlDescription"), pdf: false },
      { label: tHost("buildAllHtmlPdf"), description: tHost("buildAllPdfDescription"), pdf: true },
    ],
    { placeHolder: tHost("buildAllPickTarget", { count: candidates.length }) }
  );
  if (!target) {
    return;
  }

  const failed: Array<{ id: string; message: string }> = [];
  const skipped: Array<{ id: string; message: string }> = [];
  const loadedReports: Array<{
    candidate: ReportsetCandidate;
    loaded: Awaited<ReturnType<typeof loadReportset>>;
    modelErrors: ProjectDiagnostic[];
  }> = [];
  for (const candidate of candidates) {
    if (candidate.error) {
      failed.push({ id: candidate.id, message: candidate.error });
      continue;
    }
    if (candidate.ambiguous) {
      failed.push({ id: candidate.id, message: tHost("buildAllAmbiguous") });
      continue;
    }
    try {
      const raw = await loadReportset(candidate);
      const materialized = materializeForRef(raw.ir, candidate, "build-all");
      const sample = effectiveSampleForRef(
        candidate,
        raw.sampleData,
        "build-all"
      );
      loadedReports.push({
        candidate,
        loaded: { ...raw, ir: materialized.ir, sampleData: sample },
        modelErrors: materialized.errors,
      });
    } catch (err) {
      failed.push({
        id: candidate.id,
        message: err instanceof Error ? err.message : String(err),
      });
    }
  }
  if (loadedReports.length === 0) {
    void showWarning("buildAllNothing");
    return;
  }

  const preflight = preflightReports(
    loadedReports.map(({ candidate, loaded }) => ({
      id: candidate.id,
      name: loaded.ir.meta.name,
    }))
  );
  if (!preflight.ok) {
    void showError("buildAllCollision", {
      ids: preflight.collisions
        .map((collision) => `${collision.outputId} (${collision.ids.join(", ")})`)
        .join("; "),
    });
    return;
  }

  const siteDir = vscode.Uri.joinPath(root, "export", "site");
  const entries: SiteEntry[] = [];
  const built: Array<{ id: string; outputId: string }> = [];
  let cancelled = false;

  await vscode.window.withProgress(
    {
      location: vscode.ProgressLocation.Notification,
      title: tHost("buildAllProgress"),
      cancellable: true,
    },
    async (progress, token) => {
      for (let index = 0; index < loadedReports.length; index++) {
        if (token.isCancellationRequested) {
          cancelled = true;
          break;
        }
        const { candidate, loaded, modelErrors } = loadedReports[index];
        progress.report({
          message: `${index + 1}/${loadedReports.length} ${candidate.id}`,
          increment: 100 / loadedReports.length,
        });
        if (modelErrors.length > 0) {
          skipped.push({
            id: candidate.id,
            message: tHost("modelRefProblemsShort", {
              count: modelErrors.length,
              message: modelErrors[0]?.message ?? "",
            }),
          });
          continue;
        }
        const report = validateReport(JSON.stringify(loaded.ir));
        if (report.errors.length > 0) {
          skipped.push({
            id: candidate.id,
            message: tHost("buildAllInvalidIr", {
              message: report.errors[0]?.message ?? "",
            }),
          });
          continue;
        }
        const missing = referencedAssetPaths(loaded.ir).filter(
          (path) => !Object.prototype.hasOwnProperty.call(loaded.assets, path)
        );
        if (missing.length > 0) {
          skipped.push({
            id: candidate.id,
            message: tHost("buildAllMissingAssets", { paths: missing.join(", ") }),
          });
          continue;
        }
        try {
          const templateText = canonicalIrText(loaded.ir);
          const sealed = await packReportsetToBytes(
            candidate,
            loaded.ir,
            loaded.assets,
            loaded.sampleData,
            templateText
          );
          const assets = await bundleRuntimeAssets(context.extensionUri, loaded.ir);
          const outId =
            preflight.outputIds[candidate.id] ??
            outputId(loaded.ir.meta.name, candidate.id);
          const outDir = vscode.Uri.joinPath(siteDir, outId);
          const sampleData = loaded.sampleData ?? assets.sampleData;
          await writeRuntimeBundle(outDir, {
            ir: loaded.ir,
            assets,
            reportsetAssets: loaded.assets,
            sampleData,
            templateText,
            sealed,
            pagedjsUrl,
          });
          let pdfName: string | undefined;
          if (target.pdf) {
            const pdf = renderRuntimePdf(
              context.extensionUri,
              templateText,
              sampleData
            );
            if (!pdf.ok) {
              skipped.push({
                id: candidate.id,
                message: tHost("buildAllPdfFailed", {
                  message: pdf.errors[0]?.message ?? "",
                }),
              });
            } else {
              pdfName = `${outId}.pdf`;
              await vscode.workspace.fs.writeFile(
                vscode.Uri.joinPath(outDir, pdfName),
                pdf.bytes
              );
            }
          }
          entries.push({
            outputId: outId,
            title: loaded.ir.meta.name || candidate.id,
            pdf: pdfName,
          });
          built.push({ id: candidate.id, outputId: outId });
        } catch (err) {
          failed.push({
            id: candidate.id,
            message: err instanceof Error ? err.message : String(err),
          });
        }
      }
      if (entries.length > 0) {
        await vscode.workspace.fs.createDirectory(siteDir);
        await vscode.workspace.fs.writeFile(
          vscode.Uri.joinPath(siteDir, "index.html"),
          Buffer.from(siteIndex(entries), "utf8")
        );
      }
    }
  );

  logEvent("info", "export", () => ({
    exporter: "build-all",
    files: built.length,
    failed: failed.length,
    skipped: skipped.length,
  }));
  for (const failure of failed) {
    DesignerPanel.log?.appendLine(
      `rpt-studio build-all: ${failure.id} failed: ${failure.message}`
    );
  }
  for (const skip of skipped) {
    DesignerPanel.log?.appendLine(
      `rpt-studio build-all: ${skip.id} skipped: ${skip.message}`
    );
  }
  const remaining = Math.max(
    0,
    loadedReports.length - built.length - failed.length - skipped.length
  );
  const openSite = tHost("actionOpenSiteFolder");
  const showLog = tHost("actionShowLog");
  const actions: string[] = [];
  if (built.length > 0) {
    actions.push(openSite);
  }
  actions.push(showLog);
  const message = cancelled
    ? tHost("buildAllCancelled", { built: built.length, remaining })
    : tHost("buildAllDone", {
        built: built.length,
        failed: failed.length,
        skipped: skipped.length,
      });
  const choice =
    cancelled || failed.length > 0 || skipped.length > 0
      ? await vscode.window.showWarningMessage(message, ...actions)
      : await vscode.window.showInformationMessage(message, ...actions);
  if (choice === openSite) {
    await vscode.env.openExternal(siteDir);
  } else if (choice === showLog) {
    DesignerPanel.log?.show(true);
  }
}

async function openBundleFolderCommand(
  projectConfig: ProjectConfigService
): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  const out =
    projectConfig.effectiveConfigForFolder(root).config?.bundle.outDir ??
    "export/runtime";
  const dir = vscode.Uri.joinPath(root, out);
  try {
    await vscode.workspace.fs.createDirectory(dir);
  } catch {
    // revealInExplorer below is the loud failure if the folder is unusable.
  }
  await vscode.commands.executeCommand("revealInExplorer", dir);
}

async function newReportsetCommand(
  context: vscode.ExtensionContext,
  projectConfig: ProjectConfigService,
  folderArg?: vscode.Uri
): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  // D020 / WP45: create where the user is. The Explorer folder wins, then the
  // active/working reportset's project folder (a container points one level
  // up), then the workspace root. The project config defaults resolve from the
  // same folder, so a subfolder `rpt-studio.toml` applies.
  const active = DesignerPanel.current?.sourceReportset();
  const target =
    folderArg ??
    (active
      ? vscode.Uri.file(
          projectRootPath({
            id: active.id,
            form: active.form,
            rootPath: active.root.fsPath,
          })
        )
      : root);
  const kind = await pickStarterKind();
  if (!kind) {
    return;
  }
  let model: StarterModel | undefined;
  let sample: unknown;
  let template: import("./ir").ProjectIR | undefined;
  let defaultName = "";
  if (kind === "sample") {
    const source = await pickSampleFile(context);
    if (!source) {
      return;
    }
    model = source.model;
    sample = source.sample;
    defaultName = source.defaultName;
  } else if (kind === "model") {
    const source = await pickModelSource(context);
    if (!source) {
      return;
    }
    model = source.model;
    sample = source.sample;
    defaultName = source.defaultName;
  } else if (kind === "template") {
    const picked = await pickTemplate(context);
    if (!picked) {
      return;
    }
    template = picked.ir;
    defaultName = picked.name;
  }
  const name = await vscode.window.showInputBox({
    prompt: tHost("reportsetNamePrompt"),
    placeHolder: tHost("reportsetNamePlaceholder"),
    value: defaultName,
  });
  if (!name) {
    return;
  }
  const safe = safeName(name);
  if (safe === "report") {
    void showWarning("reportsetReservedName");
    return;
  }
  const canonical = vscode.Uri.joinPath(target, `${safe}.rpts`);
  let canonicalExists = false;
  try {
    await vscode.workspace.fs.stat(canonical);
    canonicalExists = true;
  } catch {
    canonicalExists = false;
  }
  if (canonicalExists) {
    void vscode.window.showWarningMessage(
      tHost("reportsetExists", { path: `${safe}.rpts` })
    );
    return;
  }
  const sealedSibling = vscode.Uri.joinPath(target, `${safe}.rptz`);
  if (await fileExists(sealedSibling)) {
    void vscode.window.showWarningMessage(
      tHost("reportsetSealedExists", { id: safe })
    );
    return;
  }
  let result;
  try {
    result = buildStarter({
      kind,
      title: name,
      defaults: starterDefaults(projectConfig, target),
      model,
      sample,
      template,
      modelSample: (ir) =>
        JSON.parse(
          loadImportWasm(context.extensionUri).model_sample_data(JSON.stringify(ir))
        ) as unknown,
    });
  } catch (err) {
    void showError("starterInvalid", {
      count: 0,
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  const report = validateReport(JSON.stringify(result.ir));
  if (report.errors.length > 0) {
    void showError("starterInvalid", {
      count: report.errors.length,
      message: report.errors[0]?.message ?? "",
    });
    return;
  }
  try {
    const written = await writeStarterReportset(target, safe, result.ir, result.sampleData);
    await setWorkingReportset(context, written.manifest);
    await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
    await openDesignerForRef(context, written.ref);
    if (result.notes.length > 0) {
      for (const note of result.notes) {
        DesignerPanel.log?.appendLine(`rpt-studio starter: ${note}`);
      }
      void vscode.window.showWarningMessage(
        tHost("starterNotes", { count: result.notes.length })
      );
    }
  } catch (err) {
    void showError("errorPrefixed", {
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

async function packageReportCommand(context: vscode.ExtensionContext): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  let loaded: LoadedForCommand | undefined;
  try {
    loaded = await loadForCommand(context);
  } catch (err) {
    void showError("errorPrefixed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  if (!loaded?.ir) {
    void showWarning("noReportsetPublish");
    return;
  }
  try {
    const ref: ReportsetRef =
      loaded.ref ??
      ({ id: "report", form: "file", root, manifest: vscode.Uri.joinPath(root, IR_FILENAME) } as ReportsetRef);
    const manifestText = manifestTextForPack(
      loaded.manifestText !== undefined
        ? { migrated: loaded.migrated, manifestText: loaded.manifestText }
        : undefined,
      loaded.live
    );
    const bytes = await packReportsetToBytes(
      ref,
      loaded.ir,
      loaded.assets,
      loaded.sampleData,
      manifestText
    );
    const outDir = vscode.Uri.joinPath(root, "export", "runtime");
    const target = vscode.Uri.joinPath(outDir, "template.rptz");
    await vscode.workspace.fs.createDirectory(outDir);
    await vscode.workspace.fs.writeFile(target, bytes);
    const openFile = actionOpenFile();
    const reveal = actionReveal();
    const choice = await vscode.window.showInformationMessage(
      packageDoneText(target.fsPath, bytes.length, root.fsPath),
      openFile,
      reveal
    );
    if (choice === openFile) {
      // A packed reportset is a binary artifact: hand it to the OS.
      await vscode.env.openExternal(target);
    } else if (choice === reveal) {
      await vscode.commands.executeCommand("revealFileInOS", target);
    }
  } catch (err) {
    void showError("reportsetPackageFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

async function resolveCommandRef(
  context: vscode.ExtensionContext,
  arg?: ReportsetEntry | ReportsetRef
): Promise<ReportsetRef | undefined> {
  if (arg) {
    return resolveReportsetRef(context, arg);
  }
  const active = DesignerPanel.current?.sourceReportset();
  if (active) {
    return active;
  }
  return resolveReportsetRef(context);
}

async function convertToRptzCommand(
  context: vscode.ExtensionContext,
  arg?: ReportsetEntry | ReportsetRef
): Promise<void> {
  let ref: ReportsetRef | undefined;
  try {
    ref = await resolveCommandRef(context, arg);
  } catch (err) {
    void showError("errorPrefixed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  if (!ref) {
    void showWarning("reportsetNothingToConvert");
    return;
  }
  if (ref.form === "sealed") {
    void vscode.window.showInformationMessage(alreadyFormText(ref.id, "sealed"));
    return;
  }
  const rootPath = workspaceRoot()?.fsPath;
  DesignerEditorProvider.current?.suppressReconcile(reportsetPath(ref));
  const state = await loadRefState(ref);
  // The packed form lives beside the `.rpts` form: for a container that is the
  // project folder (one level up from `orders.rpts/`), never inside it.
  const sealedDir =
    ref.form === "container" ? vscode.Uri.joinPath(ref.root, "..") : ref.root;
  const sealedUri = vscode.Uri.joinPath(sealedDir, `${ref.id}.rptz`);
  if (await fileExists(sealedUri)) {
    const choice = await vscode.window.showWarningMessage(
      tHost("reportsetReplaceSealedPrompt", {
        path: displayPath(sealedUri.fsPath, rootPath),
        form: formName(ref.form),
      }),
      { modal: true },
      tHost("actionReplace")
    );
    if (choice !== tHost("actionReplace")) {
      return;
    }
  }
  let bytes: Uint8Array;
  try {
    const manifestText = manifestTextForPack(
      state.manifestText !== undefined
        ? { migrated: state.migrated, manifestText: state.manifestText }
        : undefined,
      state.live
    );
    bytes = await packReportsetToBytes(
      ref,
      state.ir,
      state.assets,
      state.sampleData,
      manifestText
    );
  } catch (err) {
    void showError("reportsetPackFailed", {
      id: ref.id,
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  const source =
    ref.form === "container" ? ref.root.fsPath : (ref.manifest?.fsPath ?? ref.root.fsPath);
  const confirm = await vscode.window.showWarningMessage(
    removeSourcePrompt(ref.id, ref.form, source, `${ref.id}.rptz`, rootPath),
    { modal: true },
    tHost("actionRemove")
  );
  if (confirm !== tHost("actionRemove")) {
    return;
  }
  await vscode.workspace.fs.writeFile(sealedUri, bytes);
  await writeLossLedgerTo(sealedDir, state.ir);
  if (ref.form === "container") {
    await vscode.workspace.fs.delete(ref.root, { recursive: true, useTrash: true });
  } else if (ref.manifest) {
    await vscode.workspace.fs.delete(ref.manifest, { useTrash: true });
  }
  const sealedRef: ReportsetRef = {
    id: ref.id,
    form: "sealed",
    root: sealedDir,
    sealed: sealedUri,
  };
  await setWorkingReportset(context, sealedUri);
  await DesignerEditorProvider.current?.reopenAll(ref, sealedRef);
  await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
  void vscode.window.showInformationMessage(
    convertDoneText(ref.id, "sealed", sealedUri.fsPath, rootPath)
  );
}

async function convertToRptsCommand(
  context: vscode.ExtensionContext,
  arg?: ReportsetEntry | ReportsetRef
): Promise<void> {
  let ref: ReportsetRef | undefined;
  try {
    ref = await resolveCommandRef(context, arg);
  } catch (err) {
    void showError("errorPrefixed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  if (!ref || ref.form !== "sealed" || !ref.sealed) {
    void showWarning("reportsetNotPacked");
    return;
  }
  const rootPath = workspaceRoot()?.fsPath;
  DesignerEditorProvider.current?.suppressReconcile(ref.sealed);
  const target = vscode.Uri.joinPath(ref.root, `${ref.id}.rpts`);
  const targetExists = await fileExists(target);
  const choice = await vscode.window.showWarningMessage(
    unpackPrompt(ref.id, target.fsPath, targetExists, rootPath),
    { modal: true },
    targetExists ? tHost("actionReplace") : tHost("actionUnpack")
  );
  if (choice !== (targetExists ? tHost("actionReplace") : tHost("actionUnpack"))) {
    return;
  }
  try {
    // Persist the live design into the sealed file first: the unpacked form
    // must contain the current canvas, not the last saved draft. The provider
    // saves the document even when its tab is in the background.
    if (!(await (DesignerEditorProvider.current?.saveDocumentFor(ref) ?? true))) {
      return;
    }
    const state = await loadRefState(ref);
    const unpacked = await unpackReportsetToWorkspace(ref, ref.root, targetExists);
    const ledgerDir =
      unpacked.form === "container"
        ? unpacked.root
        : vscode.Uri.joinPath(unpacked.manifest as vscode.Uri, "..");
    await writeLossLedgerTo(ledgerDir, state.ir);
    await vscode.workspace.fs.delete(ref.sealed, { useTrash: true });
    await setWorkingReportset(context, reportsetPath(unpacked));
    await DesignerEditorProvider.current?.reopenAll(ref, unpacked);
    await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
    void vscode.window.showInformationMessage(
      convertDoneText(ref.id, unpacked.form, reportsetPath(unpacked).fsPath, rootPath)
    );
  } catch (err) {
    void showError("reportsetUnpackFailed", {
      id: ref.id,
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

async function normalizeToFilesCommand(
  context: vscode.ExtensionContext,
  arg?: ReportsetEntry | ReportsetRef
): Promise<void> {
  try {
    const loaded = await loadForCommand(context, arg);
    const ref = loaded?.ref;
    if (!loaded?.ir || !ref) {
      void showWarning("reportsetNothingToNormalize");
      return;
    }
    DesignerEditorProvider.current?.suppressReconcile(reportsetPath(ref));
    if (ref.form === "file" || ref.form === "legacy") {
      const confirm = await vscode.window.showWarningMessage(
        promoteForAssetsPrompt(ref.id),
        { modal: true },
        tHost("actionPromote")
      );
      if (confirm !== tHost("actionPromote")) {
        return;
      }
    }
    const workspaceIr =
      loaded.linked && loaded.sourceIr
        ? restoreLinkedModelRefs(loaded.ir, loaded.sourceIr)
        : loaded.ir;
    const result = await normalizeToFiles(
      ref,
      workspaceIr,
      loaded.assets,
      loaded.ownSampleData
    );
    const count = Object.keys(result.files).length;
    await setWorkingReportset(context, reportsetPath(result.ref));
    await DesignerEditorProvider.current?.reopenAll(ref, result.ref);
    await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
    void vscode.window.showInformationMessage(
      normalizeFilesText(ref.id, count, result.promoted)
    );
  } catch (err) {
    void showError("reportsetNormalizeFilesFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

async function normalizeToEmbeddedCommand(
  context: vscode.ExtensionContext,
  arg?: ReportsetEntry | ReportsetRef
): Promise<void> {
  try {
    const loaded = await loadForCommand(context, arg);
    const ref = loaded?.ref;
    if (!loaded?.ir || !ref) {
      void showWarning("reportsetNothingToNormalize");
      return;
    }
    DesignerEditorProvider.current?.suppressReconcile(reportsetPath(ref));
    const workspaceIr =
      loaded.linked && loaded.sourceIr
        ? restoreLinkedModelRefs(loaded.ir, loaded.sourceIr)
        : loaded.ir;
    const result = await normalizeToEmbedded(
      ref,
      workspaceIr,
      loaded.assets,
      loaded.ownSampleData
    );
    await DesignerEditorProvider.current?.reopenAll(ref, result.ref);
    await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
    void vscode.window.showInformationMessage(
      normalizeEmbeddedText(result.embedded, result.missing, result.unsupported)
    );
  } catch (err) {
    void showError("reportsetNormalizeEmbeddedFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

/**
 * WP27a: edits the reportset's `sample-data.json`. The container form owns
 * the companion file; the file form is promoted first (explicit), the sealed
 * form is pointed at the existing unpack path. A missing file is generated by
 * the core's deterministic `sampleData` — the host never duplicates that logic.
 */
async function editSampleDataCommand(
  context: vscode.ExtensionContext,
  arg?: ReportsetEntry | ReportsetRef
): Promise<void> {
  let loaded: LoadedForCommand | undefined;
  try {
    loaded = await loadForCommand(context, arg);
  } catch (err) {
    void showError("errorPrefixed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  if (!loaded?.ref || !loaded.ir) {
    void showWarning("reportsetNothingForSampleData");
    return;
  }
  if (loaded.ref.form === "sealed") {
    const choice = await vscode.window.showInformationMessage(
      sealedSampleText(loaded.ref.id),
      tHost("actionUnpackEllipsis")
    );
    if (choice === tHost("actionUnpackEllipsis")) {
      await vscode.commands.executeCommand("rpt-studio.convertToRpts", loaded.ref);
    }
    return;
  }

  try {
    let target = loaded.ref;
    DesignerEditorProvider.current?.suppressReconcile(reportsetPath(target));
    if (target.form === "file" || target.form === "legacy") {
      const confirm = await vscode.window.showWarningMessage(
        promotePrompt(target.id),
        { modal: true },
        tHost("actionPromote")
      );
      if (confirm !== tHost("actionPromote")) {
        return;
      }
      const workspaceIr =
        loaded.linked && loaded.sourceIr
          ? restoreLinkedModelRefs(loaded.ir, loaded.sourceIr)
          : loaded.ir;
      target = await promoteFileToContainer(
        target,
        workspaceIr,
        loaded.assets,
        loaded.ownSampleData
      );
      await setWorkingReportset(context, reportsetPath(target));
      await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
    }

    const sampleUri = vscode.Uri.joinPath(target.root, SAMPLE_DATA_FILENAME);
    let value: unknown;
    let invalid = false;
    try {
      value = await readReportsetSampleData(target);
    } catch (err) {
      invalid = true;
      void showWarning("reportsetSampleDataInvalid", {
        file: SAMPLE_DATA_FILENAME,
        message: err instanceof Error ? err.message : String(err),
      });
    }
    if (!invalid && value === undefined) {
      // A declared model wins over the generic field-derived sample (D019).
      if (hasDataModel(loaded.ir)) {
        try {
          value = JSON.parse(
            loadImportWasm(context.extensionUri).model_sample_data(
              JSON.stringify(loaded.ir)
            )
          ) as unknown;
        } catch (err) {
          void vscode.window.showWarningMessage(
            tHost("modelSampleFailed", {
              message: err instanceof Error ? err.message : String(err),
            })
          );
          return;
        }
      } else {
        value = sampleData(JSON.stringify(loaded.ir));
      }
      await writeReportsetSampleData(target, value);
      void vscode.window.showInformationMessage(tHost("reportsetSampleDataGenerated"));
    }
    if (!invalid) {
      // Immediate data-view refresh; the file watcher covers later edits.
      await DesignerEditorProvider.current?.refreshSampleDataForUri(sampleUri);
    }
    if (reportsetPath(target).toString() !== reportsetPath(loaded.ref).toString()) {
      // The promotion changed the resource URI: reopen every open view after
      // the sample data is on disk, so the new document loads it.
      await DesignerEditorProvider.current?.reopenAll(loaded.ref, target);
    }
    await vscode.window.showTextDocument(sampleUri, { preview: false });
  } catch (err) {
    void showError("reportsetEditSampleDataFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

/** WP27b: the shared field picker (declared paths from the live IR). */
async function pickFieldPath(
  ir: ProjectIR,
  placeHolder: string
): Promise<string | undefined> {
  if (ir.fields.length === 0) {
    void showWarning("fieldNoneDeclared");
    return undefined;
  }
  const pick = await vscode.window.showQuickPick(
    ir.fields.map((field) => ({
      label: field.path,
      description: field.label ? `${field.label} · ${field.type}` : field.type,
    })),
    { placeHolder, matchOnDescription: true }
  );
  return pick?.label;
}

/** WP27b: insert a Field block bound to a path through the WP25 placement.
 * DM3: a model tree node (`modelPath`) inserts through the scope planner. */
async function insertFieldCommand(arg?: unknown): Promise<void> {
  const designer = DesignerPanel.current;
  if (!designer) {
    const choice = await vscode.window.showInformationMessage(
      tHost("designerOpenToInsertField"),
      tHost("actionOpenDesigner")
    );
    if (choice === tHost("actionOpenDesigner")) {
      await vscode.commands.executeCommand("rpt-studio.openDesigner");
    }
    return;
  }
  const modelPath = modelPathFromArg(arg);
  if (modelPath) {
    designer.insertModelField(modelPath);
    return;
  }
  const fieldPath = fieldPathFromArg(arg);
  const path =
    fieldPath ?? (await pickFieldPath(designer.latestIr(), tHost("fieldInsertPlaceholder")));
  if (path) {
    designer.insertField(path);
  }
}

/** WP27b: bind a path to the selected Field block (refuses other selections). */
async function bindFieldCommand(arg?: unknown): Promise<void> {
  const designer = DesignerPanel.current;
  if (!designer) {
    const choice = await vscode.window.showInformationMessage(
      tHost("designerOpenToBindField"),
      tHost("actionOpenDesigner")
    );
    if (choice === tHost("actionOpenDesigner")) {
      await vscode.commands.executeCommand("rpt-studio.openDesigner");
    }
    return;
  }
  // WP30 (Outline context action): the item carries the target block id.
  const targetId =
    arg && typeof arg === "object" && typeof (arg as { id?: unknown }).id === "string"
      ? (arg as { id: string }).id
      : undefined;
  if (!targetId) {
    const kind = designer.selectedBlockType();
    if (kind !== "Field" && kind !== "Checkbox" && kind !== "Barcode") {
      void showWarning("fieldSelectBindable");
      return;
    }
  }
  const fieldPath = fieldPathFromArg(arg);
  const path =
    fieldPath ??
    (await pickFieldPath(designer.latestIr(), tHost("fieldBindPlaceholder")));
  if (path) {
    if (targetId) {
      designer.bindFieldAt(targetId, path);
    } else {
      designer.bindField(path);
    }
  }
}

/** WP30 (Outline): rename a block through its display label. */
async function renameBlockCommand(node?: {
  id?: string;
  customLabel?: string;
}): Promise<void> {
  const designer = DesignerPanel.current;
  if (!designer || !node?.id) {
    return;
  }
  const label = await vscode.window.showInputBox({
    prompt: tHost("blockRenamePrompt"),
    value: node.customLabel ?? "",
    placeHolder: tHost("blockRenamePlaceholder"),
  });
  if (label === undefined) {
    return;
  }
  designer.renameBlock(node.id, label);
}

/** WP30 (Outline): duplicate a block (one undo step, fresh ids). */
async function duplicateBlockCommand(node?: { id?: string }): Promise<void> {
  const designer = DesignerPanel.current;
  if (designer && node?.id) {
    designer.duplicateBlock(node.id);
  }
}

/** WP30 (Outline): delete a block (the workbench undo restores it). */
async function deleteBlockCommand(node?: { id?: string }): Promise<void> {
  const designer = DesignerPanel.current;
  if (designer && node?.id) {
    designer.deleteBlock(node.id);
  }
}

/** WP30 (Outline): wrap a block in a Repeat, prompting for the collection and
 * the loop alias (existing collections are offered first). */
async function wrapInRepeatCommand(node?: { id?: string }): Promise<void> {
  const designer = DesignerPanel.current;
  if (!designer || !node?.id) {
    return;
  }
  const ir = designer.latestIr();
  const existing = dataSuggestions(ir).collectionPaths;
  let collectionPath: string | undefined;
  if (existing.length > 0) {
    const items: (vscode.QuickPickItem & { path?: string })[] = existing.map((path) => ({
      label: path,
      description: tHost("repeatExistingCollection"),
      path,
    }));
    items.push({
      label: tHost("repeatEnterPath"),
      description: tHost("repeatNewCollection"),
    });
    const picked = await vscode.window.showQuickPick(items, {
      placeHolder: tHost("repeatCollectionPrompt"),
      matchOnDescription: true,
    });
    if (!picked) {
      return;
    }
    collectionPath = picked.path;
  }
  if (!collectionPath) {
    collectionPath = await vscode.window.showInputBox({
      prompt: tHost("repeatCollectionPathPrompt"),
      placeHolder: tHost("repeatCollectionPathPlaceholder"),
    });
  }
  if (!collectionPath?.trim()) {
    return;
  }
  const alias = await vscode.window.showInputBox({
    prompt: tHost("repeatAliasPrompt"),
    value: aliasForPath(collectionPath),
  });
  if (!alias?.trim()) {
    return;
  }
  designer.wrapInRepeat(node.id, collectionPath, alias);
}

// ── Formulas section: edit one Rhai expression binding ──────────────────────

interface FormulaEditRequest {
  nodeId?: string;
  runIndex?: number;
}

/** The Formulas tree passes its node element; palette callers pass nothing. */
function formulaEditRequest(arg: unknown): FormulaEditRequest {
  if (typeof arg === "string") {
    return { nodeId: arg };
  }
  if (!arg || typeof arg !== "object") {
    return {};
  }
  const record = arg as Record<string, unknown>;
  const nested =
    record.binding && typeof record.binding === "object"
      ? (record.binding as Record<string, unknown>)
      : record;
  const nodeId =
    typeof nested.nodeId === "string"
      ? nested.nodeId
      : typeof nested.id === "string"
        ? nested.id
        : undefined;
  const runIndex =
    typeof nested.runIndex === "number" ? nested.runIndex : undefined;
  return { nodeId, runIndex };
}

/** Non-empty + Rhai-only structural check, then the wasm compile gate. */
function validateFormulaInput(value: string): string | undefined {
  const validation = validateFormulaSource(value, "rhai");
  if (!validation.ok) {
    return validation.code === "empty"
      ? tHost("formulaEmptyError")
      : tHost("formulaLangError");
  }
  try {
    compileExpr(value);
  } catch (err) {
    return tHost("formulaCompileError", {
      message: err instanceof Error ? err.message : String(err),
    });
  }
  return undefined;
}

async function promptFormulaSource(
  current: string,
  nodeId: string
): Promise<string | undefined> {
  const picked = await vscode.window.showInputBox({
    prompt: tHost("formulaEditPrompt", { node: nodeId }),
    placeHolder: tHost("formulaEditPlaceholder"),
    value: current,
    ignoreFocusOut: true,
    validateInput: validateFormulaInput,
  });
  if (picked === undefined) {
    return undefined;
  }
  const problem = validateFormulaInput(picked);
  if (problem) {
    void showWarning("formulaInvalidSource", { message: problem });
    return undefined;
  }
  return picked;
}

/**
 * `rpt-studio.editFormula`: edits the Rhai source of one expression binding.
 * Target resolution: explicit node id/run from the tree item, the current
 * canvas selection when it is an expression or an unresolved `@` formula, or
 * a QuickPick over the current document's expression bindings. An unresolved
 * `@formula` fieldPath has no body to edit: the command explains why and
 * points at Losses/Problems.
 */
async function editFormulaCommand(
  arg?: unknown,
  selectedId?: () => string | undefined
): Promise<void> {
  const designer = DesignerPanel.current;
  const document = liveDesignerDocument();
  if (!designer || !document) {
    void showWarning("formulaNoDesigner");
    return;
  }
  const ir = designer.latestIr();
  const request = formulaEditRequest(arg);
  let nodeId = request.nodeId;
  let runIndex = request.runIndex;

  if (!nodeId) {
    const selected = selectedId?.();
    const selectedNode = selected ? findNode(ir, selected) : undefined;
    if (
      selectedNode &&
      (selectedNode.data?.expr || isFormulaFieldPath(selectedNode.data?.fieldPath))
    ) {
      nodeId = selectedNode.id;
    }
  }

  if (!nodeId) {
    const inventory = collectFormulaInventory(ir);
    if (inventory.expressionBindings.length === 0) {
      void showWarning("formulaNoExpressions");
      return;
    }
    const picked = await vscode.window.showQuickPick(
      inventory.expressionBindings.map((binding) => {
        const runSuffix =
          binding.runIndex !== undefined
            ? tHost("formulaRunSuffix", { index: binding.runIndex })
            : "";
        return {
          label: `${binding.nodeId} — ${binding.kind}${runSuffix}`,
          description: formulaSnippet(binding.source),
          detail: binding.source,
          nodeId: binding.nodeId,
          runIndex: binding.runIndex,
        };
      }),
      {
        placeHolder: tHost("formulaPickPlaceholder"),
        matchOnDescription: true,
        matchOnDetail: true,
      }
    );
    if (!picked) {
      return;
    }
    nodeId = picked.nodeId;
    runIndex = picked.runIndex;
  }

  const node = nodeId ? findNode(ir, nodeId) : undefined;
  if (!node) {
    void showWarning("formulaNodeNotFound", { nodeId: nodeId ?? "" });
    return;
  }

  if (runIndex !== undefined) {
    const run = node.runs?.[runIndex];
    if (!run) {
      void showWarning("formulaNodeNotFound", { nodeId: node.id });
      return;
    }
    if (run.expr) {
      if (run.expr.lang && run.expr.lang !== "rhai") {
        void showWarning("formulaLangUnsupported", { lang: run.expr.lang });
        return;
      }
      const source = await promptFormulaSource(run.expr.source, node.id);
      if (source === undefined) {
        return;
      }
      const next = structuredClone(ir) as ProjectIR;
      const nextNode = findNode(next, node.id);
      const nextRun = nextNode?.runs?.[runIndex];
      if (!nextRun) {
        return;
      }
      nextRun.expr = { lang: "rhai", source };
      document.applyEdit(ir, next, tHost("undoEditFormula"));
      return;
    }
    if (isFormulaFieldPath(run.fieldPath)) {
      void showWarning("formulaUnresolvedWarning", {
        path: run.fieldPath,
        nodeId: node.id,
      });
      return;
    }
    void showWarning("formulaNoBinding", { nodeId: node.id });
    return;
  }

  if (node.data?.expr) {
    if (node.data.expr.lang && node.data.expr.lang !== "rhai") {
      void showWarning("formulaLangUnsupported", { lang: node.data.expr.lang });
      return;
    }
    const source = await promptFormulaSource(node.data.expr.source, node.id);
    if (source === undefined) {
      return;
    }
    const result = applyOp(ir, {
      op: "setProps",
      id: node.id,
      values: { "data.expr": { lang: "rhai", source } },
    });
    if (!result.ok) {
      void showError("errorPrefixed", {
        message: result.reason ?? "setProps refused",
      });
      return;
    }
    document.applyEdit(ir, result.ir, tHost("undoEditFormula"));
    return;
  }

  if (isFormulaFieldPath(node.data?.fieldPath)) {
    void showWarning("formulaUnresolvedWarning", {
      path: node.data?.fieldPath ?? "",
      nodeId: node.id,
    });
    return;
  }

  void showWarning("formulaNoBinding", { nodeId: node.id });
}

async function resolveAmbiguityCommand(
  context: vscode.ExtensionContext,
  arg?: ReportsetEntry | ReportsetRef
): Promise<void> {
  let candidate: ReportsetEntry | undefined;
  if (arg && (arg as ReportsetEntry).ambiguous) {
    candidate = arg as ReportsetEntry;
  } else {
    const candidates = await scanReportsetCandidates();
    candidate = candidates.find((entry) => entry.ambiguous) as
      | ReportsetEntry
      | undefined;
  }
  if (!candidate?.ambiguous) {
    void showWarning("reportsetNoAmbiguity");
    return;
  }
  const rootPath = workspaceRoot()?.fsPath;
  const both = candidate.ambiguous;
  const pick = await vscode.window.showQuickPick(
    [
      {
        label: tHost("ambiguityKeepRpts"),
        description: displayPath(both.rpts.fsPath, rootPath),
        keep: "rpts" as const,
      },
      {
        label: tHost("ambiguityKeepSealed"),
        description: displayPath(both.sealed.fsPath, rootPath),
        keep: "sealed" as const,
      },
    ],
    { placeHolder: tHost("ambiguityPickPlaceholder", { id: candidate.id }) }
  );
  if (!pick) {
    return;
  }
  const confirm = await vscode.window.showWarningMessage(
    tHost("ambiguityConfirm", {
      a: displayPath(both.rpts.fsPath, rootPath),
      b: displayPath(both.sealed.fsPath, rootPath),
    }),
    { modal: true },
    tHost("actionDeleteOtherForm")
  );
  if (confirm !== tHost("actionDeleteOtherForm")) {
    return;
  }
  const pathCandidate: import("./reportsetPaths").PathReportsetCandidate = {
    id: candidate.id,
    form: candidate.form,
    rootPath: candidate.root.fsPath,
    manifestPath: candidate.manifest?.fsPath,
    sealedPath: candidate.sealed?.fsPath,
    ambiguous: {
      rptsPath: both.rpts.fsPath,
      sealedPath: both.sealed.fsPath,
    },
  };
  const deleteUri = pick.keep === "sealed" ? both.rpts : both.sealed;
  const keepUri = pick.keep === "sealed" ? both.sealed : both.rpts;
  const provider = DesignerEditorProvider.current;
  const deletedRef = provider?.refForUri(deleteUri);
  provider?.suppressReconcile(deleteUri);
  for (const target of ambiguityDeletionTargets(pathCandidate, pick.keep)) {
    await vscode.workspace.fs.delete(vscode.Uri.file(target.path), {
      recursive: target.recursive,
      useTrash: true,
    });
  }
  if (deletedRef) {
    const keptRef = classifyReportsetUris([keepUri], candidate.root)[0];
    if (keptRef) {
      await provider?.reopenAll(deletedRef, keptRef);
    }
  }
  await setWorkingReportset(
    context,
    pick.keep === "sealed" ? both.sealed : both.rpts
  );
  await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
  void vscode.window.showInformationMessage(
    pick.keep === "sealed"
      ? tHost("ambiguityKeptSealed", { id: candidate.id })
      : tHost("ambiguityKeptRpts", { id: candidate.id })
  );
}

async function writeLossLedgerCommand(context: vscode.ExtensionContext): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void showError("openFolderFirst");
    return;
  }
  const ir = DesignerPanel.current?.latestIr() ?? (await loadWorkingIr(context));
  if (!ir) {
    void showWarning("noReportset");
    return;
  }
  let ref: ReportsetRef | undefined;
  try {
    ref = await resolveReportsetRef(context);
  } catch (err) {
    void showError("errorPrefixed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  const dir = DesignerPanel.current?.sourceRoot() ?? ref?.root ?? root;
  await writeLossLedgerTo(dir, ir);
  const ledger = vscode.Uri.joinPath(dir, LOSS_LEDGER_FILENAME);
  const openLedger = actionOpenLedger();
  const choice = await vscode.window.showInformationMessage(
    ledgerWrittenText(ledger.fsPath, root.fsPath),
    openLedger
  );
  if (choice === openLedger) {
    await vscode.window.showTextDocument(ledger);
  }
}

// ── D019 / DM3: data model commands ─────────────────────────────────────────

/** The companion editing surface of the data model. Never authoritative: the
 * manifest's `dataSources[].model` is; saving this file re-applies it. */
const DATA_MODEL_FILENAME = "data-model.json";

/** The live document a data-model command acts on (the active designer). */
function liveModelDocument(): DesignerDocument | undefined {
  const designer = DesignerPanel.current;
  if (!designer) {
    return undefined;
  }
  return DesignerEditorProvider.current?.documentFor(designer.sourceReportset());
}

/** The sidebar tree passes the model node; the palette passes a path string. */
function modelPathFromArg(arg: unknown): string | undefined {
  if (typeof arg === "string") {
    return arg;
  }
  if (arg && typeof arg === "object") {
    const value = (arg as { modelPath?: unknown }).modelPath;
    if (typeof value === "string") {
      return value;
    }
  }
  return undefined;
}

/** `rpt-studio.importDataModel`: file → model → `dataSources[].model`. */
async function importDataModelCommand(
  context: vscode.ExtensionContext
): Promise<void> {
  const document = liveModelDocument();
  if (!document) {
    void showWarning("modelImportNoDesigner");
    return;
  }
  const pick = await vscode.window.showOpenDialog({
    canSelectMany: false,
    filters: {
      [tHost("modelImportFilter")]: ["json", "xsd", "xml", "csv", "tsv"],
    },
    openLabel: tHost("actionImport"),
  });
  const file = pick?.[0];
  if (!file) {
    return;
  }
  const name = file.path.split("/").pop() ?? "model.json";
  let bytes: Uint8Array;
  try {
    bytes = new Uint8Array(await vscode.workspace.fs.readFile(file));
  } catch (err) {
    void showError("modelImportFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  const format = modelFormatFor(name, bytes);
  if (!format) {
    void showWarning("modelImportUnsupported", { name });
    return;
  }
  let model: IrDataModel;
  try {
    model = JSON.parse(
      loadImportWasm(context.extensionUri).import_data_model(format.format, bytes)
    ) as IrDataModel;
  } catch (err) {
    void showError("modelImportFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  const id = await pickDataSourceId(document.ir, sourceIdFromName(name));
  if (!id) {
    return;
  }
  const result = applyOp(document.ir, {
    op: "setDataSource",
    id,
    kind: format.kind,
    model,
  });
  if (!result.ok) {
    void showError("modelImportFailed", { message: result.reason ?? "setDataSource refused" });
    return;
  }
  document.applyEdit(document.ir, result.ir, tHost("undoSetDataSource"));
  const report = validateReport(JSON.stringify(result.ir));
  const count = report.errors.length + report.warnings.length;
  if (count > 0) {
    void vscode.window.showWarningMessage(
      tHost("modelImportDoneWithProblems", { count })
    );
    return;
  }
  const generate = await vscode.window.showInformationMessage(
    tHost("modelImportDone", { source: id }),
    tHost("actionGenerateSample")
  );
  if (generate === tHost("actionGenerateSample")) {
    await generateModelSampleCommand(context);
  }
}

/** `rpt-studio.generateModelSample`: write the model sample to sample-data.json. */
async function generateModelSampleCommand(
  context: vscode.ExtensionContext
): Promise<void> {
  const document = liveModelDocument();
  if (!document) {
    void showWarning("modelSampleNoDesigner");
    return;
  }
  if (!hasDataModel(document.ir)) {
    void showWarning("modelSampleNoModel");
    return;
  }
  if (document.reportset.form === "sealed") {
    const choice = await vscode.window.showInformationMessage(
      sealedModelText(document.reportset.id),
      tHost("actionUnpackEllipsis")
    );
    if (choice === tHost("actionUnpackEllipsis")) {
      await vscode.commands.executeCommand("rpt-studio.convertToRpts", document.reportset);
    }
    return;
  }
  let value: unknown;
  try {
    value = JSON.parse(
      loadImportWasm(context.extensionUri).model_sample_data(
        JSON.stringify(document.ir)
      )
    ) as unknown;
  } catch (err) {
    void showError("modelSampleFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
    return;
  }
  const ref = document.reportset;
  if (ref.form === "file" || ref.form === "legacy") {
    const confirm = await vscode.window.showWarningMessage(
      promotePrompt(ref.id),
      { modal: true },
      tHost("actionPromote")
    );
    if (confirm !== tHost("actionPromote")) {
      return;
    }
    try {
      DesignerEditorProvider.current?.suppressReconcile(reportsetPath(ref));
      // Promotion writes the companion set, so the generated sample lands with
      // the new folder form in one step.
      const target = await promoteFileToContainer(
        ref,
        document.workspaceIr(),
        document.assets,
        value
      );
      await setWorkingReportset(context, reportsetPath(target));
      await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
      await DesignerEditorProvider.current?.reopenAll(ref, target);
      void vscode.window.showInformationMessage(tHost("modelSampleDone"));
    } catch (err) {
      void showError("modelSampleFailed", {
        message: err instanceof Error ? err.message : String(err),
      });
    }
    return;
  }
  if (document.sampleData !== undefined) {
    const replace = await vscode.window.showWarningMessage(
      tHost("modelSampleOverwritePrompt"),
      { modal: true },
      tHost("actionReplace")
    );
    if (replace !== tHost("actionReplace")) {
      return;
    }
  }
  try {
    const uri = await writeReportsetSampleData(ref, value);
    await DesignerEditorProvider.current?.refreshSampleDataForUri(uri);
    void vscode.window.showInformationMessage(tHost("modelSampleDone"));
  } catch (err) {
    void showError("modelSampleFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

/** Writes the editing companion (`data-model.json`) for every model source. */
async function writeDataModelFile(
  ref: ReportsetRef,
  ir: ProjectIR
): Promise<vscode.Uri> {
  const sources = (ir.dataSources ?? [])
    .filter((source) => !!source.model)
    .map((source) => ({
      id: source.id,
      kind: source.kind,
      ...(source.description ? { description: source.description } : {}),
      model: source.model,
    }));
  const text = `${JSON.stringify({ sources }, null, 2)}\n`;
  const uri = vscode.Uri.joinPath(ref.root, DATA_MODEL_FILENAME);
  await vscode.workspace.fs.writeFile(uri, Buffer.from(text, "utf8"));
  return uri;
}

/** `rpt-studio.editDataModel`: open the model JSON; saving re-applies it. */
async function editDataModelCommand(
  context: vscode.ExtensionContext
): Promise<void> {
  const document = liveModelDocument();
  if (!document) {
    void showWarning("dataModelNoDocument");
    return;
  }
  if (!hasDataModel(document.ir)) {
    void showWarning("dataModelNoModel");
    return;
  }
  if (document.reportset.form === "sealed") {
    const choice = await vscode.window.showInformationMessage(
      sealedModelText(document.reportset.id),
      tHost("actionUnpackEllipsis")
    );
    if (choice === tHost("actionUnpackEllipsis")) {
      await vscode.commands.executeCommand("rpt-studio.convertToRpts", document.reportset);
    }
    return;
  }
  let ref = document.reportset;
  const ir = document.ir;
  if (ref.form === "file" || ref.form === "legacy") {
    const confirm = await vscode.window.showWarningMessage(
      promoteModelPrompt(ref.id),
      { modal: true },
      tHost("actionPromote")
    );
    if (confirm !== tHost("actionPromote")) {
      return;
    }
    try {
      DesignerEditorProvider.current?.suppressReconcile(reportsetPath(ref));
      const promoted = await promoteFileToContainer(
        ref,
        document.workspaceIr(),
        document.assets,
        document.sampleData
      );
      await setWorkingReportset(context, reportsetPath(promoted));
      await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
      await DesignerEditorProvider.current?.reopenAll(ref, promoted);
      ref = promoted;
    } catch (err) {
      void showError("dataModelEditFailed", {
        message: err instanceof Error ? err.message : String(err),
      });
      return;
    }
  }
  try {
    const uri = await writeDataModelFile(ref, ir);
    await vscode.window.showTextDocument(uri, { preview: false });
    void vscode.window.showInformationMessage(tHost("dataModelEditDone"));
  } catch (err) {
    void showError("dataModelEditFailed", {
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

/** A saved `data-model.json` re-applies its models to the live container. */
async function applyEditedDataModel(uri: vscode.Uri): Promise<void> {
  const provider = DesignerEditorProvider.current;
  if (!provider) {
    return;
  }
  const parent = vscode.Uri.joinPath(uri, "..").toString();
  const document = provider
    .liveDocuments()
    .find(
      (entry) =>
        entry.reportset.form === "container" &&
        entry.reportset.root.toString() === parent
    );
  if (!document) {
    return;
  }
  let parsed: { sources?: unknown };
  try {
    const text = Buffer.from(await vscode.workspace.fs.readFile(uri)).toString("utf8");
    parsed = JSON.parse(text) as { sources?: unknown };
  } catch (err) {
    void vscode.window.showWarningMessage(
      tHost("dataModelEditInvalid", {
        message: err instanceof Error ? err.message : String(err),
      })
    );
    return;
  }
  if (!Array.isArray(parsed.sources)) {
    void vscode.window.showWarningMessage(
      tHost("dataModelEditInvalid", {
        message: 'expected { "sources": [ … ] }',
      })
    );
    return;
  }
  let ir = document.ir;
  for (const entry of parsed.sources) {
    const source = (entry ?? {}) as {
      id?: unknown;
      kind?: unknown;
      description?: unknown;
      model?: unknown;
    };
    if (
      typeof source.id !== "string" ||
      source.id.trim() === "" ||
      !source.model ||
      typeof source.model !== "object"
    ) {
      void vscode.window.showWarningMessage(
        tHost("dataModelEditInvalid", {
          message: "each source needs an id and a model",
        })
      );
      return;
    }
    const result = applyOp(ir, {
      op: "setDataSource",
      id: source.id.trim(),
      kind: typeof source.kind === "string" ? source.kind : undefined,
      description:
        typeof source.description === "string" ? source.description : undefined,
      model: source.model as IrDataModel,
    });
    if (!result.ok) {
      void vscode.window.showWarningMessage(
        tHost("dataModelEditInvalid", { message: result.reason ?? "setDataSource refused" })
      );
      return;
    }
    ir = result.ir;
  }
  let report: ReturnType<typeof validateReport>;
  try {
    report = validateReport(JSON.stringify(ir));
  } catch (err) {
    void vscode.window.showWarningMessage(
      tHost("dataModelEditInvalid", {
        message: err instanceof Error ? err.message : String(err),
      })
    );
    return;
  }
  const modelErrors = report.errors.filter((finding) =>
    finding.code.startsWith("model.")
  );
  if (modelErrors.length > 0) {
    void vscode.window.showWarningMessage(
      tHost("dataModelEditInvalid", {
        message: modelErrors
          .slice(0, 3)
          .map((finding) => `${finding.code}: ${finding.message}`)
          .join("; "),
      })
    );
    return;
  }
  document.applyEdit(document.ir, ir, tHost("undoSetDataSource"));
  const problems = report.errors.length + report.warnings.length;
  if (problems > 0) {
    void vscode.window.showWarningMessage(
      tHost("dataModelEditAppliedWithProblems", { count: problems })
    );
  } else {
    void vscode.window.showInformationMessage(tHost("dataModelEditApplied"));
  }
}

/** `rpt-studio.validateBindings`: core validation + model diagnostics. */
async function validateBindingsCommand(
  context: vscode.ExtensionContext,
  problems: ProblemsTreeProvider,
  customProblemsVisible: () => boolean = () => true
): Promise<void> {
  let ir: ProjectIR | undefined;
  try {
    ir = DesignerPanel.current?.latestIr() ?? (await loadWorkingIr(context));
  } catch {
    ir = undefined;
  }
  if (!ir) {
    void showWarning("validateBindingsNoDocument");
    return;
  }
  const items = problems.refresh(ir);
  if (items.length === 0) {
    void vscode.window.showInformationMessage(tHost("validateBindingsClean"));
    return;
  }
  const errors = items.filter((item) => item.severity === "error").length;
  const choice = await vscode.window.showWarningMessage(
    tHost("validateBindingsSummary", {
      errors,
      warnings: items.length - errors,
    }),
    tHost("actionShowProblems")
  );
  if (choice === tHost("actionShowProblems")) {
    await vscode.commands.executeCommand(
      customProblemsVisible()
        ? "rptStudio.problems.focus"
        : "workbench.actions.view.problems"
    );
  }
}

/** The palette path picker over the root-scope model entries. */
async function pickModelPath(
  ir: ProjectIR,
  kind: "field" | "collection"
): Promise<string | undefined> {
  const suggestions = dataSuggestions(ir);
  const options =
    kind === "field" ? suggestions.modelFields : suggestions.modelCollections;
  if (options.length === 0) {
    void vscode.window.showInformationMessage(tHost("modelNoPaths", { kind }));
    return undefined;
  }
  const pick = await vscode.window.showQuickPick(
    options.map((option) => ({
      label: option.path,
      description: `${option.type}${option.label ? ` · ${option.label}` : ""}`,
    })),
    {
      placeHolder: tHost(
        kind === "field" ? "modelInsertPickField" : "modelInsertPickCollection"
      ),
      matchOnDescription: true,
    }
  );
  return pick?.label;
}

/** The sidebar / palette model insert (the host plans the repeat chain). */
async function insertModelFieldCommand(arg?: unknown): Promise<void> {
  const designer = DesignerPanel.current;
  if (!designer) {
    const choice = await vscode.window.showInformationMessage(
      tHost("designerOpenToInsertModel"),
      tHost("actionOpenDesigner")
    );
    if (choice === tHost("actionOpenDesigner")) {
      await vscode.commands.executeCommand("rpt-studio.openDesigner");
    }
    return;
  }
  const modelPath =
    modelPathFromArg(arg) ?? (await pickModelPath(designer.latestIr(), "field"));
  if (modelPath) {
    designer.insertModelField(modelPath);
  }
}

async function insertModelCollectionCommand(arg?: unknown): Promise<void> {
  const designer = DesignerPanel.current;
  if (!designer) {
    const choice = await vscode.window.showInformationMessage(
      tHost("designerOpenToInsertModel"),
      tHost("actionOpenDesigner")
    );
    if (choice === tHost("actionOpenDesigner")) {
      await vscode.commands.executeCommand("rpt-studio.openDesigner");
    }
    return;
  }
  const modelPath =
    modelPathFromArg(arg) ??
    (await pickModelPath(designer.latestIr(), "collection"));
  if (modelPath) {
    designer.insertModelCollection(modelPath);
  }
}

async function bindModelFieldCommand(arg?: unknown): Promise<void> {
  const designer = DesignerPanel.current;
  if (!designer) {
    const choice = await vscode.window.showInformationMessage(
      tHost("designerOpenToBindField"),
      tHost("actionOpenDesigner")
    );
    if (choice === tHost("actionOpenDesigner")) {
      await vscode.commands.executeCommand("rpt-studio.openDesigner");
    }
    return;
  }
  const modelPath =
    modelPathFromArg(arg) ?? (await pickModelPath(designer.latestIr(), "field"));
  if (modelPath) {
    designer.bindModelField(modelPath);
  }
}

/** The launch command of the bundled MCP stdio server (WP22). */
function mcpServerCommand(context: vscode.ExtensionContext): {
  command: string;
  args: string[];
  serverPath: string;
} {
  const serverPath = context.asAbsolutePath(path.join("dist", "mcp-server.cjs"));
  return { command: process.execPath, args: [serverPath], serverPath };
}

async function mcpInfoCommand(context: vscode.ExtensionContext): Promise<void> {
  const root = workspaceRoot();
  const server = mcpServerCommand(context);
  const workspace = root?.fsPath ?? "<workspace>";
  const launch = `"${server.command}" "${server.serverPath}" --workspace "${workspace}"`;
  await vscode.window.showInformationMessage(
    tHost("mcpInfo", {
      server: server.serverPath,
      launch,
      workspace: root?.fsPath ?? tHost("mcpNoFolder"),
    }),
    { modal: true }
  );
}

// ── PR12: opt-in local crash file ───────────────────────────────────────────
//
// The setting is off by default. Only an explicit `true` installs the process
// handlers; the file is written locally (synchronously, so a crashing host
// still flushes it) and nothing is ever sent. The notification offers to open
// the file; sharing it is the user's action.

let crashRemovers: Array<() => void> = [];
let crashWriteInFlight = false;

function removeCrashHandlers(): void {
  for (const remove of crashRemovers) {
    remove();
  }
  crashRemovers = [];
}

function writeCrashFile(
  context: vscode.ExtensionContext,
  kind: CrashKind,
  error: unknown
): void {
  if (crashWriteInFlight) {
    return;
  }
  crashWriteInFlight = true;
  try {
    const at = new Date().toISOString();
    const failure = error instanceof Error ? error : new Error(String(error));
    const pkg = context.extension.packageJSON as { version?: string };
    const text = crashReportText({
      at,
      kind,
      message: failure.message,
      stack: failure.stack,
      extension: {
        name: context.extension.id,
        version: pkg.version ?? "unknown",
      },
      vscode: { version: vscode.version, language: vscode.env.language },
      os: { platform: os.platform(), release: os.release(), arch: process.arch },
      logLines: activeLogger()?.snapshot() ?? [],
      pathsToScrub: [os.homedir(), workspaceRoot()?.fsPath, context.extensionUri.fsPath].filter(
        (value): value is string => typeof value === "string" && value.length > 0
      ),
    });
    const folder = crashFolder(context.globalStorageUri.fsPath);
    fs.mkdirSync(folder, { recursive: true });
    const name = crashFileName(at);
    const file = path.join(folder, name);
    fs.writeFileSync(file, text, "utf8");
    logEvent("error", "crash.local", () => ({ file: name, kind }));
    const open = tHost("actionOpenCrashFile");
    const diagnostics = tHost("actionRunDiagnostics");
    void vscode.window
      .showWarningMessage(tHost("crashFileWritten", { file: name }), open, diagnostics)
      .then(async (choice) => {
        if (choice === open) {
          await vscode.window.showTextDocument(vscode.Uri.file(file), { preview: true });
        } else if (choice === diagnostics) {
          await vscode.commands.executeCommand("rpt-studio.diagnostics");
        }
      });
  } catch (err) {
    // The handler must never throw: a second failure would recurse.
    logEvent("error", "crash.local", () => ({
      kind,
      written: false,
      error: err instanceof Error ? err.message : String(err),
    }));
  } finally {
    crashWriteInFlight = false;
  }
}

/** Installs or removes the process handlers to match the current setting. */
function syncCrashHandlers(context: vscode.ExtensionContext): void {
  removeCrashHandlers();
  if (!crashReportEnabled(setting<boolean>("crashReporting"))) {
    return;
  }
  const uncaught = (error: unknown): void => {
    writeCrashFile(context, "uncaughtException", error);
  };
  const rejection = (reason: unknown): void => {
    writeCrashFile(context, "unhandledRejection", reason);
  };
  process.on("uncaughtException", uncaught);
  process.on("unhandledRejection", rejection);
  crashRemovers = [
    () => process.removeListener("uncaughtException", uncaught),
    () => process.removeListener("unhandledRejection", rejection),
  ];
}

export function activate(context: vscode.ExtensionContext): void {
  // PR12: one structured host logger for the whole activation. The output
  // channel is the live view; the logger's ring buffer is what the diagnostics
  // bundle writes as `host.log`. The level is the `rpt-studio.logLevel` setting
  // (default `info`); a disabled level does no formatting.
  const log = vscode.window.createOutputChannel("rpt-studio");
  context.subscriptions.push(log);
  const logger = createHostLogger({
    sink: (line) => log.appendLine(line),
    level: logLevelFromSetting(setting<string>("logLevel")),
  });
  setActiveLogger(logger);
  DesignerPanel.log = log;
  const extensionPkg = context.extension.packageJSON as { version?: string };
  logger.info("activation", () => ({
    extension: extensionPkg.version ?? "unknown",
    vscode: vscode.version,
    locale: vscode.env.language,
  }));
  // Opt-in crash file: off by default; the handlers exist only when enabled.
  syncCrashHandlers(context);
  context.subscriptions.push({
    dispose: () => {
      removeCrashHandlers();
      setActiveLogger(undefined);
    },
  });
  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration("rpt-studio.logLevel")) {
        logger.setLevel(logLevelFromSetting(setting<string>("logLevel")));
      }
      if (event.affectsConfiguration(CRASH_REPORTING_SETTING)) {
        syncCrashHandlers(context);
      }
    })
  );
  // D017 / WP31: one locale for the whole host surface (notifications and the
  // webview messages). The manifest follows the workbench through package.nls.
  // D020 / WP36: the nearest project config's `[ui] locale` wins over the
  // workbench language for the host surface.
  const projectConfig = new ProjectConfigService();
  context.subscriptions.push(projectConfig);
  const localeRoot = workspaceRoot();
  setProjectLocale(
    localeRoot
      ? projectConfig.effectiveConfigForFolder(localeRoot).config?.ui.locale
      : undefined
  );
  setUserCopyLocale(uiLocale());
  // Host command and sidebar copy follow the same locale (D017 / WP31).
  setHostCopyLocale(uiLocale());
  setErrorActionsLocale(uiLocale());
  setSidebarCopyLocale(uiLocale());

  // W6: sidebar layout presets. The persisted choice drives the
  // `rptStudio.layout` context key; the view `when` clauses hide irrelevant
  // views while VS Code's own view customization still applies.
  let currentLayout: LayoutId = normalizeLayout(
    context.workspaceState.get<string>(LAYOUT_STATE_KEY)
  );
  let currentIr: ProjectIR | undefined;
  let selectionActive = false;
  let currentSelectionId: string | undefined;
  let contextSyncSeq = 0;
  void vscode.commands.executeCommand(
    "setContext",
    LAYOUT_CONTEXT_KEYS.layout,
    currentLayout
  );
  const syncContextKeys = async (
    ir: ProjectIR | undefined = currentIr
  ): Promise<void> => {
    currentIr = ir;
    const seq = ++contextSyncSeq;
    const storedWorking = !!(await workingReportset(context));
    if (seq !== contextSyncSeq) {
      return;
    }
    const values = layoutContextValues({
      layout: currentLayout,
      hasWorkingReportset: storedWorking || !!ir || !!DesignerPanel.current,
      hasModel: hasDataModel(ir),
      hasSelection: selectionActive && !!DesignerPanel.current,
      hasLosses: !!ir && (ir.losses ?? []).length > 0,
    });
    await Promise.all(
      Object.entries(values).map(([key, value]) =>
        vscode.commands.executeCommand("setContext", key, value)
      )
    );
  };
  const chooseLayout = async (): Promise<void> => {
    const picked = await vscode.window.showQuickPick(
      LAYOUT_PRESET_COPY.map((preset) => ({
        label: tHost(preset.labelKey),
        description:
          preset.id === currentLayout ? tHost("layoutCurrent") : undefined,
        detail: tHost(preset.descriptionKey),
        layout: preset.id,
      })),
      {
        placeHolder: tHost("layoutPickPlaceholder"),
        matchOnDescription: true,
        matchOnDetail: true,
      }
    );
    if (!picked) {
      return;
    }
    currentLayout = picked.layout;
    await context.workspaceState.update(LAYOUT_STATE_KEY, currentLayout);
    await vscode.commands.executeCommand(
      "setContext",
      LAYOUT_CONTEXT_KEYS.layout,
      currentLayout
    );
  };

  // D020 / WP36: native Problems for `rpt-studio.toml` and CodeLens on config
  // and reportset files. The parser owns the line/column; this is the surface.
  const configDiagnosticsCollection =
    vscode.languages.createDiagnosticCollection("rpt-studio");
  context.subscriptions.push(configDiagnosticsCollection);
  const publishConfigDiagnostics = (uri: vscode.Uri, text: string): void => {
    const parsed = parseConfig(text, uri.fsPath);
    const items = configDiagnostics(parsed.issues, text).map((item) => {
      const diagnostic = new vscode.Diagnostic(
        new vscode.Range(
          item.startLine,
          item.startCharacter,
          item.endLine,
          item.endCharacter
        ),
        item.message,
        item.severity === "error"
          ? vscode.DiagnosticSeverity.Error
          : vscode.DiagnosticSeverity.Warning
      );
      diagnostic.code = item.code;
      diagnostic.source = "rpt-studio";
      return diagnostic;
    });
    configDiagnosticsCollection.set(uri, items);
  };
  const publishConfigUri = async (uri: vscode.Uri): Promise<void> => {
    try {
      const bytes = await vscode.workspace.fs.readFile(uri);
      publishConfigDiagnostics(uri, Buffer.from(bytes).toString("utf8"));
    } catch {
      configDiagnosticsCollection.delete(uri);
    }
  };
  void vscode.workspace
    .findFiles(`**/${CONFIG_FILE_NAME}`, "**/node_modules/**")
    .then((uris) => {
      for (const uri of uris) {
        void publishConfigUri(uri);
      }
    });
  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument((document) => {
      if (document.uri.fsPath.endsWith(CONFIG_FILE_NAME)) {
        publishConfigDiagnostics(document.uri, document.getText());
      }
    }),
    vscode.workspace.onDidChangeTextDocument((event) => {
      if (event.document.uri.fsPath.endsWith(CONFIG_FILE_NAME)) {
        publishConfigDiagnostics(event.document.uri, event.document.getText());
      }
    }),
    projectConfig.onDidChange((uri) => {
      if (uri.fsPath.endsWith(CONFIG_FILE_NAME)) {
        void publishConfigUri(uri);
      }
    }),
    projectConfig.onDidChange(() => {
      const changedRoot = workspaceRoot();
      setProjectLocale(
        changedRoot
          ? projectConfig.effectiveConfigForFolder(changedRoot).config?.ui.locale
          : undefined
      );
      setUserCopyLocale(uiLocale());
      setHostCopyLocale(uiLocale());
      setErrorActionsLocale(uiLocale());
      setSidebarCopyLocale(uiLocale());
    }),
    vscode.languages.registerCodeLensProvider(
      { scheme: "file", pattern: `**/${CONFIG_FILE_NAME}` },
      new ConfigLensProvider("config")
    ),
    vscode.languages.registerCodeLensProvider(
      [
        { scheme: "file", pattern: "**/*.rpts" },
        { scheme: "file", pattern: "**/*.rptz" },
      ],
      new ConfigLensProvider("reportset")
    )
  );
  // The v2 core facade (migrate/validate/write) is the host's single
  // implementation; load the vendored node wasm once at activation.
  initCoreWasm(context.extensionUri.fsPath);
  // The MCP stdio server (WP22) is bundled beside the extension; the provider
  // hands VS Code the launch command for the open workspace.
  const lm = vscode.lm as typeof vscode.lm | undefined;
  if (lm && typeof lm.registerMcpServerDefinitionProvider === "function") {
    context.subscriptions.push(
      lm.registerMcpServerDefinitionProvider("rpt-studio.mcp", {
        provideMcpServerDefinitions: () => {
          const root = workspaceRoot();
          if (!root) {
            return [];
          }
          return [
            new vscode.McpStdioServerDefinition(
              "rpt-studio",
              process.execPath,
              [
                context.asAbsolutePath(path.join("dist", "mcp-server.cjs")),
                "--workspace",
                root.fsPath,
              ],
              // `process.execPath` is the editor's Electron binary; this flag
              // makes it behave as Node for the stdio server child.
              { ELECTRON_RUN_AS_NODE: "1" }
            ),
          ];
        },
      })
    );
  }
  const propsPanel = new PropsPanel(context.extensionUri);
  const lossesPanel = new LossesPanel(context.extensionUri);
  const reportsets = new ReportsetsTreeProvider(context, (entryCount) => {
    void vscode.commands.executeCommand(
      "setContext",
      "rptStudio.hasReportsets",
      entryCount > 0
    );
    void syncContextKeys();
  });
  const toolbox = new ToolboxTreeProvider();
  const refs = new RefsTreeProvider();
  const formulas = new FormulasTreeProvider();
  const outline = new OutlineTreeProvider();
  const problems = new ProblemsTreeProvider(validateReport);
  const modelTree = new ModelTreeProvider();
  const actions = new ActionsTreeProvider();
  const batchRuns = new BatchRunsTreeProvider();

  // Host output channel for canvas failures (WP24): the warning stays short,
  // the details live here. `Show details` in the warning reveals it.
  // (The channel and the structured logger are created at the top of activate.)
  // WP28: the platform-owned document lifecycle for `.rpts`/`.rptz`.
  const designerProvider = new DesignerEditorProvider(context.extensionUri, logger);

  // Status bar: Design/Data view chip, visible only while the designer is open
  // (WP24 / D017). Declared before the hooks below so they can refresh it.
  const modeItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Right, 91);
  modeItem.command = "rpt-studio.toggleDataView";
  const updateModeStatusBar = (): void => {
    const panel = DesignerPanel.current;
    if (!panel) {
      modeItem.hide();
      return;
    }
    const data = panel.modeValue() === "data";
    modeItem.text = data ? tHost("statusModeData") : tHost("statusModeDesign");
    modeItem.tooltip = data
      ? tHost("statusDataTooltip")
      : tHost("statusDesignTooltip");
    modeItem.show();
  };
  updateModeStatusBar();

  // Derived views (Refs/Outline) read the host working set: the live designer IR
  // when the designer is open, the saved reportset otherwise.
  const refreshDerived = async (): Promise<void> => {
    const ir = DesignerPanel.current?.latestIr() ?? (await loadWorkingIr(context));
    refs.refresh(ir);
    formulas.refresh(ir);
    outline.refresh(ir);
    problems.refresh(ir);
    modelTree.refresh(ir);
    // With no active designer the sidebars fall back to the saved working set.
    if (!DesignerPanel.current) {
      lossesPanel.showIr(ir ?? null);
    }
    await syncContextKeys(ir);
  };

  const fallbackToWorkingSet = async (): Promise<void> => {
    if (!DesignerPanel.current) {
      return;
    }
    DesignerPanel.current = undefined;
    selectionActive = false;
    currentSelectionId = undefined;
    updateModeStatusBar();
    propsPanel.showSelection(null);
    void vscode.commands.executeCommand("setContext", "rptStudio.selectionKind", "");
    await refreshDerived();
  };

  const refreshAll = (): void => {
    void reportsets.refresh();
    void refreshDerived();
  };

  DesignerPanel.onIrChanged = (ir) => {
    refs.refresh(ir);
    formulas.refresh(ir);
    outline.refresh(ir);
    modelTree.refresh(ir);
    // WP30: validate the live document and paint the inline markers on the
    // canvas; the Problems view reads the same normalized findings.
    const findings = problems.refresh(ir);
    DesignerPanel.current?.postProblems(findings);
    // DM3: the scoped picker suggestions follow the model under the selection.
    DesignerPanel.current?.refreshSelection();
    lossesPanel.showIr(ir);
    updateModeStatusBar();
    void syncContextKeys(ir);
    // Live preview (WP24 / D017): the preview tab follows the designer IR and
    // its sample data (WP31: the preview is the print surface).
    PreviewPanel.current?.update(
      ir,
      DesignerPanel.current?.assetsMap() ?? {},
      DesignerPanel.current?.sampleDataValue()
    );
  };

  DesignerPanel.onClosed = () => {
    lossesPanel.showIr(null);
    propsPanel.showSelection(null);
    problems.refresh(undefined);
    selectionActive = false;
    currentSelectionId = undefined;
    updateModeStatusBar();
    void vscode.commands.executeCommand("setContext", "rptStudio.selectionKind", "");
    // The sidebars fall back to the saved working reportset.
    void refreshDerived();
  };

  DesignerPanel.onModeChanged = () => updateModeStatusBar();

  DesignerPanel.onReportsetChanged = (ref) => {
    void setWorkingReportset(context, reportsetPath(ref)).then(() =>
      syncContextKeys(DesignerPanel.current?.latestIr() ?? currentIr)
    );
    void reportsets.refresh();
  };

  DesignerPanel.onActivated = (ref) => {
    void setWorkingReportset(context, reportsetPath(ref)).then(() =>
      syncContextKeys(DesignerPanel.current?.latestIr() ?? currentIr)
    );
  };

  DesignerPanel.onSelectionChanged = (selection) => {
    // Props/Outline update in place — never steal focus from the canvas (the
    // auto-focus command used to flip the view on every Toolbox insert).
    propsPanel.showSelection(selection);
    outline.select(selection.id);
    selectionActive = !!selection.id;
    currentSelectionId = selection.id ?? undefined;
    formulas.refresh(DesignerPanel.current?.latestIr() ?? currentIr);
    void syncContextKeys(DesignerPanel.current?.latestIr() ?? currentIr);
    // WP27b: the Bindings context actions follow the canvas selection.
    void vscode.commands.executeCommand(
      "setContext",
      "rptStudio.selectionKind",
      selection.componentType ?? ""
    );
  };

  const refsView = vscode.window.createTreeView("rptStudio.refs", {
    treeDataProvider: refs,
    showCollapseAll: true,
  });
  refs.attach(refsView);

  const formulasView = vscode.window.createTreeView("rptStudio.formulas", {
    treeDataProvider: formulas,
    showCollapseAll: true,
  });
  formulas.attach(formulasView);

  const outlineView = vscode.window.createTreeView("rptStudio.outline", {
    treeDataProvider: outline,
    showCollapseAll: true,
  });
  outline.attach(outlineView);

  const problemsView = vscode.window.createTreeView("rptStudio.problems", {
    treeDataProvider: problems,
    showCollapseAll: true,
  });
  problems.attach(problemsView);

  // DM3: the data model explorer (sources → model nodes).
  const modelView = vscode.window.createTreeView("rptStudio.dataModel", {
    treeDataProvider: modelTree,
    showCollapseAll: true,
  });
  modelTree.attach(modelView);

  // W3: first-class batch runs tree (reads <batchDir>/runs/<runId>/).
  const batchRunsView = vscode.window.createTreeView("rptStudio.batchRuns", {
    treeDataProvider: batchRuns,
    showCollapseAll: true,
  });
  batchRuns.attach(batchRunsView);
  let batchRefreshTimer: ReturnType<typeof setTimeout> | undefined;
  const scheduleBatchRunsRefresh = (): void => {
    if (batchRefreshTimer) {
      clearTimeout(batchRefreshTimer);
    }
    batchRefreshTimer = setTimeout(() => {
      batchRefreshTimer = undefined;
      batchRuns.refresh();
    }, 300);
  };
  // entries.jsonl is appended per item; run.json is written atomically at
  // start, throttled during the run and at the end, so watching it keeps the
  // sidebar live without reparsing every entry write.
  const batchRunsWatcher = vscode.workspace.createFileSystemWatcher(
    "**/runs/*/run.json"
  );
  batchRunsWatcher.onDidCreate(scheduleBatchRunsRefresh);
  batchRunsWatcher.onDidChange(scheduleBatchRunsRefresh);
  batchRunsWatcher.onDidDelete(scheduleBatchRunsRefresh);

  const watcher = vscode.workspace.createFileSystemWatcher(
    "**/{*.rpts,*.rptz,*.rptstudio.json,sample-data.json}"
  );
  // WP27a/WP29: the container's sample-data.json and external manifest edits
  // follow the live document(s), active or background.
  const onWatcherEvent = (uri: vscode.Uri): void => {
    refreshAll();
    const provider = DesignerEditorProvider.current;
    if (!provider) {
      return;
    }
    if (uri.path.endsWith("sample-data.json")) {
      void provider.refreshSampleDataForUri(uri).catch((err) => {
        void vscode.window.showWarningMessage(
          tHost("sampleDataInvalidKeepsLast", {
            message: err instanceof Error ? err.message : String(err),
          })
        );
      });
    } else {
      void provider.reconcile(uri);
    }
  };
  watcher.onDidCreate(onWatcherEvent);
  watcher.onDidChange(onWatcherEvent);
  watcher.onDidDelete(onWatcherEvent);

  // DM3: a saved data-model.json re-applies its models to the live container.
  const dataModelSave = vscode.workspace.onDidSaveTextDocument((document) => {
    if (document.uri.path.toLowerCase().endsWith(`/${DATA_MODEL_FILENAME}`)) {
      void applyEditedDataModel(document.uri);
    }
  });

  // Status bar: unit (opens the precision menu) + Snap to Grid state/toggle.
  const unitItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Right, 90);
  unitItem.command = "rpt-studio.precisionMenu";
  const gridItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Right, 89);
  gridItem.command = "rpt-studio.toggleGrid";
  const precisionItems = { unit: unitItem, grid: gridItem };
  const updatePrecisionStatusBar = (): void => {
    const cfg = vscode.workspace.getConfiguration("rpt-studio");
    const unit = cfg.get<string>("editorUnit", "mm");
    const gridSize = cfg.get<number>("gridSize", 5);
    const showGrid = cfg.get<boolean>("showGrid", false);
    unitItem.text = `$(symbol-ruler) ${unit}`;
    unitItem.tooltip = tHost("statusPrecisionTooltip");
    gridItem.text = showGrid
      ? tHost("statusGridOn", { size: gridSize, unit })
      : tHost("statusGridOff");
    gridItem.tooltip = new vscode.MarkdownString(
      tHost("statusGridTooltip", {
        state: showGrid ? tHost("statusOn") : tHost("statusOff"),
        size: gridSize,
        unit,
      })
    );
  };
  updatePrecisionStatusBar();
  unitItem.show();
  gridItem.show();

  context.subscriptions.push(
    watcher,
    dataModelSave,
    batchRunsWatcher,
    refsView,
    formulasView,
    outlineView,
    problemsView,
    modelView,
    batchRunsView,
    {
      dispose: () => {
        if (batchRefreshTimer) {
          clearTimeout(batchRefreshTimer);
          batchRefreshTimer = undefined;
        }
        batchRuns.dispose();
        formulas.dispose();
      },
    },
    unitItem,
    gridItem,
    modeItem,
    log,
    vscode.window.registerCustomEditorProvider(
      DESIGNER_VIEW_TYPE,
      designerProvider,
      {
        webviewOptions: { retainContextWhenHidden: true },
        supportsMultipleEditorsPerDocument: true,
      }
    ),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("rpt-studio")) {
        updatePrecisionStatusBar();
      }
      if (e.affectsConfiguration("rpt-studio.batchDir")) {
        batchRuns.refresh();
      }
    }),
    vscode.window.onDidChangeActiveTextEditor((editor) => {
      // A text editor (e.g. the manifest JSON) is active: the custom editor is
      // no longer the sidebars' source; fall back to the saved working set.
      if (editor) {
        void fallbackToWorkingSet();
      }
    }),
    vscode.window.registerTreeDataProvider("rptStudio.reportsets", reportsets),
    vscode.window.registerTreeDataProvider("rptStudio.toolbox", toolbox),
    vscode.window.registerTreeDataProvider("rptStudio.actions", actions),
    vscode.window.registerWebviewViewProvider("rptStudio.props", propsPanel),
    vscode.window.registerWebviewViewProvider("rptStudio.losses", lossesPanel),
    vscode.commands.registerCommand("rpt-studio.focusProps", async () => {
      if (!DesignerPanel.current) {
        return;
      }
      // The view may never have been resolved (the sidebar was never opened):
      // reveal the container as the fallback.
      if (!propsPanel.focusFirstField()) {
        await vscode.commands.executeCommand("workbench.view.extension.rptStudio");
      }
    }),
    vscode.commands.registerCommand("rpt-studio.toggleDataView", async () => {
      if (!DesignerPanel.current) {
        const choice = await vscode.window.showInformationMessage(
          tHost("designerOpenToSwitchView"),
          tHost("actionOpenDesigner")
        );
        if (choice === tHost("actionOpenDesigner")) {
          await vscode.commands.executeCommand("rpt-studio.openDesigner");
        }
        return;
      }
      DesignerPanel.current.toggleMode();
    }),
    vscode.commands.registerCommand("rpt-studio.mcpInfo", () =>
      mcpInfoCommand(context)
    ),
    vscode.commands.registerCommand("rpt-studio.chooseLayout", () =>
      chooseLayout()
    ),
    vscode.commands.registerCommand("rpt-studio.diagnostics", () =>
      diagnosticsCommand(context)
    ),
    vscode.commands.registerCommand(
      "rpt-studio.openDesigner",
      (arg?: ProjectIR | ReportsetEntry | ReportsetRef) =>
        openDesignerCommand(context, projectConfig, arg)
    ),
    vscode.commands.registerCommand(
      "rpt-studio.previewPaged",
      (arg?: ProjectIR | ReportsetEntry | ReportsetRef) =>
        previewPagedCommand(context, arg)
    ),
    vscode.commands.registerCommand("rpt-studio.openReportset", (entry?: ReportsetEntry) =>
      openReportset(context, entry)
    ),
    vscode.commands.registerCommand(
      "rpt-studio.setWorkingReportset",
      (entry?: ReportsetEntry) => setWorkingCommand(context, entry)
    ),
    vscode.commands.registerCommand("rpt-studio.revealReportset", async (entry?: ReportsetEntry) => {
      if (!entry) {
        return;
      }
      await vscode.commands.executeCommand(
        "revealInExplorer",
        reportsetPath(entry)
      );
    }),
    vscode.commands.registerCommand("rpt-studio.newReportset", (folder?: vscode.Uri) =>
      newReportsetCommand(
        context,
        projectConfig,
        folder instanceof vscode.Uri ? folder : undefined
      )
    ),
    vscode.commands.registerCommand("rpt-studio.createProjectConfig", () =>
      createProjectConfigCommand()
    ),
    vscode.commands.registerCommand("rpt-studio.packageReport", () =>
      packageReportCommand(context)
    ),
    vscode.commands.registerCommand(
      "rpt-studio.convertToRptz",
      (entry?: ReportsetEntry) => convertToRptzCommand(context, entry)
    ),
    vscode.commands.registerCommand(
      "rpt-studio.convertToRpts",
      (entry?: ReportsetEntry) => convertToRptsCommand(context, entry)
    ),
    vscode.commands.registerCommand(
      "rpt-studio.normalizeToFiles",
      (entry?: ReportsetEntry) => normalizeToFilesCommand(context, entry)
    ),
    vscode.commands.registerCommand(
      "rpt-studio.normalizeToEmbedded",
      (entry?: ReportsetEntry) => normalizeToEmbeddedCommand(context, entry)
    ),
    vscode.commands.registerCommand(
      "rpt-studio.editSampleData",
      (entry?: ReportsetEntry) => editSampleDataCommand(context, entry)
    ),
    vscode.commands.registerCommand(
      "rpt-studio.resolveReportsetAmbiguity",
      (entry?: ReportsetEntry) => resolveAmbiguityCommand(context, entry)
    ),
    vscode.commands.registerCommand("rpt-studio.refreshReportsets", () => reportsets.refresh()),
    vscode.commands.registerCommand("rpt-studio.refreshRefs", () => refreshDerived()),
    vscode.commands.registerCommand("rpt-studio.refreshOutline", () => refreshDerived()),
    vscode.commands.registerCommand("rpt-studio.refreshBatchRuns", () => batchRuns.refresh()),
    vscode.commands.registerCommand("rpt-studio.openBatchRun", (arg?: unknown) =>
      openBatchRunCommand(arg)
    ),
    vscode.commands.registerCommand("rpt-studio.openBatchEntry", (arg?: unknown) =>
      openBatchEntryCommand(arg)
    ),
    vscode.commands.registerCommand("rpt-studio.saveReport", async () => {
      if (!DesignerPanel.current) {
        void showWarning("designerOpenToSave");
        return;
      }
      await DesignerPanel.current.save();
    }),
    vscode.commands.registerCommand("rpt-studio.revertReport", async () => {
      if (!DesignerPanel.current) {
        void showWarning("designerOpenToRevert");
        return;
      }
      DesignerPanel.current.focus();
      // The workbench revert calls the provider's revertCustomDocument, which
      // reloads the document and broadcasts it to every view.
      await vscode.commands.executeCommand("workbench.action.files.revert");
    }),
    vscode.commands.registerCommand("rpt-studio.toggleGrid", async () => {
      const cfg = vscode.workspace.getConfiguration("rpt-studio");
      await cfg.update("showGrid", !cfg.get<boolean>("showGrid", false), vscode.ConfigurationTarget.Workspace);
    }),
    vscode.commands.registerCommand("rpt-studio.cycleUnit", async () => {
      const order = ["mm", "cm", "in", "pt", "px"];
      const cfg = vscode.workspace.getConfiguration("rpt-studio");
      const current = cfg.get<string>("editorUnit", "mm");
      const next = order[(order.indexOf(current) + 1) % order.length];
      await cfg.update("editorUnit", next, vscode.ConfigurationTarget.Workspace);
      void vscode.window.showInformationMessage(tHost("statusUnitSet", { unit: next }));
    }),
    vscode.commands.registerCommand("rpt-studio.toggleRulers", async () => {
      const cfg = vscode.workspace.getConfiguration("rpt-studio");
      await cfg.update("showRulers", !cfg.get<boolean>("showRulers", true), vscode.ConfigurationTarget.Workspace);
    }),
    vscode.commands.registerCommand("rpt-studio.toggleSmartGuides", async () => {
      const cfg = vscode.workspace.getConfiguration("rpt-studio");
      await cfg.update("showSmartGuides", !cfg.get<boolean>("showSmartGuides", true), vscode.ConfigurationTarget.Workspace);
    }),
    vscode.commands.registerCommand("rpt-studio.setGridSize", async () => {
      const cfg = vscode.workspace.getConfiguration("rpt-studio");
      const unit = cfg.get<string>("editorUnit", "mm");
      const raw = await vscode.window.showInputBox({
        prompt: tHost("gridStepPrompt", { unit }),
        value: String(cfg.get<number>("gridSize", 5)),
        validateInput: (v) => {
          const n = Number(v.replace(",", "."));
          return Number.isFinite(n) && n > 0 ? undefined : tHost("gridPositiveNumber");
        },
      });
      if (!raw) {
        return;
      }
      await cfg.update("gridSize", Number(raw.replace(",", ".")), vscode.ConfigurationTarget.Workspace);
    }),
    vscode.commands.registerCommand("rpt-studio.precisionMenu", async () => {
      const cfg = vscode.workspace.getConfiguration("rpt-studio");
      const unit = cfg.get<string>("editorUnit", "mm");
      const gridSize = cfg.get<number>("gridSize", 5);
      const showGrid = cfg.get<boolean>("showGrid", false);
      const showRulers = cfg.get<boolean>("showRulers", true);
      const showGuides = cfg.get<boolean>("showSmartGuides", true);
      const pick = await vscode.window.showQuickPick(
        [
          {
            label: tHost("precisionUnitLabel", { unit }),
            description: tHost("precisionUnitDescription"),
            command: "rpt-studio.cycleUnit",
          },
          {
            label: tHost("precisionGridLabel", {
              state: showGrid ? tHost("statusOn") : tHost("statusOff"),
            }),
            description: tHost("precisionGridDescription", { size: gridSize, unit }),
            command: "rpt-studio.toggleGrid",
          },
          {
            label: tHost("precisionSetGridStep"),
            description: tHost("precisionSetGridStepDescription"),
            command: "rpt-studio.setGridSize",
          },
          {
            label: tHost("precisionRulersLabel", {
              state: showRulers ? tHost("statusOn") : tHost("statusOff"),
            }),
            command: "rpt-studio.toggleRulers",
          },
          {
            label: tHost("precisionGuidesLabel", {
              state: showGuides ? tHost("statusOn") : tHost("statusOff"),
            }),
            description: tHost("precisionGuidesDescription"),
            command: "rpt-studio.toggleSmartGuides",
          },
        ],
        { placeHolder: tHost("precisionPlaceholder") }
      );
      if (pick) {
        await vscode.commands.executeCommand((pick as { command: string }).command);
      }
    }),
    vscode.commands.registerCommand("rpt-studio.insertBlock", (block?: string) => {
      if (!block) {
        return;
      }
      if (!DesignerPanel.current) {
        void showWarning("designerOpenToInsertBlocks");
        return;
      }
      DesignerPanel.current.revealIfHidden();
      DesignerPanel.current.forward({ type: "insertBlock", block });
    }),
    vscode.commands.registerCommand("rpt-studio.selectBlock", (id?: string) => {
      if (!id || !DesignerPanel.current) {
        return;
      }
      DesignerPanel.current.revealIfHidden();
      DesignerPanel.current.forward({ type: "selectBlock", id });
    }),
    vscode.commands.registerCommand("rpt-studio.editFormula", (arg?: unknown) =>
      editFormulaCommand(arg, () => currentSelectionId)
    ),
    vscode.commands.registerCommand("rpt-studio.insertField", (arg?: unknown) =>
      insertFieldCommand(arg)
    ),
    vscode.commands.registerCommand("rpt-studio.bindField", (arg?: unknown) =>
      bindFieldCommand(arg)
    ),
    vscode.commands.registerCommand("rpt-studio.importDataModel", () =>
      importDataModelCommand(context)
    ),
    vscode.commands.registerCommand("rpt-studio.mapToDataModel", () =>
      mapToDataModelCommand(context, liveModelDocument())
    ),
    vscode.commands.registerCommand("rpt-studio.generateModelSample", () =>
      generateModelSampleCommand(context)
    ),
    vscode.commands.registerCommand("rpt-studio.validateBindings", () =>
      validateBindingsCommand(
        context,
        problems,
        () => currentLayout === "import" || currentLayout === "all"
      )
    ),
    vscode.commands.registerCommand("rpt-studio.editDataModel", () =>
      editDataModelCommand(context)
    ),
    vscode.commands.registerCommand("rpt-studio.insertModelField", (arg?: unknown) =>
      insertModelFieldCommand(arg)
    ),
    vscode.commands.registerCommand(
      "rpt-studio.insertModelCollection",
      (arg?: unknown) => insertModelCollectionCommand(arg)
    ),
    vscode.commands.registerCommand("rpt-studio.bindModelField", (arg?: unknown) =>
      bindModelFieldCommand(arg)
    ),
    vscode.commands.registerCommand("rpt-studio.renameBlock", (node?: { id?: string }) =>
      renameBlockCommand(node)
    ),
    vscode.commands.registerCommand("rpt-studio.duplicateBlock", (node?: { id?: string }) =>
      duplicateBlockCommand(node)
    ),
    vscode.commands.registerCommand("rpt-studio.deleteBlock", (node?: { id?: string }) =>
      deleteBlockCommand(node)
    ),
    vscode.commands.registerCommand("rpt-studio.wrapInRepeat", (node?: { id?: string }) =>
      wrapInRepeatCommand(node)
    ),
    vscode.commands.registerCommand("rpt-studio.importCrystal", () =>
      importCrystal(context)
    ),
    vscode.commands.registerCommand("rpt-studio.importAssisted", () =>
      importAssisted(context)
    ),
    vscode.commands.registerCommand("rpt-studio.importRdl", () =>
      importRdl(context)
    ),
    vscode.commands.registerCommand("rpt-studio.importJrxml", () =>
      importJrxml(context)
    ),
    vscode.commands.registerCommand("rpt-studio.importBirt", () =>
      importBirt(context)
    ),
    vscode.commands.registerCommand("rpt-studio.importFrx", () =>
      importFrx(context)
    ),
    vscode.commands.registerCommand("rpt-studio.importMrt", () =>
      importMrt(context)
    ),
    vscode.commands.registerCommand("rpt-studio.importRepx", () =>
      importRepx(context)
    ),
    vscode.commands.registerCommand("rpt-studio.exportAs", (arg?: ProjectIR | ReportsetEntry) =>
      exportAs(context, projectConfig, arg)
    ),
    vscode.commands.registerCommand("rpt-studio.addImageAsset", (arg?: unknown) =>
      addImageAssetCommand(context, arg)
    ),
    vscode.commands.registerCommand("rpt-studio.replaceImageAsset", (arg?: unknown) =>
      addImageAssetCommand(context, arg)
    ),
    vscode.commands.registerCommand("rpt-studio.revealImageAsset", (arg?: unknown) =>
      revealImageAssetCommand(arg)
    ),
    vscode.commands.registerCommand("rpt-studio.deleteImageAsset", (arg?: unknown) =>
      deleteImageAssetCommand(arg)
    ),
    vscode.commands.registerCommand("rpt-studio.batchImport", () =>
      batchImport(context.extensionUri)
    ),
    vscode.commands.registerCommand("rpt-studio.batchExport", () =>
      batchExport(context.extensionUri)
    ),
    vscode.commands.registerCommand("rpt-studio.batchConvert", () =>
      batchConvert(context.extensionUri)
    ),
    vscode.commands.registerCommand("rpt-studio.bundleRuntime", () =>
      bundleRuntime(context, projectConfig)
    ),
    vscode.commands.registerCommand("rpt-studio.verifyRuntimeBundle", () =>
      verifyRuntimeBundleCommand(context, projectConfig)
    ),
    vscode.commands.registerCommand("rpt-studio.buildAll", () =>
      buildAllCommand(context, projectConfig)
    ),
    vscode.commands.registerCommand("rpt-studio.openBundleFolder", () =>
      openBundleFolderCommand(projectConfig)
    ),
    vscode.commands.registerCommand("rpt-studio.writeLossLedger", () =>
      writeLossLedgerCommand(context)
    )
  );

  void reportsets.refresh();
  void refreshDerived();
  batchRuns.refresh();
}

export function deactivate(): void {
  // panels dispose themselves via onDidDispose
}