// WP28a: the custom-editor document model (D017 amendment / WP24.5). One
// document per resource owns the IR, assets and sample data; views are
// attached webviews that never mutate the document directly. Every canvas op
// becomes one `CustomDocumentEditEvent` carrying before/after IR snapshots, so
// VS Code owns the undo/redo stack. The I/O boundary is injected: the provider
// supplies the real reportset functions, tests supply fakes.
import * as vscode from "vscode";
import type { ProjectIR } from "./ir";
import type { CoreFinding } from "./coreWasm";
import type { LoadedReportset, ReportsetRef, SaveReportsetResult } from "./reportset";
import { restoreLinkedModelRefs } from "./project/host";

/** A reportset load augmented with its project context (D021 W5). */
export interface DesignerDocumentLoad extends LoadedReportset {
  /** Original workspace IR before `modelRef` materialization (kept for save). */
  sourceIr?: ProjectIR;
  /** Project shared sample fallback when the reportset has no sample-data. */
  projectSample?: unknown;
}

/** The reportset operations the document needs (real impl in designerEditor). */
export interface DesignerDocumentIo {
  load(ref: ReportsetRef): Promise<LoadedReportset>;
  save(
    ref: ReportsetRef,
    ir: ProjectIR,
    assets: Record<string, string>,
    sampleData?: unknown,
    manifestText?: string
  ): Promise<SaveReportsetResult>;
  pack(
    ref: ReportsetRef,
    ir: ProjectIR,
    assets: Record<string, string>,
    sampleData?: unknown,
    manifestText?: string
  ): Promise<Uint8Array>;
  /** Canonical manifest text after a save (byte-exact packs). */
  canonical(ir: ProjectIR): string;
}

/** The view surface the document broadcasts to (DesignerPanel implements it). */
export interface DesignerDocumentView {
  acceptDocumentIr(ir: ProjectIR): void;
  acceptDocumentState(state: {
    reportset: ReportsetRef;
    ir: ProjectIR;
    assets: Record<string, string>;
    sampleData?: unknown;
    projectSample?: unknown;
  }): void;
  acceptSampleData(sampleData: unknown, projectSample?: unknown): void;
  /** D020 / WP33: the asset map changed (add/remove) without an IR edit. */
  acceptDocumentAssets?(assets: Record<string, string>): void;
}

/**
 * The external-change policy (WP29, PR11): a clean document reloads silently;
 * a dirty one asks, and only an explicit revert discards the in-memory edits.
 * The provider maps the prompt answer onto this pure decision so the matrix
 * test pins it without a VS Code host.
 */
export type ReconcileChoice = "revert" | "keep";
export type ReconcileAction = "reload" | "keep" | "ask";

/** The `property.unknown` paths of a load (D020 / WP40). */
function unknownPropertiesFrom(warnings: CoreFinding[]): string[] {
  return warnings
    .filter((finding) => finding.code === "property.unknown")
    .map((finding) => finding.path ?? finding.message);
}

export function reconcileAction(
  dirty: boolean,
  choice?: ReconcileChoice
): ReconcileAction {
  if (!dirty) {
    return "reload";
  }
  if (choice === "revert") {
    return "reload";
  }
  if (choice === "keep") {
    return "keep";
  }
  return "ask";
}

export class DesignerDocument implements vscode.CustomDocument {
  public reportset: ReportsetRef;
  public ir: ProjectIR;
  /** Workspace save form (original `modelRef` topology) before materialization. */
  public sourceIr: ProjectIR;
  public assets: Record<string, string>;
  public sampleData?: unknown;
  /** Project shared sample used only when the reportset has no sample-data. */
  public projectSample?: unknown;
  public manifestText?: string;
  public migrated: boolean;
  /** Unknown v2 properties the reader warned about (D020 / WP40). */
  public unknownProperties: string[];
  /** Host-side dirty flag for the status bar (VS Code owns the title dot). */
  public dirty = false;
  /** The last saved/loaded IR (JSON) — dirty is derived from it, so undoing
   * back to the save point clears the host flag too. */
  private savedSnapshot: string;

