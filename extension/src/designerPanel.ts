import * as vscode from "vscode";
import { BLOCK_ORDER, ROOT_BLOCK_ID, BlockFieldDef, BlockType } from "./blocks";
import {
  blockLabel,
  localizeFieldDefs,
  localizePageFields,
  pageLabel,
} from "./blockCopy";
import { resolveLocale } from "./i18n";
import {
  EditorUnit,
  fieldsForBlock,
  pageFields,
  visibilityFor,
} from "./propsModel";
import {
  ApplyResult,
  CanvasOp,
  applyOp,
  findNode,
  insertFrameFor,
  locateNode,
  nodePropsFromIr,
  resolveTarget,
} from "./canvasOps";
import { ProjectIR, ROOT_NODE_ID } from "./ir";
import { AssetChoice, assetChoices, imageNodeIdsForSource } from "./assets";
import { uiLocale, uiText } from "./locale";
import { dataSuggestions } from "./dataSuggestions";
import {
  hasDataModel,
  modelSources,
  planModelInsertion,
  relativePathInScope,
} from "./modelTree";
import { tHost } from "./hostCopy";
import { showWarning } from "./hostErrors";
import type { DesignerDocument, DesignerDocumentView } from "./designerDocument";
import { insertChoices } from "./insertChoices";
import { LossPatch } from "./lossLedger";
import { loadImportWasm } from "./importers/wasm";
import { redactForLog } from "./redaction";
import {
  ReportsetRef,
  reportsetPath,
} from "./reportset";
import {
  DESIGNER_COMMANDS,
  DesignerInboundMessage,
  parseDesignerMessage,
} from "./webviewMessages";
import { panelHtml } from "./webviewHtml";

/** The designer's view mode (design ⇄ data). */
export type DesignerMode = "design" | "data";

// Precision layer configuration (rulers/units/grid/smart guides), mirrored from
// workspace settings into the canvas webview and kept live on config changes.
export interface PrecisionConfig {
  unit: "mm" | "cm" | "in" | "pt" | "px";
  gridSize: number;
  showGrid: boolean;
  showRulers: boolean;
  showSmartGuides: boolean;
}

export function readPrecisionConfig(): PrecisionConfig {
  const c = vscode.workspace.getConfiguration("rpt-studio");
  const unit = c.get<string>("editorUnit", "mm");
  return {
    unit: (["mm", "cm", "in", "pt", "px"].includes(unit) ? unit : "mm") as PrecisionConfig["unit"],
    gridSize: c.get<number>("gridSize", 5),
    showGrid: c.get<boolean>("showGrid", false),
    showRulers: c.get<boolean>("showRulers", true),
    showSmartGuides: c.get<boolean>("showSmartGuides", true),
  };
}

// Host ⇄ canvas protocol (REWRITE-PLAN §6). The webview→host half is a closed,
// bounded schema (`webviewMessages.ts`, PR8): `save`/`history` are §9 keyboard
// conveniences handled by the host (canvas owns no editing state).

// Sidebar/Props commands are routed through the same op surface as canvas edits.
export type HostCommand =
  | { type: "insertBlock"; block: string }
  | { type: "selectBlock"; id: string }
  | { type: "applyProps"; id: string; props: Record<string, unknown> };

// Selection state mirrored from the canvas; drives the Props panel and Outline highlight.
export interface SelectionInfo {
  id: string | null;
  componentType?: string;
  fields?: Record<string, BlockFieldDef>;
  values?: Record<string, unknown>;
  focusFirst?: boolean;
  /** Props autocomplete (WP27b): declared/bound scalar paths. */
  fieldPaths?: string[];
  /** Props autocomplete (WP27b): repeat collection paths already in use. */
  collectionPaths?: string[];
  /** DM3: scope-aware model suggestions for the rich Props picker. */
  modelFields?: import("./modelTree").ModelFieldSuggestion[];
  modelCollections?: import("./modelTree").ModelFieldSuggestion[];
  /** Props unit conversion (WP30): millimetre values display in this unit. */
  editorUnit?: EditorUnit;
  /** D020 / WP33: the reportset image assets (picker list, thumbnails). */
  assets?: AssetChoice[];
}

const KIND_TO_TYPE: Record<string, BlockType> = {
  section: "Section",
  text: "Text",
  field: "Field",
  repeat: "Repeat",
  conditional: "Conditional",
  image: "Image",
  table: "Table",
  checkbox: "Checkbox",
  barcode: "Barcode",
  crosstab: "Crosstab",
  chart: "Chart",
};

