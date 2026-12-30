// WP28a: the `CustomEditorProvider` for `.rpts` / `.rptz` (D017 amendment /
// WP24.5). The provider owns the document lifecycle; each resolved editor is a
// `DesignerPanel` attached to the shared document, so multiple views stay in
// sync while selection/zoom remain view-local. Save/revert/backup delegate to
// the document model and the existing reportset core.
import * as vscode from "vscode";
import { canonicalIrText, loadBytes, migrateReport, validateReport } from "./coreWasm";
import { DesignerDocument, DesignerDocumentIo, DesignerDocumentLoad, reconcileAction } from "./designerDocument";
import { DesignerPanel } from "./designerPanel";
import { workspaceRoot } from "./irStore";
import { writeLossLedgerTo } from "./lossLedgerFile";
import { displayPath } from "./userCopy";
import { tHost } from "./hostCopy";
import { showError } from "./hostErrors";
import type { HostLogger } from "./hostLog";
import { redactForLog } from "./redaction";
import {
  materializeReportModels,
  projectFolderForRef,
  sampleDataForReportset,
} from "./project/host";
import type { ProjectDiagnostic } from "./project/workspace";
import {
  LoadedReportset,
  ReportsetRef,
  SAMPLE_DATA_FILENAME,
  classifyReportsetUris,
  loadReportset,
  packReportsetToBytes,
  readReportsetSampleData,
  reportsetPath,
  saveReportset,
} from "./reportset";

/** The custom editor view type (distinct from the legacy WebviewPanel id). */
export const DESIGNER_VIEW_TYPE = "rptStudio.designerEditor";

function projectLoadContext(ref: ReportsetRef): { folder: string; root: string } {
  const root = workspaceRoot()?.fsPath ?? ref.root.fsPath;
  const folder = projectFolderForRef({
    id: ref.id,
    form: ref.form,
    rootPath: ref.root.fsPath,
  });
  return { folder, root };
}

function surfaceProjectDiagnostics(
  ref: ReportsetRef,
  errors: ProjectDiagnostic[],
  warnings: ProjectDiagnostic[],
  sampleError?: ProjectDiagnostic
): void {
  for (const entry of [...errors, ...warnings, ...(sampleError ? [sampleError] : [])]) {
    DesignerPanel.log?.appendLine(
      redactForLog(
        `rpt-studio project ${entry.code} ${entry.path ?? ""}: ${entry.message}`
      )
    );
  }
  if (errors.length > 0) {
    void vscode.window.showWarningMessage(
      tHost("modelRefProblems", {
        reportset: ref.id,
        count: errors.length,
        message: errors[0]?.message ?? "",
      })
    );
  }
  if (sampleError) {
    void vscode.window.showWarningMessage(
      tHost("projectSampleInvalid", { message: sampleError.message })
    );
  }
}

/**
 * D021 W5: designer load materializes `dataSources[].modelRef` into inline
 * models for the canvas/data view/validation while keeping the original
 * linked IR (`sourceIr`) so saves restore `modelRef` in the workspace `.rpts`.
 * The project shared sample is the fallback when the reportset has none.
 */
function materializeDesignerLoad(
  ref: ReportsetRef,
  loaded: LoadedReportset
): DesignerDocumentLoad {
  const { folder, root } = projectLoadContext(ref);
  const materialized = materializeReportModels(loaded.ir, folder, root);
  const selection = sampleDataForReportset(
    folder,
    loaded.sampleData,
    undefined,
    root
  );
  const projectSample =
    selection.origin === "project" ? selection.data : undefined;
  surfaceProjectDiagnostics(
    ref,
    materialized.errors,
    materialized.warnings,
    selection.error
  );
  return {
    ...loaded,
    ir: materialized.ir,
    sourceIr: loaded.ir,
    projectSample,
  };
}

const realIo: DesignerDocumentIo = {
  load: async (ref) =>
    materializeDesignerLoad(ref, await loadReportset(ref)),
  save: (ref, ir, assets, sampleData, manifestText) =>
    saveReportset(ref, ir, assets, sampleData, manifestText),
  pack: (ref, ir, assets, sampleData, manifestText) =>
    packReportsetToBytes(ref, ir, assets, sampleData, manifestText),
  canonical: (ir) => canonicalIrText(ir),
};

