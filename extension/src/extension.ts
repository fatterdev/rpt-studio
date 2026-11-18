import * as vscode from "vscode";
import * as path from "node:path";
import { getExporter, listExporters, type Exporter } from "./exporters";
import { DesignerPanel } from "./designerPanel";
import { DESIGNER_VIEW_TYPE, DesignerEditorProvider } from "./designerEditor";
import { aliasForPath, dataSuggestions, fieldPathFromArg } from "./dataSuggestions";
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
import { IrLossDecision, ProjectIR, blankIr } from "./ir";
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
import { SAMPLE_HTML, SAMPLE_README, bundleRuntimeAssets } from "./runtimeBundle";
import {
  ReportsetEntry,
  isReportsetEntry,
  scanReportsetCandidates,
} from "./sidebar/workspaceScan";
import { setWorkingReportset, workingReportset } from "./sidebar/workingSet";
import { setHostCopyLocale, tHost } from "./hostCopy";
import { setSidebarCopyLocale } from "./sidebar/sidebarCopy";
import { initCoreWasm, sampleData, validateReport } from "./coreWasm";
import { exportedFilePath, primaryExportedFile } from "./exportResult";
import {
  ReportsetCandidate,
  ReportsetRef,
  ambiguityDeletionTargets,
  canonicalConflict,
  classifyReportsetUris,
  isWorkspaceRootReportset,
  loadReportset,
  manifestTextForPack,
  normalizeToEmbedded,
  normalizeToFiles,
  packReportsetToBytes,
  promoteFileToContainer,
  readReportsetSampleData,
  reportsetPath,
  SAMPLE_DATA_FILENAME,
  saveReportset,
  unpackReportsetToWorkspace,
  writeReportsetSampleData,
} from "./reportset";
import { ReportsetsTreeProvider } from "./sidebar/reportsetsTree";
import { ToolboxTreeProvider } from "./sidebar/toolboxTree";
import { RefsTreeProvider } from "./sidebar/refsTree";
import { OutlineTreeProvider } from "./sidebar/outlineTree";
import { ProblemsTreeProvider } from "./sidebar/problemsTree";
import { ActionsTreeProvider } from "./sidebar/actionsTree";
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
  promotePrompt,
  removeSourcePrompt,
  sealedSampleText,
  setUserCopyLocale,
  unpackPrompt,
} from "./userCopy";

function setting<T>(section: string): T | undefined {
  return vscode.workspace.getConfiguration("rpt-studio").get<T>(section);
}

async function pickExporter(extensionUri: vscode.Uri): Promise<Exporter | undefined> {
  const preferred = setting<string>("defaultExporter");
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
  assets: Record<string, string>;
  sampleData?: unknown;
  /** Exact manifest text (file/container/sealed) — preserved for v2 packs. */
  manifestText?: string;
  migrated: boolean;
  /** `true` when the IR/assets come from the live designer (canonical text). */
  live: boolean;
}

/** The live state of one ref, active view or background document. */
function liveDocumentState(ref: ReportsetRef): {
  ir: ProjectIR;
  assets: Record<string, string>;
  sampleData?: unknown;
  manifestText?: string;
  migrated: boolean;
  live: true;
} | undefined {
  const designer = DesignerPanel.current;
  if (designer?.isOn(ref)) {
    return {
      ir: designer.latestIr(),
      assets: designer.assetsMap(),
      sampleData: designer.sampleDataValue(),
      migrated: false,
      live: true,
    };
  }
  const document = DesignerEditorProvider.current?.documentFor(ref);
  if (!document) {
    return undefined;
  }
  return {
    ir: document.ir,
    assets: document.assets,
    sampleData: document.sampleData,
    manifestText:
      document.dirty || document.migrated ? undefined : document.manifestText,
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
    return {
      ref,
      ir: loaded.ir,
      assets: loaded.assets,
      sampleData: loaded.sampleData,
      manifestText: loaded.manifestText,
      migrated: loaded.migrated,
      live: false,
    };
  }
  const ir = await loadIr();
  if (!ir) {
    return undefined;
  }
  return { ir, assets: {}, migrated: true, live: false };
}

/** The current state of one ref, preferring the live designer when it edits
 * that exact reportset. */