/** The human label carried by a custom-document edit event (undo history). */
function opLabel(op: CanvasOp): string {
  const locale = resolveLocale(uiLocale());
  const block = (type: BlockType): string => blockLabel(type, locale);
  switch (op.op) {
    case "insert":
      return tHost("undoInsert", { block: block(op.block) });
    case "setProps":
      return tHost("undoEditProperties");
    case "move":
      return tHost("undoMoveBlock");
    case "remove":
      return tHost("undoDeleteBlock");
    case "duplicate":
      return tHost("undoDuplicateBlock");
    case "wrap":
      return tHost("undoWrap", { block: block(op.block) });
    case "resolveLoss":
      return tHost("undoResolveLoss");
    case "setDataSource":
      return tHost("undoSetDataSource");
    default:
      return tHost("undoEdit");
  }
}

export class DesignerPanel implements DesignerDocumentView {
  public static current: DesignerPanel | undefined;

  // Host-side hooks wired in activate(): tree refresh + props panel routing.
  public static onIrChanged?: (ir: ProjectIR) => void;
  public static onSelectionChanged?: (selection: SelectionInfo) => void;
  public static onClosed?: () => void;
  /** Design/Data view changed (status bar chip, title suffix). */
  public static onModeChanged?: (mode: DesignerMode) => void;
  /** A legacy save promotes the form (or a blank save mints a ref): the host
   * updates the working set and the Reportsets tree. */
  public static onReportsetChanged?: (ref: ReportsetRef) => void;
  /** The active editor changed: track its reportset as the working set. */
  public static onActivated?: (ref: ReportsetRef) => void;
  /** Host output channel for canvas failures (set in activate()). */
  public static log?: vscode.OutputChannel;
  private static lastChunkWarning: { message: string; at: number } | undefined;

  private readonly panel: vscode.WebviewPanel;
  private readonly document: DesignerDocument;
  private ir: ProjectIR;
  private reportset: ReportsetRef;
  private assets: Record<string, string>;
  private sampleData: unknown;
  /** Project shared sample fallback (D021 W5) when the reportset has none. */
  private projectSample: unknown;
  /** Webview URI of the expression engine's wasm (D014 / WP5). */
  private readonly wasmUri: vscode.Uri;
  private selectionId: string | null = null;
  private mode: DesignerMode = "design";
  private sample: unknown = undefined;
  private lastCreatedId: { id: string; at: number } | undefined;
  private disposed = false;

  /** WP28: attach a custom-editor webview to a shared document. */
  public static attach(
    panel: vscode.WebviewPanel,
    document: DesignerDocument,
    extensionUri: vscode.Uri
  ): DesignerPanel {
    return new DesignerPanel(extensionUri, document, panel);
  }