async function exists(uri: vscode.Uri): Promise<boolean> {
  try {
    await vscode.workspace.fs.stat(uri);
    return true;
  } catch {
    return false;
  }
}

let saveAsSequence = 0;

/** Save As writes the user-chosen destination atomically (temp + rename): a
 * failed write leaves the previous file intact (PR11: no partial write). */
async function writeUriAtomic(
  destination: vscode.Uri,
  bytes: Uint8Array
): Promise<void> {
  saveAsSequence += 1;
  const name = destination.path.split("/").pop() ?? "report";
  const temp = vscode.Uri.joinPath(
    destination,
    "..",
    `.${name}.tmp-${process.pid}-${saveAsSequence}`
  );
  try {
    await vscode.workspace.fs.writeFile(temp, bytes);
    await vscode.workspace.fs.rename(temp, destination, { overwrite: true });
  } catch (err) {
    await vscode.workspace.fs.delete(temp, { useTrash: false }).then(
      () => undefined,
      () => undefined
    );
    throw err;
  }
}

/**
 * Resolves the opened resource to a reportset. The container form is detected
 * by the manifest path (`<id>.rpts/<id>.rpts`), never by the selector alone.
 * A sibling form of the same id is a loud ambiguity (the classifier only saw
 * the opened path, so the provider checks the sibling explicitly).
 */
async function resolveRefForUri(uri: vscode.Uri): Promise<ReportsetRef> {
  const root = workspaceRoot() ?? vscode.Uri.joinPath(uri, "..");
  const candidates = classifyReportsetUris([uri], root);
  const candidate = candidates[0];
  if (!candidate) {
    throw new Error(tHost("editorNotReportset", { path: uri.fsPath }));
  }
  if (candidate.error) {
    throw new Error(candidate.error);
  }
  if (candidate.ambiguous) {
    throw new Error(tHost("editorBothFormsKeep", { id: candidate.id }));
  }
  if (candidate.form === "legacy") {
    const file = vscode.Uri.joinPath(candidate.root, `${candidate.id}.rpts`);
    const container = vscode.Uri.joinPath(
      candidate.root,
      `${candidate.id}.rpts`,
      `${candidate.id}.rpts`
    );
    if ((await exists(file)) || (await exists(container))) {
      throw new Error(tHost("editorLegacyShadowed", { id: candidate.id }));
    }
  }
  if (candidate.form === "sealed") {
    const parent = candidate.root;
    const file = vscode.Uri.joinPath(parent, `${candidate.id}.rpts`);
    const container = vscode.Uri.joinPath(
      parent,
      `${candidate.id}.rpts`,
      `${candidate.id}.rpts`
    );
    if ((await exists(file)) || (await exists(container))) {
      throw new Error(tHost("editorBothFormsResolve", { id: candidate.id }));
    }
  } else {
    const sealedDir =
      candidate.form === "container"
        ? vscode.Uri.joinPath(candidate.root, "..")
        : candidate.root;
    const sealed = vscode.Uri.joinPath(sealedDir, `${candidate.id}.rptz`);
    if (await exists(sealed)) {
      throw new Error(tHost("editorBothFormsResolve", { id: candidate.id }));
    }
  }
  return candidate;
}

/** Restores a hot-exit backup (the `.rptz` bytes written by the provider). */
async function loadFromBackup(
  ref: ReportsetRef,
  backupId: string
): Promise<LoadedReportset> {
  const backup = vscode.Uri.parse(backupId);
  const bytes = await vscode.workspace.fs.readFile(backup);
  const loaded = loadBytes(bytes);
  // A dirty backup carries the live IR JSON (draft-safe); a clean one carries
  // the exact manifest text, which may be a legacy version that needs migration.
  const parsed = JSON.parse(loaded.manifest) as {
    schemaVersion?: string;
  } & Partial<LoadedReportset["ir"]>;
  const migrated =
    parsed.schemaVersion === "2"
      ? { ir: parsed as LoadedReportset["ir"], warnings: [], migrated: false }
      : migrateReport(loaded.manifest);
  return {
    ref,
    ir: migrated.ir,
    manifestText: loaded.manifest,
    assets: loaded.assets,
    sampleData: loaded.sampleData ?? undefined,
    warnings: migrated.warnings,
    migrated: migrated.migrated,
  };
}