  private readonly changeEmitter =
    new vscode.EventEmitter<vscode.CustomDocumentEditEvent<DesignerDocument>>();
  public readonly onDidChangeCustomDocument = this.changeEmitter.event;
  private readonly disposeEmitter = new vscode.EventEmitter<void>();
  public readonly onDidDispose = this.disposeEmitter.event;
  private readonly views = new Set<DesignerDocumentView>();

  public constructor(
    public readonly uri: vscode.Uri,
    reportset: ReportsetRef,
    loaded: LoadedReportset,
    private readonly io: DesignerDocumentIo
  ) {
    const source = loaded as DesignerDocumentLoad;
    this.reportset = reportset;
    this.ir = loaded.ir;
    this.sourceIr = source.sourceIr ?? loaded.ir;
    this.assets = loaded.assets;
    this.sampleData = loaded.sampleData;
    this.projectSample = source.projectSample;
    this.manifestText = loaded.manifestText;
    this.migrated = loaded.migrated;
    this.unknownProperties = unknownPropertiesFrom(loaded.warnings);
    this.savedSnapshot = JSON.stringify(this.ir);
  }

  public attach(view: DesignerDocumentView): void {
    this.views.add(view);
  }

  public detach(view: DesignerDocumentView): void {
    this.views.delete(view);
  }

  public viewCount(): number {
    return this.views.size;
  }

  /**
   * One canvas op: the document takes the new snapshot and fires one edit
   * event. Undo/redo restore the snapshots and broadcast to every view.
   */
  public applyEdit(before: ProjectIR, after: ProjectIR, label: string): void {
    this.ir = after;
    this.syncDirty();
    this.broadcastIr(after);
    this.changeEmitter.fire({
      document: this,
      label,
      undo: () => {
        this.ir = before;
        this.syncDirty();
        this.broadcastIr(before);
      },
      redo: () => {
        this.ir = after;
        this.syncDirty();
        this.broadcastIr(after);
      },
    });
  }

  /** The on-disk `sample-data.json` changed: all views follow. */
  public setSampleData(
    sampleData: unknown,
    projectSample: unknown = this.projectSample
  ): void {
    this.sampleData = sampleData;
    this.projectSample = projectSample;
    for (const view of this.views) {
      view.acceptSampleData(sampleData, projectSample);
    }
  }

  /** The project shared sample changed (or the report override was removed). */
  public setProjectSample(projectSample: unknown): void {
    this.projectSample = projectSample;
    for (const view of this.views) {
      view.acceptSampleData(this.sampleData, projectSample);
    }
  }

  /** `true` when the document was loaded from a linked `modelRef` report. */
  public hasLinkedModelRefs(): boolean {
    return (this.sourceIr.dataSources ?? []).some(
      (source) => (source as { modelRef?: unknown }).modelRef !== undefined
    );
  }

  /**
   * The workspace `.rpts` save form: linked sources keep `modelRef` and drop
   * the materialized inline model; other edits are preserved. Sealed packs
   * use the materialized `ir` instead (self-contained).
   */
  public workspaceIr(): ProjectIR {
    return this.hasLinkedModelRefs()
      ? restoreLinkedModelRefs(this.ir, this.sourceIr)
      : this.ir;
  }

  /** D020 / WP33: one asset entered the reportset (copy/pick). The asset map
   * is not part of the IR undo stack; the paired `image.source` edit is. */
  public addAsset(path: string, base64: string): void {
    this.assets = { ...this.assets, [path]: base64 };
    this.dirty = true;
    for (const view of this.views) {
      view.acceptDocumentAssets?.(this.assets);
    }
  }

  /** D020 / WP33: one asset left the reportset (explicit delete). */
  public removeAsset(path: string): void {
    const next = { ...this.assets };
    delete next[path];
    this.assets = next;
    this.dirty = true;
    for (const view of this.views) {
      view.acceptDocumentAssets?.(this.assets);
    }
  }