  private constructor(
    private readonly extensionUri: vscode.Uri,
    document: DesignerDocument,
    panel: vscode.WebviewPanel
  ) {
    this.document = document;
    this.ir = document.ir;
    this.reportset = document.reportset;
    this.assets = document.assets;
    this.sampleData = document.sampleData;
    this.projectSample = document.projectSample;
    this.panel = panel;
    // One web wasm copy ships: the standalone runtime package under
    // runtime/dist (the same bytes the bundleRuntime command emits). The
    // webview build no longer emits a duplicate under webview/dist.
    this.wasmUri = this.panel.webview.asWebviewUri(
      vscode.Uri.joinPath(extensionUri, "runtime", "dist", "rpt-runtime.wasm")
    );
    this.panel.webview.html = this.html(this.panel.webview);
    this.panel.onDidDispose(
      () => {
        this.disposed = true;
        this.configSubscription?.dispose();
        if (DesignerPanel.current === this) {
          DesignerPanel.current = undefined;
          DesignerPanel.onClosed?.();
        }
      },
      null,
      []
    );
    this.configSubscription = vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("rpt-studio")) {
        this.post({ type: "precision", precision: readPrecisionConfig() });
        // WP30: a unit change re-pushes the selection so Props re-renders the
        // millimetre values in the new editor unit (same-id: typed values stay).
        if (DesignerPanel.current === this && this.selectionId) {
          DesignerPanel.onSelectionChanged?.(this.selectionInfo(this.selectionId));
        }
      }
    });
    this.panel.webview.onDidReceiveMessage(
      (raw: unknown) => {
        const parsed = parseDesignerMessage(raw);
        if (!parsed.ok) {
          DesignerPanel.log?.appendLine(
            redactForLog(`rpt-studio: rejected webview message: ${parsed.reason}`)
          );
          return;
        }
        void this.onMessage(parsed.value);
      },
      null,
      []
    );
  }

  private configSubscription: vscode.Disposable | undefined;

  /** The custom-editor view became active: the sidebars follow it. */
  public activate(): void {
    if (this.disposed) {
      return;
    }
    DesignerPanel.current = this;
    DesignerPanel.onIrChanged?.(this.ir);
    DesignerPanel.onModeChanged?.(this.mode);
    DesignerPanel.onSelectionChanged?.(
      this.selectionId ? this.selectionInfo(this.selectionId) : { id: null }
    );
    // The active editor is the working reportset for commands/Reportsets.
    DesignerPanel.onActivated?.(this.reportset);
  }

  /** A document edit/undo/redo: update this view's IR and canvas. */
  public acceptDocumentIr(ir: ProjectIR): void {
    this.ir = ir;
    if (this.mode === "data") {
      // The model may have changed (import/edit): the generated sample follows.
      this.sample = undefined;
      this.sample = this.effectiveSample();
      this.post({ type: "ir", ir, sample: this.sample });
    } else {
      this.post({ type: "ir", ir });
    }
    // DM3: the Fields panel follows the model independently of the chunk.
    this.post({ type: "model", model: modelSources(ir) });
    if (DesignerPanel.current === this) {
      DesignerPanel.onIrChanged?.(ir);
    }
  }

  /** A form conversion/reload replaced the whole document state. */
  public acceptDocumentState(state: {
    reportset: ReportsetRef;
    ir: ProjectIR;
    assets: Record<string, string>;
    sampleData?: unknown;
    projectSample?: unknown;
  }): void {
    this.reportset = state.reportset;
    this.ir = state.ir;
    this.assets = state.assets;
    this.sampleData = state.sampleData;
    this.projectSample = state.projectSample;
    this.sample = undefined;
    this.sample = this.effectiveSample();
    this.postLoad();
  }

  /** The container's `sample-data.json` changed: the data view follows. */
  public acceptSampleData(sampleData: unknown, projectSample?: unknown): void {
    this.sampleData = sampleData;
    this.projectSample = projectSample;
    if (this.mode === "data") {
      this.sample = undefined;
      this.sample = this.effectiveSample();
      this.post({ type: "mode", mode: this.mode, sample: this.sample });
    }
  }

  /** D020 / WP33: the document's asset map changed (add/remove). */
  public acceptDocumentAssets(assets: Record<string, string>): void {
    this.assets = assets;
    this.post({ type: "assets", assets });
    // Props shows the picker list; refresh the same selection in place.
    if (DesignerPanel.current === this && this.selectionId) {
      DesignerPanel.onSelectionChanged?.(this.selectionInfo(this.selectionId));
    }
  }

  private async onMessage(msg: DesignerInboundMessage): Promise<void> {
    switch (msg.type) {
      case "ready":
        this.postLoad();
        break;
      case "edit":
        this.applyAndSync(msg.op);
        break;
      case "insertModel":
        if (msg.kind === "collection") {
          this.insertModelCollection(msg.path);
        } else {
          this.insertModelField(msg.path);
        }
        break;
      case "insertModelAt":
        this.insertModelAt(msg.path, msg.kind, msg.parentId, msg.index, msg.frame);
        break;
      case "selectionChanged":
        this.selectionId = msg.id;
        if (DesignerPanel.current === this) {
          DesignerPanel.onSelectionChanged?.(
            this.selectionInfo(msg.id, msg.componentType)
          );
        }
        break;
      case "pickImage":
        await vscode.commands.executeCommand("rpt-studio.addImageAsset", {
          id: msg.id,
        });
        break;
      case "insertHere":
        await this.insertHere(msg);
        break;
      case "save":
        await this.save();
        break;
      case "history":
        // VS Code owns the undo stack; the custom document's edit events
        // implement undo/redo and broadcast the restored snapshot.
        await vscode.commands.executeCommand(msg.dir === "redo" ? "redo" : "undo");
        break;
      case "command":
        if (msg.command === "rpt-studio.chunkError") {
          this.reportChunkError(msg.detail);
          break;
        }
        if (DESIGNER_COMMANDS.has(msg.command)) {
          await vscode.commands.executeCommand(msg.command);
        }
        break;
    }
  }

  private post(message: unknown): void {
    void this.panel.webview.postMessage(message);
  }

  private postLoad(): void {
    this.post({
      type: "load",
      ir: this.ir,
      precision: readPrecisionConfig(),
      mode: this.mode,
      sample: this.sample,
      // DM3: the Fields panel tree (sources → model nodes).
      model: modelSources(this.ir),
      locale: uiLocale(),
      // External image assets (v2 `image.source` paths): path -> base64.
      assets: this.assets,
      // The expression engine's wasm (D014 / WP5): the runtime client fetches
      // it once and registers the evaluator.
      wasmUri: this.wasmUri.toString(),
    });
    // The derived views (Refs/Outline/Losses) read the live IR — a freshly
    // opened or revealed designer must push it too, not only edits.
    if (DesignerPanel.current === this) {
      DesignerPanel.onIrChanged?.(this.ir);
    }
  }

  /**
   * Canvas insertion gesture (D017 / WP25): the hovered gap (flow) or the
   * anchor block (positioned) picks the slot, the QuickPick picks the block or
   * a declared field, and one op lands — one undo step. The existing
   * `createdId` path selects the new block and scrolls it into view.
   */
  private async insertHere(
    msg: Extract<DesignerInboundMessage, { type: "insertHere" }>
  ): Promise<void> {
    let parentId = msg.parentId ?? null;
    if (parentId === ROOT_NODE_ID) {
      parentId = null; // the canvas's root marker is the document list
    }
    let index = msg.index ?? null;
    let anchorId = msg.anchorId;
    if (anchorId) {
      const loc = locateNode(this.ir, anchorId);
      if (loc) {
        parentId = loc.parentId;
        index = loc.index + 1; // right after the anchor block
      } else {
        anchorId = undefined; // stale hint: keep the posted slot
      }
    }

    type InsertItem = vscode.QuickPickItem & {
      block?: BlockType;
      fieldPath?: string;
      collectionPath?: string;
      alias?: string;
    };
    const choices = insertChoices(this.ir, resolveLocale(uiLocale()));
    const items: InsertItem[] = [
      { label: tHost("insertBlocksSeparator"), kind: vscode.QuickPickItemKind.Separator },
    ];
    for (const choice of choices.blocks) {
      items.push({ label: choice.label, description: choice.description, block: choice.block });
    }
    items.push({ label: tHost("insertFieldsSeparator"), kind: vscode.QuickPickItemKind.Separator });
    if (choices.fields.length === 0) {
      // QuickPick has no per-item disabled flag: the hint carries no block, so
      // accepting it inserts nothing (the empty "nothing to pick" state).
      items.push({
        label: tHost("insertNoFields"),
        description: tHost("insertNoFieldsDescription"),
      });
    } else {
      for (const choice of choices.fields) {
        items.push({
          label: choice.label,
          description: choice.description,
          block: choice.block,
          fieldPath: choice.fieldPath,
        });
      }
    }
    if (choices.collections.length > 0) {
      items.push({
        label: tHost("insertCollectionsSeparator"),
        kind: vscode.QuickPickItemKind.Separator,
      });
      for (const choice of choices.collections) {
        items.push({
          label: choice.label,
          description: choice.description,
          block: choice.block,
          collectionPath: choice.collectionPath,
          alias: choice.alias,
        });
      }
    }
    const picked = await vscode.window.showQuickPick(items, {
      placeHolder: tHost("insertPlaceholder"),
      matchOnDescription: true,
    });
    if (!picked?.block) {
      return;
    }
    const inserted = this.applyOpAndSync({
      op: "insert",
      block: picked.block,
      parentId,
      index,
      frame: insertFrameFor(this.ir, parentId, index, anchorId),
      fieldPath: picked.fieldPath,
      collectionPath: picked.collectionPath,
      alias: picked.alias,
    });
    // D020 / WP33: a brand-new Image block has no source yet — open the
    // picker immediately (the empty box is never the end state of a gesture).
    if (inserted.ok && inserted.createdId && picked.block === "Image") {
      void vscode.commands.executeCommand("rpt-studio.addImageAsset", {
        id: inserted.createdId,
      });
    }
  }

  // Apply an op on the document IR: one edit event, broadcast to every view.
  private applyOpAndSync(op: CanvasOp, label?: string): ApplyResult {
    if (this.disposed) {
      return { ir: this.ir, ok: false, reason: tHost("designerClosedReason") };
    }
    const resolved: CanvasOp =
      op.op === "insert" && op.parentId === null && op.index === null
        ? { ...op, ...resolveTarget(this.ir, this.selectionId) }
        : op;
    // WP25: a positioned insert always lands at its gap, never stacked at
    // {0,0} — the Toolbox path gets the deterministic frame too.
    const placed: CanvasOp =
      resolved.op === "insert" && this.positioned && resolved.frame === undefined
        ? { ...resolved, frame: insertFrameFor(this.ir, resolved.parentId, resolved.index) }
        : resolved;
    return this.applyOpsAndSync([placed], label);
  }

  /** Folds several ops into ONE document edit (one undo step): a model insert
   * may create the Repeat chain and the Field in the same gesture. */
  private applyOpsAndSync(ops: CanvasOp[], label?: string): ApplyResult {
    if (this.disposed) {
      return { ir: this.ir, ok: false, reason: tHost("designerClosedReason") };
    }
    const before = this.ir;
    let ir = before;
    let createdId: string | undefined;
    for (const op of ops) {
      const placed: CanvasOp =
        op.op === "insert" && this.positioned && op.frame === undefined
          ? { ...op, frame: insertFrameFor(ir, op.parentId, op.index) }
          : op;
      const result = applyOp(ir, placed);
      if (!result.ok) {
        // Loud failure: an op that cannot be applied (invalid grid, unknown
        // parent, total-display rebinding) never mutates the IR silently.
        if (result.reason) {
          void showWarning("errorPrefixed", { message: result.reason });
        }
        return result;
      }
      ir = result.ir;
      createdId = result.createdId ?? createdId;
    }
    const last = ops[ops.length - 1];
    this.commitEdit(before, ir, createdId, label ?? opLabel(last));
    return { ir, ok: true, createdId };
  }

  /** The single commit point: one edit event, one selection follow-up. */
  private commitEdit(
    before: ProjectIR,
    after: ProjectIR,
    createdId: string | undefined,
    label: string
  ): void {
    this.ir = after;
    // The document takes the snapshot and fires one edit event; the broadcast
    // updates every view, including this one. A caller-specific label keeps the
    // workbench undo stack readable (Rename block vs Edit properties).
    this.document.applyEdit(before, after, label);
    if (!createdId) {
      return;
    }
    this.lastCreatedId = { id: createdId, at: Date.now() };
    // Select what was just inserted/duplicated so the next Delete/props action
    // targets the created block.
    this.selectionId = createdId;
    this.post({ type: "selectBlock", id: createdId });
    if (DesignerPanel.current === this) {
      DesignerPanel.onSelectionChanged?.(this.selectionInfo(createdId, undefined, true));
    }
  }

  /** Re-push the current selection (the model/suggestions changed under it). */
  public refreshSelection(): void {
    if (!this.selectionId) {
      return;
    }
    DesignerPanel.onSelectionChanged?.(this.selectionInfo(this.selectionId));
  }

  private applyAndSync(op: CanvasOp, label?: string): void {
    this.applyOpAndSync(op, label);
  }

  /** Resolve a loss occurrence (D014 / WP12): the patch lands with its
   * capability, the row leaves the ledger and `decisions[]` records it. A
   * script patch is compile-gated on the same engine the importers use. */
  public resolveLoss(occurrenceId: string, patch: LossPatch): ApplyResult {
    const script =
      patch?.kind === "binding" || patch?.kind === "visibility"
        ? patch.expr
        : patch?.kind === "filter"
          ? patch.filter
          : undefined;
    if (script) {
      let wasm: ReturnType<typeof loadImportWasm>;
      try {
        wasm = loadImportWasm(this.extensionUri);
      } catch (err) {
        return {
          ir: this.ir,
          ok: false,
          reason: tHost("designerExpressionUnavailable", {
            message: err instanceof Error ? err.message : String(err),
          }),
        };
      }
      try {
        wasm.compile_expr(script.source);
      } catch (err) {
        return {
          ir: this.ir,
          ok: false,
          reason: tHost("designerScriptNoCompile", {
            message: err instanceof Error ? err.message : String(err),
          }),
        };
      }
    }
    return this.applyOpAndSync({ op: "resolveLoss", occurrenceId, patch });
  }

  /** D020 / WP33: the picker list, cached per asset-map identity (decoding
   * every base64 payload on every selection would be wasteful). */
  private assetChoicesCache:
    | { assets: Record<string, string>; choices: AssetChoice[] }
    | undefined;

  private pickerAssets(): AssetChoice[] {
    if (this.assetChoicesCache?.assets !== this.assets) {
      this.assetChoicesCache = {
        assets: this.assets,
        choices: assetChoices(this.assets),
      };
    }
    return this.assetChoicesCache.choices;
  }

  private selectionInfo(id: string | null, componentType?: string, focusFirst = false): SelectionInfo {
    if (!id) {
      return { id: null };
    }
    const suggestions = dataSuggestions(this.ir, id);
    const visibility = visibilityFor(this.ir);
    const editorUnit = readPrecisionConfig().unit;
    const locale = resolveLocale(uiLocale());
    if (id === ROOT_NODE_ID || id === ROOT_BLOCK_ID) {
      return {
        id: ROOT_NODE_ID,
        componentType: pageLabel(locale),
        fields: localizePageFields(pageFields(visibility), locale),
        values: nodePropsFromIr(this.ir, ROOT_NODE_ID),
        focusFirst,
        editorUnit,
        ...suggestions,
      };
    }
    const node = findNode(this.ir, id);
    if (!node) {
      return { id, editorUnit };
    }
    const type = (componentType as BlockType | undefined) ?? KIND_TO_TYPE[node.kind];
    return {
      id,
      componentType: type ? blockLabel(type, locale) : node.kind,
      fields: type ? localizeFieldDefs(type, fieldsForBlock(type, visibility), locale) : {},
      values: nodePropsFromIr(this.ir, id),
      focusFirst: focusFirst || this.isFresh(id),
      editorUnit,
      assets: this.pickerAssets(),
      ...suggestions,
    };
  }

  private get positioned(): boolean {
    return this.ir.layout === "positioned";
  }

  private isFresh(id: string): boolean {
    const fresh = this.lastCreatedId;
    return !!fresh && fresh.id === id && Date.now() - fresh.at < 3000;
  }

  // Route a sidebar/props command through the host op surface.
  public forward(message: HostCommand): void {
    switch (message.type) {
      case "insertBlock": {
        if (!BLOCK_ORDER.includes(message.block as BlockType)) {
          return;
        }
        const inserted = this.applyOpAndSync({
          op: "insert",
          block: message.block as BlockType,
          parentId: null,
          index: null,
        });
        if (inserted.ok && inserted.createdId && message.block === "Image") {
          void vscode.commands.executeCommand("rpt-studio.addImageAsset", {
            id: inserted.createdId,
          });
        }
        break;
      }
      case "selectBlock":
        if (message.id === ROOT_NODE_ID || message.id === ROOT_BLOCK_ID) {
          // The root Page node is editable in Props without a canvas selection.
          this.selectionId = ROOT_NODE_ID;
          DesignerPanel.onSelectionChanged?.(this.selectionInfo(ROOT_NODE_ID));
          return;
        }
        this.selectionId = message.id;
        this.post(message); // canvas selection gesture (reveal lands with the d3 canvas)
        break;
      case "applyProps":
        this.applyAndSync({ op: "setProps", id: message.id, values: message.props });
        break;
    }
  }

  /** The block type of the current canvas selection (undefined when none). */
  public selectedBlockType(): BlockType | undefined {
    if (!this.selectionId) {
      return undefined;
    }
    const node = findNode(this.ir, this.selectionId);
    return node ? KIND_TO_TYPE[node.kind] : undefined;
  }

  /** D020 / WP33: the selected block when it is an Image (the picker target). */
  public selectedImageId(): string | undefined {
    if (!this.selectionId) {
      return undefined;
    }
    const node = findNode(this.ir, this.selectionId);
    return node?.kind === "image" ? node.id : undefined;
  }

  /** D020 / WP33: set `image.source` on one Image block (one undo step). The
   * current `fit` is preserved; a new placement defaults to `contain`. */
  public applyImageSource(id: string, source: string): boolean {
    const node = findNode(this.ir, id);
    if (!node || node.kind !== "image") {
      return false;
    }
    const fit = node.image?.fit ?? "contain";
    return this.applyOpAndSync(
      { op: "setProps", id, values: { "image.source": source, "image.fit": fit } },
      tHost("undoSetImageSource")
    ).ok;
  }

  /** D020 / WP33: the image node ids that reference one asset source. */
  public imageNodesUsing(source: string): string[] {
    return imageNodeIdsForSource(this.ir, source);
  }

  /** WP27b: insert a Field block bound to `fieldPath` through the WP25
   * placement (selection gap, deterministic positioned frame) — one op. */
  public insertField(fieldPath: string): boolean {
    if (!fieldPath) {
      return false;
    }
    this.revealIfHidden();
    this.applyAndSync({
      op: "insert",
      block: "Field",
      parentId: null,
      index: null,
      fieldPath,
    });
    return true;
  }

  /** WP27b: bind the selected Field block; refuses any other selection. */
  public bindField(fieldPath: string): boolean {
    if (!fieldPath || !this.selectionId) {
      return false;
    }
    return this.bindFieldAt(this.selectionId, fieldPath);
  }

  // ── DM3: model-driven insertion ──────────────────────────────────────────
  // The sidebar tree and the canvas Fields panel share these entry points: the
  // host plans the Repeat chain and commits one edit (one undo step).

  /** Insert a model leaf at the current selection scope. */
  public insertModelField(modelPath: string): boolean {
    const result = planModelInsertion(this.ir, modelPath, "field", {
      nodeId: this.selectionId,
    });
    if (!result.ok) {
      void showWarning("modelInsertRefused", { message: result.reason });
      return false;
    }
    this.revealIfHidden();
    return this.applyInsertionPlan(result.plan);
  }

  /** Insert a Repeat over a model collection at the current selection scope. */
  public insertModelCollection(modelPath: string): boolean {
    const result = planModelInsertion(this.ir, modelPath, "collection", {
      nodeId: this.selectionId,
    });
    if (!result.ok) {
      void showWarning("modelInsertRefused", { message: result.reason });
      return false;
    }
    this.revealIfHidden();
    return this.applyInsertionPlan(result.plan);
  }

  /** A canvas drop: the gesture owns the slot (and the positioned frame). */
  public insertModelAt(
    modelPath: string,
    kind: "field" | "collection",
    parentId: string | null,
    index: number | null,
    frame?: import("./ir").IrFrame
  ): boolean {
    const result = planModelInsertion(this.ir, modelPath, kind, {
      slot: { parentId, index },
    });
    if (!result.ok) {
      void showWarning("modelInsertRefused", { message: result.reason });
      return false;
    }
    return this.applyInsertionPlan(result.plan, frame);
  }

  /** Bind a model leaf to the selected data leaf (alias-relative in scope). */
  public bindModelField(modelPath: string): boolean {
    if (!this.selectionId) {
      void showWarning("fieldSelectBindable");
      return false;
    }
    const path = relativePathInScope(this.ir, this.selectionId, modelPath);
    if (!path) {
      void showWarning("modelBindOutOfScope");
      return false;
    }
    return this.bindFieldAt(this.selectionId, path);
  }

  private applyInsertionPlan(
    plan: import("./modelTree").ModelInsertionPlan,
    frame?: import("./ir").IrFrame
  ): boolean {
    const before = this.ir;
    let ir = before;
    let parentId = plan.parentId;
    let index = plan.index;
    let createdId: string | undefined;
    const positioned = ir.layout === "positioned";
    for (const [repeatIndex, repeat] of plan.repeats.entries()) {
      const op: CanvasOp = {
        op: "insert",
        block: "Repeat",
        parentId,
        index,
        frame: positioned
          ? repeatIndex === 0 && frame
            ? frame
            : insertFrameFor(ir, parentId, index)
          : undefined,
        collectionPath: repeat.collectionPath,
        alias: repeat.alias,
      };
      const result = applyOp(ir, op);
      if (!result.ok || !result.createdId) {
        void vscode.window.showWarningMessage(
          tHost("errorPrefixed", { message: result.reason ?? "insert refused" })
        );
        return false;
      }
      ir = result.ir;
      createdId = result.createdId;
      parentId = result.createdId;
      index = null;
    }
    if (plan.fieldPath !== undefined) {
      const op: CanvasOp = {
        op: "insert",
        block: "Field",
        parentId,
        index,
        frame: positioned
          ? plan.repeats.length === 0 && frame
            ? frame
            : insertFrameFor(ir, parentId, index)
          : undefined,
        fieldPath: plan.fieldPath,
      };
      const result = applyOp(ir, op);
      if (!result.ok || !result.createdId) {
        void vscode.window.showWarningMessage(
          tHost("errorPrefixed", { message: result.reason ?? "insert refused" })
        );
        return false;
      }
      ir = result.ir;
      createdId = result.createdId;
    }
    if (!createdId) {
      return false;
    }
    this.commitEdit(before, ir, createdId, tHost("undoInsertModel"));
    return true;
  }

  /** WP30: bind a data-bound leaf by id (Outline context action). Field,
   * Checkbox and Barcode all read their value through `node.data`. */
  public bindFieldAt(id: string, fieldPath: string): boolean {
    if (!fieldPath) {
      return false;
    }
    const node = findNode(this.ir, id);
    if (!node || (node.kind !== "field" && node.kind !== "checkbox" && node.kind !== "barcode")) {
      void showWarning("fieldSelectBindable");
      return false;
    }
    this.applyAndSync({ op: "setProps", id: node.id, values: { fieldPath } }, tHost("undoBindField"));
    return true;
  }

  /** WP30 (Outline): rename a block through its display label. */
  public renameBlock(id: string, label: string): boolean {
    if (!findNode(this.ir, id)) {
      return false;
    }
    this.applyAndSync({ op: "setProps", id, values: { label } }, tHost("undoRenameBlock"));
    return true;
  }

  /** WP30 (Outline): duplicate a block (fresh ids for the whole subtree). */
  public duplicateBlock(id: string): boolean {
    const result = this.applyOpAndSync({ op: "duplicate", id }, tHost("undoDuplicateBlock"));
    return result.ok;
  }

  /** WP30 (Outline): delete a block; the workbench undo restores it. */
  public deleteBlock(id: string): boolean {
    const result = this.applyOpAndSync({ op: "remove", id }, tHost("undoDeleteBlock"));
    return result.ok;
  }

  /** WP30 (Outline): wrap a block in a new Repeat at the same position. */
  public wrapInRepeat(id: string, collectionPath: string, alias: string): boolean {
    if (!collectionPath.trim() || !alias.trim()) {
      return false;
    }
    const result = this.applyOpAndSync(
      {
        op: "wrap",
        id,
        block: "Repeat",
        repeat: { collectionPath: collectionPath.trim(), alias: alias.trim() },
      },
      tHost("undoWrapInRepeat")
    );
    return result.ok;
  }

  /** Validation findings ride to the canvas as inline markers (WP30). */
  public postProblems(items: { nodeId?: string; severity: "error" | "warning"; message: string }[]): void {
    this.post({ type: "problems", items });
  }

  // Persist the current design state (Ctrl+S in the canvas, or the save command).
  // The provider owns the write and validates through the v2 core; the
  // workbench save command runs the custom-editor lifecycle.
  public async save(): Promise<boolean> {
    try {
      this.panel.reveal();
      await vscode.commands.executeCommand("workbench.action.files.save");
      return true;
    } catch {
      // The provider/workbench already surfaced the validation or I/O error.
      return false;
    }
  }

  /** `true` when the designer edits this exact reportset (manifest/sealed). */
  public isOn(ref: ReportsetRef): boolean {
    return reportsetPath(this.reportset).toString() === reportsetPath(ref).toString();
  }

  public focus(): void {
    this.panel.reveal();
  }

  public revealIfHidden(): void {
    if (!this.panel.visible) {
      this.panel.reveal();
    }
  }

  // The host is the single mutator of design state — latest IR is synchronous.
  public latestIr(): ProjectIR {
    return this.ir;
  }

  /** The reportset the designer edits. */
  public sourceReportset(): ReportsetRef {
    return this.reportset;
  }

  /** The reportset's project/container folder (the ledger lives here). */
  public sourceRoot(): vscode.Uri {
    return this.reportset.root;
  }

  /** External image assets currently held by the designer (path -> base64). */
  public assetsMap(): Record<string, string> {
    return this.assets;
  }

  /** The reportset's own sample (container `sample-data.json`), excluding the
   * project shared fallback. */
  public ownSampleData(): unknown {
    return this.sampleData;
  }

  /** `true` when the document is linked to project models via `modelRef`. */
  public linkedModelRefs(): boolean {
    return this.document.hasLinkedModelRefs();
  }

  /** The workspace `.rpts` save form (linked `modelRef`s restored). */
  public workspaceIr(): ProjectIR {
    return this.document.workspaceIr();
  }

  /** The sample data the Data view, preview and packs use: report override >
   * project shared sample > model-generated sample (D021 / D019 §2.4). */
  public sampleDataValue(): unknown {
    return this.sampleData ?? this.projectSample ?? this.generatedModelSample();
  }

  /** The effective Data-view sample: an explicit caller sample wins, then the
   * container file, then the deterministic model sample. */
  private effectiveSample(): unknown {
    if (this.mode !== "data") {
      return undefined;
    }
    if (this.sample !== undefined) {
      return this.sample;
    }
    return this.sampleDataValue();
  }

  /** The deterministic sample generated from the declared model(s), cached by
   * the model payload (the core owns the generation rules). */
  private modelSampleCache: { key: string; value: unknown } | undefined;

  private generatedModelSample(): unknown {
    if (!hasDataModel(this.ir)) {
      return undefined;
    }
    const key = JSON.stringify(this.ir.dataSources);
    if (this.modelSampleCache?.key === key) {
      return this.modelSampleCache.value;
    }
    try {
      const wasm = loadImportWasm(this.extensionUri);
      const value = JSON.parse(wasm.model_sample_data(JSON.stringify(this.ir))) as unknown;
      this.modelSampleCache = { key, value };
      return value;
    } catch (err) {
      // A model that cannot generate a sample is a defect, not a blank view:
      // the failure is logged and the Data view stays empty.
      DesignerPanel.log?.appendLine(
        redactForLog(
          tHost("designerModelSampleFailed", {
            message: err instanceof Error ? err.message : String(err),
          })
        )
      );
      return undefined;
    }
  }

  public setMode(mode: "design" | "data", sample?: unknown): void {
    this.mode = mode;
    if (mode === "data") {
      this.sample = sample !== undefined ? sample : this.sampleDataValue();
    } else {
      this.sample = sample;
    }
    this.post({ type: "mode", mode, sample: this.sample });
    DesignerPanel.onModeChanged?.(mode);
  }

  /** Design ⇄ Data (WP24 / D017): the host already owns the mode; this is the
   * first caller of `setMode` from a user gesture. */
  public toggleMode(): void {
    const next: DesignerMode = this.mode === "design" ? "data" : "design";
    this.setMode(next);
  }

  public modeValue(): DesignerMode {
    return this.mode;
  }

  public hasUnsavedChanges(): boolean {
    return this.document.dirty;
  }

  public revealBlock(id: string): void {
    this.post({ type: "reveal", id });
  }

  private reportChunkError(detail?: string): void {
    const message = detail?.trim() || tHost("designerUnknownPaginationError");
    const now = Date.now();
    const last = DesignerPanel.lastChunkWarning;
    if (last && last.message === message && now - last.at < 10_000) {
      return; // one warning per distinct failure per 10 s
    }
    DesignerPanel.lastChunkWarning = { message, at: now };
    DesignerPanel.log?.appendLine(
      redactForLog(tHost("designerChunkFailedLog", { message }))
    );
    void vscode.window
      .showWarningMessage(tHost("designerPaginationFailed"), tHost("actionShowDetails"))
      .then((choice) => {
        if (choice === tHost("actionShowDetails")) {
          DesignerPanel.log?.show(true);
        }
      });
  }

  private html(webview: vscode.Webview): string {
    const js = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "designer.js"));
    const css = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "designer.css"));
    // The expression engine's single web wasm copy (D014 / WP5) lives under
    // runtime/dist; the panel hands its webview URI to the runtime client.
    return panelHtml({
      title: uiText("rpt-studio Designer", "Designer rpt-studio"),
      locale: uiLocale(),
      cspSource: webview.cspSource,
      scriptUri: js.toString(),
      styleUri: css.toString(),
      wasm: true,
    });
  }
}