export class DesignerEditorProvider
  implements vscode.CustomEditorProvider<DesignerDocument>
{
  public static current: DesignerEditorProvider | undefined;

  private readonly changeEmitter =
    new vscode.EventEmitter<vscode.CustomDocumentEditEvent<DesignerDocument>>();
  public readonly onDidChangeCustomDocument = this.changeEmitter.event;
  public readonly supportsMultipleEditorsPerDocument = true;

  /** Live documents keyed by their resource URI (all views, not just the active one). */
  private readonly documents = new Map<string, DesignerDocument>();
  private readonly views = new Map<DesignerDocument, Set<DesignerPanel>>();
  /** Suppresses the file watcher immediately after our own writes. */
  private readonly lastSaveAt = new Map<string, number>();
  private readonly reconciling = new Set<string>();

  public constructor(
    private readonly extensionUri: vscode.Uri,
    private readonly logger?: HostLogger
  ) {
    DesignerEditorProvider.current = this;
  }

  /** The live document editing `ref`, active or background. */
  public documentFor(ref: ReportsetRef): DesignerDocument | undefined {
    const key = reportsetPath(ref).toString();
    for (const document of this.documents.values()) {
      if (reportsetPath(document.reportset).toString() === key) {
        return document;
      }
    }
    return undefined;
  }

  /** Every live document, active or background (DM3 companion files find the
   * container that owns them). */
  public liveDocuments(): DesignerDocument[] {
    return [...this.documents.values()];
  }

  /** The reportset a live document is bound to, by resource URI. */
  public refForUri(uri: vscode.Uri): ReportsetRef | undefined {
    return this.documents.get(uri.toString())?.reportset;
  }

  /** Save the live document for `ref`, active or background. Used before a
   * destructive conversion reads the source form. */
  public async saveDocumentFor(
    ref: ReportsetRef,
    force = false,
    trigger = "conversion",
    reopen = true
  ): Promise<boolean> {
    const document = this.documentFor(ref);
    if (!document) {
      return true;
    }
    if (!(await this.confirmUnknownProperties(document))) {
      return false;
    }
    this.assertValid(document);
    const startedAt = Date.now();
    this.lastSaveAt.set(document.uri.toString(), Date.now());
    let result: Awaited<ReturnType<DesignerDocument["save"]>>;
    try {
      result = await document.save(force);
    } catch (err) {
      this.logger?.warn("save.failed", () => ({
        reportset: document.reportset.id,
        form: document.reportset.form,
        trigger,
        error: err instanceof Error ? err.message : String(err),
      }));
      throw err;
    }
    this.lastSaveAt.set(document.uri.toString(), Date.now());
    this.logger?.info("save", () => ({
      reportset: document.reportset.id,
      form: document.reportset.form,
      trigger,
      force,
      ms: Date.now() - startedAt,
    }));
    DesignerPanel.onReportsetChanged?.(result.ref);
    // A legacy save promotes to the canonical file: reopen the new resource
    // and close the tab bound to the legacy file (same rule as saveCustomDocument).
    // A background Build All save passes reopen = false: the build re-scans the
    // canonical file, and reopening would dismiss its pending target QuickPick.
    if (reopen && reportsetPath(result.ref).toString() !== document.uri.toString()) {
      await this.reopen(document, result.ref);
    }
    return true;
  }

  public async openCustomDocument(
    uri: vscode.Uri,
    openContext: vscode.CustomDocumentOpenContext,
    _token: vscode.CancellationToken
  ): Promise<DesignerDocument> {
    const ref = await resolveRefForUri(uri);
    const loaded = openContext.backupId
      ? materializeDesignerLoad(
          ref,
          await loadFromBackup(ref, openContext.backupId)
        )
      : await realIo.load(ref);
    const document = new DesignerDocument(uri, ref, loaded, realIo);
    if (openContext.backupId) {
      // The backup carries unsaved edits: keep the dirty marker accurate.
      document.markRestored();
    }
    document.onDidChangeCustomDocument((event) => this.changeEmitter.fire(event));
    document.onDidDispose(() => {
      this.documents.delete(uri.toString());
      this.views.delete(document);
      this.lastSaveAt.delete(uri.toString());
    });
    this.documents.set(uri.toString(), document);
    return document;
  }

  public async resolveCustomEditor(
    document: DesignerDocument,
    panel: vscode.WebviewPanel,
    _token: vscode.CancellationToken
  ): Promise<void> {
    panel.webview.options = {
      enableScripts: true,
      localResourceRoots: [
        vscode.Uri.joinPath(this.extensionUri, "webview", "dist"),
        vscode.Uri.joinPath(this.extensionUri, "runtime", "dist"),
      ],
    };
    const view = DesignerPanel.attach(panel, document, this.extensionUri);
    document.attach(view);
    const documentViews = this.views.get(document) ?? new Set<DesignerPanel>();
    documentViews.add(view);
    this.views.set(document, documentViews);
    panel.onDidChangeViewState((event) => {
      if (event.webviewPanel.active) {
        view.activate();
      }
    });
    if (panel.active || !DesignerPanel.current) {
      view.activate();
    }
    panel.onDidDispose(() => {
      document.detach(view);
      const views = this.views.get(document);
      views?.delete(view);
      if (views && views.size === 0) {
        this.views.delete(document);
      }
    });
  }

  public async saveCustomDocument(
    document: DesignerDocument,
    _token: vscode.CancellationToken
  ): Promise<void> {
    if (!(await this.confirmUnknownProperties(document))) {
      return;
    }
    this.assertValid(document);
    // Suppress the watcher before the write: the file event may arrive before
    // `document.save()` returns.
    const startedAt = Date.now();
    this.lastSaveAt.set(document.uri.toString(), Date.now());
    let result: Awaited<ReturnType<DesignerDocument["save"]>>;
    try {
      result = await document.save();
    } catch (err) {
      this.logger?.warn("save.failed", () => ({
        reportset: document.reportset.id,
        form: document.reportset.form,
        trigger: "save",
        error: err instanceof Error ? err.message : String(err),
      }));
      throw err;
    }
    this.lastSaveAt.set(document.uri.toString(), Date.now());
    this.logger?.info("save", () => ({
      reportset: document.reportset.id,
      form: document.reportset.form,
      trigger: "save",
      ms: Date.now() - startedAt,
    }));
    DesignerPanel.onReportsetChanged?.(result.ref);
    if (reportsetPath(result.ref).toString() !== document.uri.toString()) {
      // A legacy save promoted the canonical form: reopen the new resource and
      // close the tab bound to the legacy file (never a stale editor).
      await this.reopen(document, result.ref);
    }
  }

  public async saveCustomDocumentAs(
    document: DesignerDocument,
    destination: vscode.Uri,
    _token: vscode.CancellationToken
  ): Promise<void> {
    if (!(await this.confirmUnknownProperties(document))) {
      return;
    }
    this.assertValid(document);
    const lower = destination.path.toLowerCase();
    const name = destination.path.split("/").pop() ?? "report";
    const startedAt = Date.now();
    try {
      if (lower.endsWith(".rpts")) {
        // Workspace form keeps linked `modelRef`s; sealed packs materialize.
        const workspaceIr = document.workspaceIr();
        await writeUriAtomic(
          destination,
          Buffer.from(realIo.canonical(workspaceIr), "utf8")
        );
        await writeLossLedgerTo(vscode.Uri.joinPath(destination, ".."), workspaceIr);
      } else if (lower.endsWith(".rptz")) {
        const bytes = await packReportsetToBytes(
          document.reportset,
          document.ir,
          document.assets,
          document.sampleData,
          realIo.canonical(document.ir)
        );
        await writeUriAtomic(destination, bytes);
        await writeLossLedgerTo(vscode.Uri.joinPath(destination, ".."), document.ir);
      } else {
        throw new Error(tHost("editorSaveAsUnsupported"));
      }
    } catch (err) {
      this.logger?.warn("save.failed", () => ({
        reportset: document.reportset.id,
        form: document.reportset.form,
        trigger: "save-as",
        file: name,
        error: err instanceof Error ? err.message : String(err),
      }));
      throw err;
    }
    this.logger?.info("save", () => ({
      reportset: document.reportset.id,
      form: lower.endsWith(".rptz") ? "sealed" : "file",
      trigger: "save-as",
      file: name,
      ms: Date.now() - startedAt,
    }));
  }

  /**
   * D020 / WP40: a document loaded with unknown properties is saved only after
   * an explicit confirmation. The core writer drops them (the canonical v2
   * shape), so silence here would be data loss; the acceptance is per document
   * and the next reload re-checks the file.
   */
  private async confirmUnknownProperties(
    document: DesignerDocument
  ): Promise<boolean> {
    if (document.unknownProperties.length === 0) {
      return true;
    }
    const detail = document.unknownProperties.slice(0, 8).join("\n");
    const choice = await vscode.window.showWarningMessage(
      tHost("editorUnknownProperties", {
        count: document.unknownProperties.length,
      }),
      { modal: true, detail },
      tHost("actionSaveAnyway")
    );
    if (choice !== tHost("actionSaveAnyway")) {
      return false;
    }
    document.acknowledgeUnknownProperties();
    return true;
  }

  private assertValid(document: DesignerDocument): void {
    const report = validateReport(JSON.stringify(document.ir));
    if (report.errors.length === 0) {
      return;
    }
    const detail = report.errors
      .slice(0, 8)
      .map((finding) => {
        const path = finding.path ? ` (${finding.path})` : "";
        return `${finding.code}: ${finding.message}${path}`;
      })
      .join("\n");
    void showError(
      "editorValidationFailed",
      { count: report.errors.length },
      { modal: true, detail }
    );
    throw new Error(tHost("editorValidationThrown"));
  }

  public async revertCustomDocument(
    document: DesignerDocument,
    _token: vscode.CancellationToken
  ): Promise<void> {
    await document.reload();
  }

  public async backupCustomDocument(
    document: DesignerDocument,
    context: vscode.CustomDocumentBackupContext,
    _token: vscode.CancellationToken
  ): Promise<vscode.CustomDocumentBackup> {
    const bytes = await document.backup();
    await vscode.workspace.fs.writeFile(context.destination, bytes);
    return {
      id: context.destination.toString(),
      delete: async () => {
        await vscode.workspace.fs.delete(context.destination, { useTrash: false });
      },
    };
  }

  /**
   * A form conversion replaced the resource URI: open the new form and close
   * the tab bound to the old (deleted) resource. Explicit, never a guess.
   */
  public async reopen(document: DesignerDocument, ref: ReportsetRef): Promise<void> {
    await vscode.commands.executeCommand(
      "vscode.openWith",
      reportsetPath(ref),
      DESIGNER_VIEW_TYPE
    );
    for (const tab of this.customTabsFor(document.uri)) {
      await vscode.window.tabGroups.close(tab);
    }
  }

  /**
   * A conversion rewrote the reportset in place or changed its form. Every
   * open view (active or background) is closed and the new resource is opened;
   * the conversion already wrote the current IR, so no dirty prompt can lose
   * data. Returns false when no designer was open on the old ref.
   */
  public async reopenAll(oldRef: ReportsetRef, newRef: ReportsetRef): Promise<boolean> {
    const oldUri = reportsetPath(oldRef);
    const newUri = reportsetPath(newRef);
    const tabs = this.customTabsFor(oldUri);
    const hadDocument = this.documents.has(oldUri.toString());
    if (tabs.length === 0 && !hadDocument) {
      return false;
    }
    const same = oldUri.toString() === newUri.toString();
    if (!same) {
      await vscode.commands.executeCommand("vscode.openWith", newUri, DESIGNER_VIEW_TYPE);
    }
    if (tabs.length > 0) {
      await vscode.window.tabGroups.close(tabs);
    }
    if (same) {
      await vscode.commands.executeCommand("vscode.openWith", newUri, DESIGNER_VIEW_TYPE);
    }
    return true;
  }

  /** The container's `sample-data.json` changed: every live document follows,
   * even when the text editor is the active surface. */
  public async refreshSampleDataForUri(uri: vscode.Uri): Promise<boolean> {
    let handled = false;
    for (const document of this.documents.values()) {
      if (document.reportset.form !== "container") {
        continue;
      }
      const sample = vscode.Uri.joinPath(
        document.reportset.root,
        SAMPLE_DATA_FILENAME
      );
      if (sample.toString() !== uri.toString()) {
        continue;
      }
      const reportSample = await readReportsetSampleData(document.reportset);
      const { folder, root } = projectLoadContext(document.reportset);
      const selection = sampleDataForReportset(
        folder,
        reportSample,
        undefined,
        root
      );
      if (selection.error) {
        DesignerPanel.log?.appendLine(
          redactForLog(
            `rpt-studio project ${selection.error.code}: ${selection.error.message}`
          )
        );
      }
      document.setSampleData(
        reportSample,
        selection.origin === "project" ? selection.data : undefined
      );
      handled = true;
    }
    return handled;
  }

  /** Suppress the reconciliation prompt while a command rewrites/deletes the
   * resource (conversions, promotions). */
  public suppressReconcile(uri: vscode.Uri, ms = 5000): void {
    this.lastSaveAt.set(uri.toString(), Date.now() + ms);
  }

  /** File-change-on-disk reconciliation (WP29): clean documents reload
   * silently; dirty ones prompt before replacing the in-memory edits. Our own
   * saves are suppressed for two seconds. */
  public async reconcile(uri: vscode.Uri): Promise<void> {
    const key = uri.toString();
    if (Date.now() - (this.lastSaveAt.get(key) ?? 0) < 2000) {
      return;
    }
    const document = this.documents.get(key);
    if (!document || this.reconciling.has(key)) {
      return;
    }
    this.reconciling.add(key);
    try {
      const first = reconcileAction(document.dirty);
      if (first === "reload") {
        await document.reload();
        return;
      }
      const choice = await vscode.window.showWarningMessage(
        tHost("editorChangedOnDisk", {
          path: displayPath(document.uri.fsPath, workspaceRoot()?.fsPath),
        }),
        tHost("actionRevert"),
        tHost("actionKeepMyChanges")
      );
      const action = reconcileAction(
        true,
        choice === tHost("actionRevert") ? "revert" : "keep"
      );
      if (action !== "reload") {
        return;
      }
      const view = [...(this.views.get(document) ?? [])][0];
      if (view) {
        view.focus();
        await vscode.commands.executeCommand("workbench.action.files.revert");
      } else {
        await document.reload();
      }
    } catch (err) {
      void vscode.window.showWarningMessage(
        tHost("editorReloadFailed", {
          path: displayPath(document.uri.fsPath, workspaceRoot()?.fsPath),
          message: err instanceof Error ? err.message : String(err),
        })
      );
    } finally {
      this.reconciling.delete(key);
    }
  }

  private customTabsFor(uri: vscode.Uri): vscode.Tab[] {
    const key = uri.toString();
    const tabs: vscode.Tab[] = [];
    for (const group of vscode.window.tabGroups.all) {
      for (const tab of group.tabs) {
        if (
          tab.input instanceof vscode.TabInputCustom &&
          tab.input.uri.toString() === key
        ) {
          tabs.push(tab);
        }
      }
    }
    return tabs;
  }

  /** The canonical resource a ref opens (manifest for `.rpts`, file for `.rptz`). */
  public static uriFor(ref: ReportsetRef): vscode.Uri {
    return reportsetPath(ref);
  }
}