async function loadRefState(ref: ReportsetRef): Promise<{
  ir: ProjectIR;
  assets: Record<string, string>;
  sampleData?: unknown;
  manifestText?: string;
  migrated: boolean;
  live: boolean;
}> {
  const live = liveDocumentState(ref);
  if (live) {
    return live;
  }
  const loaded = await loadReportset(ref);
  return {
    ir: loaded.ir,
    assets: loaded.assets,
    sampleData: loaded.sampleData,
    manifestText: loaded.manifestText,
    migrated: loaded.migrated,
    live: false,
  };
}

async function exportAs(
  context: vscode.ExtensionContext,
  arg?: ProjectIR | ReportsetEntry
): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void vscode.window.showErrorMessage(tHost("openFolderFirst"));
    return;
  }
  let ir: ProjectIR | undefined;
  if (arg && !isReportsetEntry(arg)) {
    ir = arg;
  } else {
    try {
      ir = (await loadForCommand(context, arg))?.ir;
    } catch (err) {
      void vscode.window.showErrorMessage(
        tHost("errorPrefixed", { message: err instanceof Error ? err.message : String(err) })
      );
      return;
    }
  }
  if (!ir) {
    void vscode.window.showWarningMessage(tHost("noReportsetPublish"));
    return;
  }
  const exporter = await pickExporter(context.extensionUri);
  if (!exporter) {
    return;
  }
  try {
    const outDir = vscode.Uri.joinPath(root, "export", exporter.id);
    const files = await exportOne(
      ir,
      exporter,
      outDir,
      { razorNamespace: setting<string>("razorModelNamespace") }
    );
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
    void vscode.window.showErrorMessage(
      tHost("exportFailed", { message: err instanceof Error ? err.message : String(err) })
    );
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
    void vscode.window.showErrorMessage(tHost("openFolderFirst"));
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
  let result: ImportResult;
  try {
    result = await importOne(importer, new Uint8Array(bytes), sourceName);
  } catch (err) {
    void vscode.window.showErrorMessage(
      tHost("importFailed", { message: err instanceof Error ? err.message : String(err) })
    );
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
    void vscode.window.showErrorMessage(conflict);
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
    const open = await vscode.window.showWarningMessage(
      tHost("importDoneWithLosses", { source: sourceName, count: losses.length }),
      { modal: true, detail },
      openReport
    );
    if (open === openReport) {
      await vscode.window.showTextDocument(
        vscode.Uri.joinPath(projectDir, "import-report.json")
      );
    }
  }
  await openDesignerForRef(context, ref);
}

async function bundleRuntime(context: vscode.ExtensionContext): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void vscode.window.showErrorMessage(tHost("openFolderFirst"));
    return;
  }
  let loaded: LoadedForCommand | undefined;
  try {
    loaded = await loadForCommand(context);
  } catch (err) {
    void vscode.window.showErrorMessage(
      tHost("errorPrefixed", { message: err instanceof Error ? err.message : String(err) })
    );
    return;
  }
  const ir = loaded?.ir;
  if (!ir) {
    void vscode.window.showWarningMessage(tHost("noReportsetPublish"));
    return;
  }
  let assets: Awaited<ReturnType<typeof bundleRuntimeAssets>>;
  try {
    assets = await bundleRuntimeAssets(context.extensionUri, ir);
  } catch (err) {
    void vscode.window.showErrorMessage(
      tHost("runtimeNotBuilt", { message: err instanceof Error ? err.message : String(err) })
    );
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
    void vscode.window.showErrorMessage(
      tHost("runtimeBundleFailed", { message: err instanceof Error ? err.message : String(err) })
    );
    return;
  }
  const outDir = vscode.Uri.joinPath(root, "export", "runtime");
  await vscode.workspace.fs.createDirectory(outDir);
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(outDir, "rpt-runtime.js"),
    assets.glue
  );
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(outDir, "rpt-runtime.wasm"),
    assets.wasm
  );
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(outDir, "pageTokens.js"),
    assets.pageTokens
  );
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(outDir, "template.rpts"),
    Buffer.from(templateText, "utf8")
  );
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(outDir, "template.rptz"),
    sealed
  );
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(outDir, "index.html"),
    Buffer.from(SAMPLE_HTML(ir, assets.sampleData), "utf8")
  );
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(outDir, "README.md"),
    Buffer.from(SAMPLE_README(assets.versions), "utf8")
  );
  await vscode.commands.executeCommand("revealInExplorer", outDir);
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

