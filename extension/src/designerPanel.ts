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
import { uiLocale, uiText } from "./locale";
import { dataSuggestions } from "./dataSuggestions";
import { tHost } from "./hostCopy";
import type { DesignerDocument, DesignerDocumentView } from "./designerDocument";
import { insertChoices } from "./insertChoices";
import { LossPatch } from "./lossLedger";
import { loadImportWasm } from "./importers/wasm";
import {
  ReportsetRef,
  reportsetPath,
} from "./reportset";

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

// Host ⇄ canvas protocol. `save`/`history` are keyboard
// conveniences handled by the host (canvas owns no editing state).
interface DesignerMessage {
  type:
    | "ready"
    | "edit"
    | "save"
    | "history"
    | "selectionChanged"
    | "command"
    | "insertHere";
  ir?: ProjectIR;
  precision?: PrecisionConfig;
  mode?: "design" | "data";
  sample?: unknown;
  id?: string | null;
  op?: CanvasOp;
  componentType?: string;
  command?: string;
  /** Chunk failure detail (`rpt-studio.chunkError`). */
  detail?: string;
  dir?: "undo" | "redo";
  /** Insertion gesture (WP25): the gap slot, or the anchor block to follow. */
  parentId?: string | null;
  index?: number | null;
  anchorId?: string;
}

// Commands the canvas webview is allowed to trigger on the host (option toggles
// plus the Enter-to-Props gesture). Chunk failures are handled explicitly in
// onMessage, before this allowlist.
const CANVAS_COMMANDS = new Set([
  "rpt-studio.toggleGrid",
  "rpt-studio.cycleUnit",
  "rpt-studio.focusProps",
]);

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
  /** Props unit conversion (WP30): millimetre values display in this unit. */
  editorUnit?: EditorUnit;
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
    this.panel = panel;
    this.wasmUri = this.panel.webview.asWebviewUri(
      vscode.Uri.joinPath(extensionUri, "webview", "dist", "runtime-wasm.wasm")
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
      (msg: DesignerMessage) => void this.onMessage(msg),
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
    this.post({ type: "ir", ir });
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
  }): void {
    this.reportset = state.reportset;
    this.ir = state.ir;
    this.assets = state.assets;
    this.sampleData = state.sampleData;
    this.sample = this.mode === "data" ? this.sampleData : undefined;
    this.postLoad();
  }

  /** The container's `sample-data.json` changed: the data view follows. */
  public acceptSampleData(sampleData: unknown): void {
    this.sampleData = sampleData;
    if (this.mode === "data") {
      this.sample = sampleData;
      this.post({ type: "mode", mode: this.mode, sample: this.sample });
    }
  }

  private async onMessage(msg: DesignerMessage): Promise<void> {
    switch (msg.type) {
      case "ready":
        this.postLoad();
        break;
      case "edit":
        if (msg.op) {
          this.applyAndSync(msg.op);
        }
        break;
      case "selectionChanged":
        this.selectionId = msg.id ?? null;
        if (DesignerPanel.current === this) {
          DesignerPanel.onSelectionChanged?.(
            this.selectionInfo(msg.id ?? null, msg.componentType)
          );
        }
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
        if (msg.command && CANVAS_COMMANDS.has(msg.command)) {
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
  private async insertHere(msg: DesignerMessage): Promise<void> {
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

    type InsertItem = vscode.QuickPickItem & { block?: BlockType; fieldPath?: string };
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
      // accepting it inserts nothing (the honest "nothing to pick" state).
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
    const picked = await vscode.window.showQuickPick(items, {
      placeHolder: tHost("insertPlaceholder"),
      matchOnDescription: true,
    });
    if (!picked?.block) {
      return;
    }
    this.applyAndSync({
      op: "insert",
      block: picked.block,
      parentId,
      index,
      frame: insertFrameFor(this.ir, parentId, index, anchorId),
      fieldPath: picked.fieldPath,
    });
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
    const before = this.ir;
    const result = applyOp(before, placed);
    if (!result.ok) {
      // Loud failure: an op that cannot be applied (invalid grid, unknown
      // parent, total-display rebinding) never mutates the IR silently.
      if (result.reason) {
        void vscode.window.showWarningMessage(tHost("errorPrefixed", { message: result.reason }));
      }
      return result;
    }
    this.ir = result.ir;
    // The document takes the snapshot and fires one edit event; the broadcast
    // updates every view, including this one. A caller-specific label keeps the
    // workbench undo stack honest (Rename block vs Edit properties).
    this.document.applyEdit(before, result.ir, label ?? opLabel(placed));
    if (result.createdId) {
      this.lastCreatedId = { id: result.createdId, at: Date.now() };
    }
    if (result.createdId && (op.op === "insert" || op.op === "duplicate")) {
      // Select what was just inserted/duplicated so the next Delete/props action
      // targets the created block.
      this.selectionId = result.createdId;
      this.post({ type: "selectBlock", id: result.createdId });
      if (DesignerPanel.current === this) {
        DesignerPanel.onSelectionChanged?.(
          this.selectionInfo(result.createdId, undefined, op.op === "insert")
        );
      }
    }
    return result;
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

  private selectionInfo(id: string | null, componentType?: string, focusFirst = false): SelectionInfo {
    if (!id) {
      return { id: null };
    }
    const suggestions = dataSuggestions(this.ir);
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
        this.applyAndSync({
          op: "insert",
          block: message.block as BlockType,
          parentId: null,
          index: null,
        });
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

  /** WP30: bind a data-bound leaf by id (Outline context action). Field,
   * Checkbox and Barcode all read their value through `node.data`. */
  public bindFieldAt(id: string, fieldPath: string): boolean {
    if (!fieldPath) {
      return false;
    }
    const node = findNode(this.ir, id);
    if (!node || (node.kind !== "field" && node.kind !== "checkbox" && node.kind !== "barcode")) {
      void vscode.window.showInformationMessage(tHost("fieldSelectBindable"));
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

  public sampleDataValue(): unknown {
    return this.sampleData;
  }

  public setMode(mode: "design" | "data", sample?: unknown): void {
    this.mode = mode;
    this.sample = sample;
    this.post({ type: "mode", mode, sample });
    DesignerPanel.onModeChanged?.(mode);
  }

  /** Design ⇄ Data (WP24 / D017): the host already owns the mode; this is the
   * first caller of `setMode` from a user gesture. */
  public toggleMode(): void {
    const next: DesignerMode = this.mode === "design" ? "data" : "design";
    this.setMode(next, next === "data" ? this.sampleData : undefined);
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
    DesignerPanel.log?.appendLine(tHost("designerChunkFailedLog", { message }));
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
    // The expression engine's wasm (D014 / WP5) is emitted next to the bundle;
    // the panel hands its webview URI to the runtime client.
    const wasm = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "runtime-wasm.wasm"));
    const csp = webview.cspSource;
    return `<!DOCTYPE html>
<html lang="${uiLocale()}">
<head>
  <meta charset="UTF-8">
  <title>${uiText("rpt-studio Designer", "Designer rpt-studio")}</title>
  <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src ${csp} data:; style-src ${csp} 'unsafe-inline'; script-src ${csp} 'wasm-unsafe-eval'; font-src ${csp} data:;">
  <link rel="stylesheet" href="${css}">
</head>
<body>
  <div id="root"></div>
  <script src="${js}"></script>
</body>
</html>`;
  }
}