  /** A form conversion/reload replaced the whole state (explicit, never a guess). */
  public applyState(
    state: {
      reportset: ReportsetRef;
      ir: ProjectIR;
      sourceIr?: ProjectIR;
      assets: Record<string, string>;
      sampleData?: unknown;
      projectSample?: unknown;
      manifestText?: string;
      warnings?: CoreFinding[];
    },
    dirty = false
  ): void {
    this.reportset = state.reportset;
    this.ir = state.ir;
    this.sourceIr = state.sourceIr ?? state.ir;
    this.assets = state.assets;
    this.sampleData = state.sampleData;
    this.projectSample = state.projectSample;
    // Always replace the manifest text: a conversion that omits it must never
    // leave the pre-conversion text behind for the next save.
    this.manifestText = state.manifestText;
    this.unknownProperties = unknownPropertiesFrom(state.warnings ?? []);
    this.savedSnapshot = JSON.stringify(this.ir);
    this.dirty = dirty;
    for (const view of this.views) {
      view.acceptDocumentState({
        reportset: this.reportset,
        ir: this.ir,
        assets: this.assets,
        sampleData: this.sampleData,
        projectSample: this.projectSample,
      });
    }
  }

  /** Validate through the v2 core and write the canonical form. `force` writes
   * the live IR even when the host-side dirty flag disagrees with the tab. */
  public async save(force = false): Promise<SaveReportsetResult> {
    const linked = this.hasLinkedModelRefs();
    const sealed = this.reportset.form === "sealed";
    // Workspace `.rpts` keeps `modelRef`; sealed packs materialize inline.
    const saveIr = linked && !sealed ? this.workspaceIr() : this.ir;
    // A clean v2 document preserves its exact manifest bytes; an edited or
    // migrated one must write the live IR (never stale legacy text). A linked
    // sealed manifest must be materialized (self-contained).
    const preserveText =
      !force && !this.dirty && !this.migrated && !(linked && sealed)
        ? this.manifestText
        : undefined;
    const result = await this.io.save(
      this.reportset,
      saveIr,
      this.assets,
      this.sampleData,
      preserveText
    );
    this.reportset = result.ref;
    this.manifestText = preserveText ?? this.io.canonical(saveIr);
    this.savedSnapshot = JSON.stringify(this.ir);
    this.dirty = false;
    return result;
  }

  /** Reload from disk after `revertCustomDocument` (or an explicit command). */
  public async reload(): Promise<void> {
    const loaded = (await this.io.load(this.reportset)) as DesignerDocumentLoad;
    this.applyState(
      {
        reportset: loaded.ref,
        ir: loaded.ir,
        sourceIr: loaded.sourceIr,
        assets: loaded.assets,
        sampleData: loaded.sampleData,
        projectSample: loaded.projectSample,
        manifestText: loaded.manifestText,
        warnings: loaded.warnings,
      },
      false
    );
    this.migrated = loaded.migrated;
  }

  /** The `.rptz` hot-exit backup (manifest + assets + sample data). A dirty
   * draft is packed as its live JSON so an invalid draft still survives hot
   * exit; save validates later. Linked reports pack the materialized inline
   * model (self-contained draft). */
  public async backup(): Promise<Uint8Array> {
    const manifest =
      this.dirty || this.hasLinkedModelRefs()
        ? this.io.canonical(this.ir)
        : this.manifestText;
    return this.io.pack(
      this.reportset,
      this.ir,
      this.assets,
      this.sampleData,
      manifest
    );
  }

  public dispose(): void {
    this.disposeEmitter.fire();
    this.disposeEmitter.dispose();
    this.views.clear();
    this.changeEmitter.dispose();
  }

  /** A hot-exit backup carries unsaved edits: mark the restored document dirty
   * against a baseline that no disk state can satisfy. */
  public markRestored(): void {
    this.savedSnapshot = "";
    this.dirty = true;
  }

  /** The user accepted the unknown-property loss for this document (WP40). */
  public acknowledgeUnknownProperties(): void {
    this.unknownProperties = [];
  }

  private syncDirty(): void {
    this.dirty = JSON.stringify(this.ir) !== this.savedSnapshot;
  }

  private broadcastIr(ir: ProjectIR): void {
    for (const view of this.views) {
      view.acceptDocumentIr(ir);
    }
  }
}