async function loadWorkingIr(context: vscode.ExtensionContext): Promise<ProjectIR | undefined> {
  try {
    const ref = await resolveReportsetRef(context);
    if (ref) {
      return (await loadReportset(ref)).ir;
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
    void vscode.window.showErrorMessage(tHost("errorPrefixed", { message: entry.error }));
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
    void vscode.window.showErrorMessage(
      tHost("reportsetOpenFailed", { message: err instanceof Error ? err.message : String(err) })
    );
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
  arg?: ProjectIR | ReportsetEntry | ReportsetRef
): Promise<void> {
  if (!vscode.workspace.workspaceFolders?.length) {
    void vscode.window.showErrorMessage(tHost("openFolderFirst"));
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
      void vscode.window.showErrorMessage(
        tHost("reportsetOpenFailed", { message: err instanceof Error ? err.message : String(err) })
      );
    }
    return;
  }
  if (arg) {
    const choice = await vscode.window.showInformationMessage(
      tHost("designerNeedsReportset"),
      tHost("actionNewReportset")
    );
    if (choice === tHost("actionNewReportset")) {
      await newReportsetCommand(context);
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
    void vscode.window.showErrorMessage(
      tHost("errorPrefixed", { message: err instanceof Error ? err.message : String(err) })
    );
    return;
  }
  // No reportset yet: the platform-owned editor needs a resource, so the
  // create flow asks for a name first (the old blank panel is retired).
  await newReportsetCommand(context);
}

async function previewPagedCommand(
  context: vscode.ExtensionContext,
  arg?: ProjectIR | ReportsetEntry | ReportsetRef
): Promise<void> {
  if (!vscode.workspace.workspaceFolders?.length) {
    void vscode.window.showErrorMessage(tHost("openFolderFirst"));
    return;
  }
  if (arg && !isReportsetEntry(arg) && !("form" in arg)) {
    await PreviewPanel.show(
      context.extensionUri,
      arg as ProjectIR,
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
    void vscode.window.showErrorMessage(
      tHost("errorPrefixed", { message: err instanceof Error ? err.message : String(err) })
    );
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
    void vscode.window.showErrorMessage(tHost("errorPrefixed", { message: candidate.error }));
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

async function newReportsetCommand(context: vscode.ExtensionContext): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void vscode.window.showErrorMessage(tHost("openFolderFirst"));
    return;
  }
  const name = await vscode.window.showInputBox({
    prompt: tHost("reportsetNamePrompt"),
    placeHolder: tHost("reportsetNamePlaceholder"),
  });
  if (!name) {
    return;
  }
  const safe = safeName(name);
  if (safe === "report") {
    void vscode.window.showWarningMessage(tHost("reportsetReservedName"));
    return;
  }
  const projectDir = vscode.Uri.joinPath(root, safe);
  const manifest = vscode.Uri.joinPath(projectDir, `${safe}.rpts`);
  if (await fileExists(manifest)) {
    void vscode.window.showWarningMessage(
      tHost("reportsetExists", { path: `${safe}/${safe}.rpts` })
    );
    return;
  }
  const sealedSibling = vscode.Uri.joinPath(projectDir, `${safe}.rptz`);
  if (await fileExists(sealedSibling)) {
    void vscode.window.showWarningMessage(
      tHost("reportsetSealedExists", { id: safe })
    );
    return;
  }
  const ir = blankIr();
  ir.meta.name = safe;
  await vscode.workspace.fs.createDirectory(projectDir);
  await vscode.workspace.fs.writeFile(manifest, Buffer.from(canonicalIrText(ir), "utf8"));
  await writeLossLedgerTo(projectDir, ir);
  const ref: ReportsetRef = { id: safe, form: "file", root: projectDir, manifest };
  await setWorkingReportset(context, manifest);
  await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
  await openDesignerForRef(context, ref);
}

async function packageReportCommand(context: vscode.ExtensionContext): Promise<void> {
  const root = workspaceRoot();
  if (!root) {
    void vscode.window.showErrorMessage(tHost("openFolderFirst"));
    return;
  }
  let loaded: LoadedForCommand | undefined;
  try {
    loaded = await loadForCommand(context);
  } catch (err) {
    void vscode.window.showErrorMessage(
      tHost("errorPrefixed", { message: err instanceof Error ? err.message : String(err) })
    );
    return;
  }
  if (!loaded?.ir) {
    void vscode.window.showWarningMessage(tHost("noReportsetPublish"));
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
    void vscode.window.showErrorMessage(
      tHost("reportsetPackageFailed", { message: err instanceof Error ? err.message : String(err) })
    );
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
    void vscode.window.showErrorMessage(
      tHost("errorPrefixed", { message: err instanceof Error ? err.message : String(err) })
    );
    return;
  }
  if (!ref) {
    void vscode.window.showWarningMessage(tHost("reportsetNothingToConvert"));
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
    void vscode.window.showErrorMessage(
      tHost("reportsetPackFailed", {
        id: ref.id,
        message: err instanceof Error ? err.message : String(err),
      })
    );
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
    void vscode.window.showErrorMessage(
      tHost("errorPrefixed", { message: err instanceof Error ? err.message : String(err) })
    );
    return;
  }
  if (!ref || ref.form !== "sealed" || !ref.sealed) {
    void vscode.window.showInformationMessage(tHost("reportsetNotPacked"));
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
    void vscode.window.showErrorMessage(
      tHost("reportsetUnpackFailed", {
        id: ref.id,
        message: err instanceof Error ? err.message : String(err),
      })
    );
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
      void vscode.window.showWarningMessage(tHost("reportsetNothingToNormalize"));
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
    const result = await normalizeToFiles(
      ref,
      loaded.ir,
      loaded.assets,
      loaded.sampleData
    );
    const count = Object.keys(result.files).length;
    await setWorkingReportset(context, reportsetPath(result.ref));
    await DesignerEditorProvider.current?.reopenAll(ref, result.ref);
    await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
    void vscode.window.showInformationMessage(
      normalizeFilesText(ref.id, count, result.promoted)
    );
  } catch (err) {
    void vscode.window.showErrorMessage(
      tHost("reportsetNormalizeFilesFailed", {
        message: err instanceof Error ? err.message : String(err),
      })
    );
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
      void vscode.window.showWarningMessage(tHost("reportsetNothingToNormalize"));
      return;
    }
    DesignerEditorProvider.current?.suppressReconcile(reportsetPath(ref));
    const result = await normalizeToEmbedded(
      ref,
      loaded.ir,
      loaded.assets,
      loaded.sampleData
    );
    await DesignerEditorProvider.current?.reopenAll(ref, result.ref);
    await vscode.commands.executeCommand("rpt-studio.refreshReportsets");
    void vscode.window.showInformationMessage(
      normalizeEmbeddedText(result.embedded, result.missing, result.unsupported)
    );
  } catch (err) {
    void vscode.window.showErrorMessage(
      tHost("reportsetNormalizeEmbeddedFailed", {
        message: err instanceof Error ? err.message : String(err),
      })
    );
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
    void vscode.window.showErrorMessage(
      tHost("errorPrefixed", { message: err instanceof Error ? err.message : String(err) })
    );
    return;
  }
  if (!loaded?.ref || !loaded.ir) {
    void vscode.window.showWarningMessage(tHost("reportsetNothingForSampleData"));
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
      target = await promoteFileToContainer(
        target,
        loaded.ir,
        loaded.assets,
        loaded.sampleData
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
      void vscode.window.showWarningMessage(
        tHost("reportsetSampleDataInvalid", {
          file: SAMPLE_DATA_FILENAME,
          message: err instanceof Error ? err.message : String(err),
        })
      );
    }
    if (!invalid && value === undefined) {
      value = sampleData(JSON.stringify(loaded.ir));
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
    void vscode.window.showErrorMessage(
      tHost("reportsetEditSampleDataFailed", {
        message: err instanceof Error ? err.message : String(err),
      })
    );
  }
}

/** WP27b: the shared field picker (declared paths from the live IR). */
async function pickFieldPath(
  ir: ProjectIR,
  placeHolder: string
): Promise<string | undefined> {
  if (ir.fields.length === 0) {
    void vscode.window.showInformationMessage(tHost("fieldNoneDeclared"));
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

/** WP27b: insert a Field block bound to a path through the WP25 placement. */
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
      void vscode.window.showInformationMessage(tHost("fieldSelectBindable"));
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
    void vscode.window.showInformationMessage(tHost("reportsetNoAmbiguity"));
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
    void vscode.window.showErrorMessage(tHost("openFolderFirst"));
    return;
  }
  const ir = DesignerPanel.current?.latestIr() ?? (await loadWorkingIr(context));
  if (!ir) {
    void vscode.window.showWarningMessage(tHost("noReportset"));
    return;
  }
  let ref: ReportsetRef | undefined;
  try {
    ref = await resolveReportsetRef(context);
  } catch (err) {
    void vscode.window.showErrorMessage(
      tHost("errorPrefixed", { message: err instanceof Error ? err.message : String(err) })
    );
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

export function activate(context: vscode.ExtensionContext): void {
  // D017 / WP31: one locale for the whole host surface (notifications and the
  // webview messages). The manifest follows the workbench through package.nls.
  setUserCopyLocale(vscode.env.language);
  // Host command and sidebar copy follow the same workbench locale (D017 / WP31).
  setHostCopyLocale(vscode.env.language);
  setSidebarCopyLocale(vscode.env.language);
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
  const reportsets = new ReportsetsTreeProvider(context);
  const toolbox = new ToolboxTreeProvider();
  const refs = new RefsTreeProvider();
  const outline = new OutlineTreeProvider();
  const problems = new ProblemsTreeProvider(validateReport);
  const actions = new ActionsTreeProvider();

  // Host output channel for canvas failures (WP24): the warning stays short,
  // the details live here. `Show details` in the warning reveals it.
  const log = vscode.window.createOutputChannel("rpt-studio");
  DesignerPanel.log = log;
  // WP28: the platform-owned document lifecycle for `.rpts`/`.rptz`.
  const designerProvider = new DesignerEditorProvider(context.extensionUri);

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
    outline.refresh(ir);
    problems.refresh(ir);
    // With no active designer the sidebars fall back to the saved working set.
    if (!DesignerPanel.current) {
      lossesPanel.showIr(ir ?? null);
    }
  };

  const fallbackToWorkingSet = async (): Promise<void> => {
    if (!DesignerPanel.current) {
      return;
    }
    DesignerPanel.current = undefined;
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
    outline.refresh(ir);
    // WP30: validate the live document and paint the inline markers on the
    // canvas; the Problems view reads the same normalized findings.
    const findings = problems.refresh(ir);
    DesignerPanel.current?.postProblems(findings);
    lossesPanel.showIr(ir);
    updateModeStatusBar();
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
    updateModeStatusBar();
    void vscode.commands.executeCommand("setContext", "rptStudio.selectionKind", "");
    // The sidebars fall back to the saved working reportset.
    void refreshDerived();
  };

  DesignerPanel.onModeChanged = () => updateModeStatusBar();

  DesignerPanel.onReportsetChanged = (ref) => {
    void setWorkingReportset(context, reportsetPath(ref));
    void reportsets.refresh();
  };

  DesignerPanel.onActivated = (ref) => {
    void setWorkingReportset(context, reportsetPath(ref));
  };

  DesignerPanel.onSelectionChanged = (selection) => {
    // Props/Outline update in place — never steal focus from the canvas (the
    // auto-focus command used to flip the view on every Toolbox insert).
    propsPanel.showSelection(selection);
    outline.select(selection.id);
    // WP27b: the Data & bindings context actions follow the canvas selection.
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
    refsView,
    outlineView,
    problemsView,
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
    vscode.commands.registerCommand(
      "rpt-studio.openDesigner",
      (arg?: ProjectIR | ReportsetEntry | ReportsetRef) =>
        openDesignerCommand(context, arg)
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
    vscode.commands.registerCommand("rpt-studio.newReportset", () =>
      newReportsetCommand(context)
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
    vscode.commands.registerCommand("rpt-studio.saveReport", async () => {
      if (!DesignerPanel.current) {
        void vscode.window.showInformationMessage(tHost("designerOpenToSave"));
        return;
      }
      await DesignerPanel.current.save();
    }),
    vscode.commands.registerCommand("rpt-studio.revertReport", async () => {
      if (!DesignerPanel.current) {
        void vscode.window.showInformationMessage(tHost("designerOpenToRevert"));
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
        void vscode.window.showInformationMessage(tHost("designerOpenToInsertBlocks"));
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
    vscode.commands.registerCommand("rpt-studio.insertField", (arg?: unknown) =>
      insertFieldCommand(arg)
    ),
    vscode.commands.registerCommand("rpt-studio.bindField", (arg?: unknown) =>
      bindFieldCommand(arg)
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
      exportAs(context, arg)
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
      bundleRuntime(context)
    ),
    vscode.commands.registerCommand("rpt-studio.writeLossLedger", () =>
      writeLossLedgerCommand(context)
    )
  );

  void reportsets.refresh();
  void refreshDerived();
}

export function deactivate(): void {
  // panels dispose themselves via onDidDispose
}