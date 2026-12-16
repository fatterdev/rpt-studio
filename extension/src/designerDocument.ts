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
  }): void;
  acceptSampleData(sampleData: unknown): void;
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
  public assets: Record<string, string>;
  public sampleData?: unknown;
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
    this.reportset = reportset;
    this.ir = loaded.ir;
    this.assets = loaded.assets;
    this.sampleData = loaded.sampleData;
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
  public setSampleData(sampleData: unknown): void {
    this.sampleData = sampleData;
    for (const view of this.views) {
      view.acceptSampleData(sampleData);
    }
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
      assets: Record<string, string>;
      sampleData?: unknown;
      manifestText?: string;
      warnings?: CoreFinding[];
    },
    dirty = false
  ): void {
    this.reportset = state.reportset;
    this.ir = state.ir;
    this.assets = state.assets;
    this.sampleData = state.sampleData;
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
      });
    }
  }

  /** Validate through the v2 core and write the canonical form. `force` writes
   * the live IR even when the host-side dirty flag disagrees with the tab. */
  public async save(force = false): Promise<SaveReportsetResult> {
    // A clean v2 document preserves its exact manifest bytes; an edited or
    // migrated one must write the live IR (never stale legacy text).
    const preserveText =
      !force && !this.dirty && !this.migrated ? this.manifestText : undefined;
    const result = await this.io.save(
      this.reportset,
      this.ir,
      this.assets,
      this.sampleData,
      preserveText
    );
    this.reportset = result.ref;
    this.manifestText = preserveText ?? this.io.canonical(this.ir);
    this.savedSnapshot = JSON.stringify(this.ir);
    this.dirty = false;
    return result;
  }

  /** Reload from disk after `revertCustomDocument` (or an explicit command). */
  public async reload(): Promise<void> {
    const loaded = await this.io.load(this.reportset);
    this.applyState(
      {
        reportset: loaded.ref,
        ir: loaded.ir,
        assets: loaded.assets,
        sampleData: loaded.sampleData,
        manifestText: loaded.manifestText,
        warnings: loaded.warnings,
      },
      false
    );
    this.migrated = loaded.migrated;
  }

  /** The `.rptz` hot-exit backup (manifest + assets + sample data). A dirty
   * draft is packed as its live JSON so an invalid draft still survives hot
   * exit; save validates later. */
  public async backup(): Promise<Uint8Array> {
    return this.io.pack(
      this.reportset,
      this.ir,
      this.assets,
      this.sampleData,
      this.dirty ? JSON.stringify(this.ir) : this.manifestText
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
