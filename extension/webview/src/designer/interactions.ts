// Canvas pointer interactions (F5 smoke follow-up): pointer drag for
// positioned blocks and the per-block context menu. The chunked DOM is never
// mutated as state — the live drag preview is presentation only and the drop
// commits through one host op (`setProps` with frame.x/frame.y), so undo/redo
// and the re-chunk stay the single source of truth.
//
// Drag (positioned documents):
//  - live preview by moving the chunked instance (no re-chunk per pointermove);
//  - snap: object alignment first (page/content edges + centers, sibling
//    edges + centers, within 6 px) with guide lines, then the Snap-to-Grid
//    step (`showGrid`) from the page origin;
//  - edge auto-scroll while dragging; Escape cancels; a move the snapping
//    returns to the origin commits nothing.
// Resize (positioned documents, WP26b): a selected block carries 8 handles
// inside its edges. A handle drag previews the frame live on every chunked
// instance (no re-chunk), snaps the moving edge(s) with the same smart-guide
// targets / grid step, clamps into the parent content box and commits ONE
// `setProps` frame op on release (one undo step). Escape/pointercancel restore
// the original frame and post nothing. Flow blocks never get handles.
// Flow drag (WP26c1): a block on a flow document is dragged to a gap; a fixed
// drop line marks the target edge (top/bottom half of a block, or the end of a
// container when the pointer is in its middle 50%). Nothing reflows during the
// gesture — the release posts ONE `move` op and the host re-chunks (one undo
// step). Escape/pointercancel/no-op releases post nothing.
// Menu (any document): right-click a block → host-built items in a canvas
// popover.
//
// Zoom (D017 / WP26c2, U4): the sheets are wrapped in `transform: scale(z)`.
// Gesture starts divide every measured client rect by `canvasZoom()` and store
// the factor on the gesture; pointer deltas are divided before the px→mm math;
// snap targets are built from unscaled rects; the live preview styles stay
// unscaled px/mm. A gesture of the same VISUAL length therefore commits the
// same mm values at any zoom. Fixed-position affordances (drop line, insertion
// bar) keep using client px — they are outside the transform.
import { CanvasOp, findNode, isContainerNode, locateNode, subNodes } from "../../../src/canvasOps";
import { IrFrame, IrNode, ProjectIR, ROOT_NODE_ID } from "../../../src/ir";
import { CanvasPrecisionLayer, PrecisionConfig, UNIT_PX, cssEscape, toPx } from "./precision";
import { canvasZoom } from "./zoom";
import { t } from "./strings";

export interface MenuItem {
  label: string;
  run(): void;
  disabled?: boolean;
}

export interface InteractionsHost {
  /** The live IR (the host is the single mutator; the canvas reads it). */
  ir(): ProjectIR | undefined;
  precision(): PrecisionConfig | undefined;
  layer(): CanvasPrecisionLayer | undefined;
  selection(): string | null;
  select(id: string | null): void;
  /** One host op (history-integrated). */
  edit(op: CanvasOp): void;
  /** Items for the block's context menu (empty = no menu). */
  menuFor(id: string): MenuItem[];
}

const SHEET_SELECTOR = ".rs-page, .pagedjs_page";
const BLOCK_SELECTOR = "[data-rs-id]";
const DRAG_THRESHOLD_PX = 3;
const SNAP_TOLERANCE_PX = 6;
const AUTOSCROLL_ZONE_PX = 64;
const AUTOSCROLL_MAX_PX = 16;
const RESIZE_HANDLE_CLASS = "rs-resize-handle";
const RESIZE_MIN_MM = 2;
// A container drops INSIDE at its end when the pointer is in its middle 50%;
// the outer quarters stay sibling before/after targets.
const FLOW_CONTAINER_MIDDLE = 0.25;

type ResizeDirection = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";

const RESIZE_DIRECTIONS: ResizeDirection[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];

interface DragState {
  pointerId: number;
  id: string;
  element: HTMLElement;
  sheet: Element;
  startClientX: number;
  startClientY: number;
  lastClientY: number;
  /** Zoom factor at gesture start (measured px → unscaled px). */
  zoom: number;
  origStyleLeft: string;
  origStyleTop: string;
  origLeftPx: number;
  origTopPx: number;
  origFrameX: number;
  origFrameY: number;
  /** Sheet-local box of the element at drag start (px). */
  sheetLeft: number;
  sheetTop: number;
  widthPx: number;
  heightPx: number;
  targetsX: number[];
  targetsY: number[];
  moved: boolean;
  frameX: number;
  frameY: number;
}

interface ResizeInstance {
  element: HTMLElement;
  /** Original inline styles — restored on cancel / a no-op release. */
  left: string;
  top: string;
  width: string;
  height: string;
}

interface ResizeState {
  pointerId: number;
  id: string;
  direction: ResizeDirection;
  /** The block element that captured the pointer (first pressed instance). */
  captureElement: HTMLElement;
  startClientX: number;
  startClientY: number;
  lastClientY: number;
  sheet: Element;
  /** Zoom factor at gesture start (measured px → unscaled px). */
  zoom: number;
  /** Original frame (mm, parent-relative). */
  frame: IrFrame;
  /** Parent content box (mm): the page root or the containing node's frame. */
  parentWidth: number;
  parentHeight: number;
  /** Rendered placement origin of the first instance (mm, page-relative). */
  originXMm: number;
  originYMm: number;
  /** Original rendered left/top (mm, relative to the containing block). */
  leftMm: number;
  topMm: number;
  instances: ResizeInstance[];
  targetsX: number[];
  targetsY: number[];
  config: PrecisionConfig | undefined;
  /** Live frame (mm, parent-relative); the release commits it. */
  frameNow: IrFrame;
}

/** A flow gap under the pointer: the slot the `move` op will carry plus the
 * viewport-space geometry of the drop line (the line is `position: fixed`). */
interface FlowDropTarget {
  parentId: string | null;
  index: number | null;
  left: number;
  top: number;
  width: number;
}

interface FlowDragState {
  pointerId: number;
  id: string;
  element: HTMLElement;
  /** The slot the block occupies now (the drop compares against it). */
  originParentId: string | null;
  originIndex: number;
  startClientX: number;
  startClientY: number;
  lastClientY: number;
  moved: boolean;
  /** Last valid gap; undefined = no drop line and no op. */
  target: FlowDropTarget | undefined;
}

/** Millimetre value at the 3-decimal contract precision. */
function round3(value: number): number {
  return Math.round(value * 1000) / 1000;
}

function clampMm(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), Math.max(min, max));
}

/** The body cursor class of a resize direction. */
function resizeCursorClass(direction: ResizeDirection): string {
  if (direction === "n" || direction === "s") {
    return "ns";
  }
  if (direction === "e" || direction === "w") {
    return "ew";
  }
  return direction === "nw" || direction === "se" ? "nwse" : "nesw";
}

/** True when `id` is the node itself or inside its subtree (children and table
 * cells). Flow drag refuses those targets locally — the host cycle guard is the
 * authority, the canvas just never paints a line for an impossible drop. */
function nodeContains(node: IrNode, id: string): boolean {
  if (node.id === id) {
    return true;
  }
  return subNodes(node).some((child) => nodeContains(child, id));
}

/** A move target parent: the document root or a container node. */
function flowParentIsContainer(ir: ProjectIR, parentId: string | null): boolean {
  if (parentId === null) {
    return ir.document.kind === "section";
  }
  const node = findNode(ir, parentId);
  return !!node && isContainerNode(node);
}

/** Whether a computed gap is the slot the block already occupies. The host
 * removes the node before inserting, so a same-list gap past the origin shifts
 * back by one: dropping in the gap before the next sibling is a no-op too. */
function flowTargetIsOrigin(
  ir: ProjectIR,
  slot: { parentId: string | null; index: number | null },
  originParentId: string | null,
  originIndex: number
): boolean {
  if (slot.parentId !== originParentId) {
    return false;
  }
  if (slot.index === null) {
    // Append: the origin slot only when the node is already last.
    const parent = slot.parentId === null ? ir.document : findNode(ir, slot.parentId);
    const count = parent && isContainerNode(parent) ? (parent.children ?? []).length : 0;
    return originIndex >= count - 1;
  }
  const adjusted = slot.index > originIndex ? slot.index - 1 : slot.index;
  return adjusted === originIndex;
}

export class CanvasInteractions {
  private drag: DragState | undefined;
  private resize: ResizeState | undefined;
  private flowDrag: FlowDragState | undefined;
  private dropLine: HTMLElement | undefined;
  private dragRaf = 0;
  private menu: HTMLElement | undefined;
  /** Keyboard-opened menus return focus where they came from. */
  private menuReturnFocus: HTMLElement | undefined;
  private readonly onWindowPointerDown: (event: PointerEvent) => void;
  private readonly onDragStart = (event: DragEvent): void => event.preventDefault();
  private readonly handleObserver: MutationObserver;

  constructor(
    private readonly sheets: HTMLElement,
    private readonly host: InteractionsHost
  ) {
    this.sheets.addEventListener("pointerdown", this.onPointerDown);
    this.sheets.addEventListener("pointermove", this.onPointerMove);
    this.sheets.addEventListener("pointerup", this.onPointerUp);
    this.sheets.addEventListener("pointercancel", this.onPointerCancel);
    this.sheets.addEventListener("contextmenu", this.onContextMenu);
    // Native element dragging (images, links) never belongs in a canvas.
    this.sheets.addEventListener("dragstart", this.onDragStart);
    // The inline editor (WP26a) rebuilds a Text block's children on Escape,
    // which drops the grips without a re-chunk: re-add them when the editor
    // releases the block (contenteditable comes off). While editing, the grips
    // stay out of the DOM (and the CSS hides them anyway).
    this.handleObserver = new MutationObserver(() => this.refreshHandles());
    this.handleObserver.observe(this.sheets, {
      attributes: true,
      attributeFilter: ["contenteditable"],
      subtree: true,
    });
    this.onWindowPointerDown = (event: PointerEvent) => {
      if (this.menu && !this.menu.contains(event.target as Node)) {
        this.closeMenu();
      }
    };
    window.addEventListener("pointerdown", this.onWindowPointerDown, true);
    // The drop line is viewport-fixed: any scroll/resize makes its gap stale.
    // Auto-scroll is intentional, so the line re-appears on the next move.
    window.addEventListener("scroll", this.onViewportChange, true);
    window.addEventListener("resize", this.onViewportChange);
  }

  public dispose(): void {
    this.cancelDrag();
    this.cancelResize();
    this.cancelFlowDrag();
    this.closeMenu();
    this.handleObserver.disconnect();
    this.sheets.removeEventListener("pointerdown", this.onPointerDown);
    this.sheets.removeEventListener("pointermove", this.onPointerMove);
    this.sheets.removeEventListener("pointerup", this.onPointerUp);
    this.sheets.removeEventListener("pointercancel", this.onPointerCancel);
    this.sheets.removeEventListener("contextmenu", this.onContextMenu);
    this.sheets.removeEventListener("dragstart", this.onDragStart);
    window.removeEventListener("pointerdown", this.onWindowPointerDown, true);
    window.removeEventListener("scroll", this.onViewportChange, true);
    window.removeEventListener("resize", this.onViewportChange);
  }

  /** Escape routing from the canvas keyboard map (true = consumed). */
  public handleEscape(): boolean {
    if (this.menu) {
      this.closeMenu();
      return true;
    }
    if (this.resize) {
      this.cancelResize();
      return true;
    }
    if (this.drag?.moved) {
      this.cancelDrag();
      return true;
    }
    if (this.flowDrag?.moved) {
      this.cancelFlowDrag();
      return true;
    }
    return false;
  }

  /** True while a pointer drag preview is active. */
  public dragging(): boolean {
    return this.drag?.moved === true;
  }

  public cancelDrag(): void {
    const drag = this.drag;
    if (!drag) {
      return;
    }
    this.drag = undefined;
    document.body.classList.remove("rs-dragging");
    this.stopAutoscroll();
    try {
      drag.element.releasePointerCapture(drag.pointerId);
    } catch {
      /* never captured */
    }
    if (drag.moved) {
      drag.element.style.left = drag.origStyleLeft;
      drag.element.style.top = drag.origStyleTop;
    }
    this.host.layer()?.clearDragGuides();
    this.host.layer()?.setSelection(this.host.selection());
  }

  // ── resize handles (WP26b) ────────────────────────────────────────────────

  /** Rebuilds the 8 resize handles for the current selection. Presentation
   * only: handles are appended to every chunked instance of the selected block
   * and never touch the IR. Flow documents, the page root, nodes without a
   * frame and inline-edited blocks get none (the CSS also hides them). */
  public refreshHandles(): void {
    this.sheets.querySelectorAll(`.${RESIZE_HANDLE_CLASS}`).forEach((el) => el.remove());
    const ir = this.host.ir();
    const id = this.host.selection();
    if (!ir || ir.layout !== "positioned" || !id || id === ROOT_NODE_ID) {
      return;
    }
    const node = findNode(ir, id);
    if (!node || node === ir.document || !node.frame) {
      return;
    }
    const selector = `[data-rs-id="${cssEscape(id)}"]`;
    const instances = Array.from(this.sheets.querySelectorAll(selector));
    if (instances.some((element) => element.getAttribute("contenteditable") === "true")) {
      return; // inline editing owns the block; its grips stay out of the DOM
    }
    for (const element of instances) {
      for (const direction of RESIZE_DIRECTIONS) {
        // A span keeps the markup valid inside text/field wrappers (<p>/<span>);
        // the CSS makes it a positioned box regardless. Replaced elements
        // (positioned Image/Checkbox render as <img>/<input>) cannot paint
        // child boxes — the grips are appended as specified but stay invisible
        // there; those kinds need a sibling overlay in a follow-up.
        const handle = document.createElement("span");
        handle.className = `${RESIZE_HANDLE_CLASS} rs-resize-${direction}`;
        handle.setAttribute("data-rs-resize", direction);
        handle.setAttribute("aria-hidden", "true");
        element.appendChild(handle);
      }
    }
  }

  /** Cancels an active resize: restore the preview, post nothing. */
  public cancelResize(): boolean {
    const state = this.resize;
    if (!state) {
      return false;
    }
    this.resize = undefined;
    this.endResizePresentation(state);
    this.restoreResizeStyles(state);
    this.host.layer()?.clearDragGuides();
    this.host.layer()?.setSelection(this.host.selection());
    return true;
  }

  // ── drag ─────────────────────────────────────────────────────────────────

  private readonly onPointerDown = (event: PointerEvent): void => {
    if (event.button !== 0 || this.drag || this.resize || this.flowDrag) {
      return;
    }
    const target = event.target as Element | null;
    // A handle press starts a resize — never a move (the handle lives inside
    // the block, so the block lookup below would otherwise match).
    const handle =
      target && typeof target.closest === "function"
        ? (target.closest("[data-rs-resize]") as HTMLElement | null)
        : null;
    if (handle && this.sheets.contains(handle)) {
      this.beginResize(event, handle);
      return;
    }
    const element =
      target && typeof target.closest === "function"
        ? (target.closest(BLOCK_SELECTOR) as HTMLElement | null)
        : null;
    if (!element || !this.sheets.contains(element)) {
      return;
    }
    const id = element.getAttribute("data-rs-id");
    const ir = this.host.ir();
    if (!id || !ir) {
      return;
    }
    // Flow documents reorder by dragging the block itself; the drop line is
    // the only affordance (no live reflow — the host re-chunks after the op).
    if (ir.layout !== "positioned") {
      this.beginFlowDrag(event, id, element, ir);
      return;
    }
    const node = findNode(ir, id);
    const frame = node?.frame;
    if (!frame) {
      return;
    }
    const sheet = element.closest(SHEET_SELECTOR);
    const sheetRect = sheet?.getBoundingClientRect();
    const elementRect = element.getBoundingClientRect();
    if (!sheet || !sheetRect || sheetRect.width < 1) {
      return;
    }
    // Measured client px → unscaled layout px (the sheets are scaled by the
    // zoom transform; computed styles and toPx(mm) are already unscaled).
    const z = canvasZoom();
    const computed = window.getComputedStyle(element);
    const origLeftPx = parseFloat(computed.left);
    const origTopPx = parseFloat(computed.top);
    if (!Number.isFinite(origLeftPx) || !Number.isFinite(origTopPx)) {
      return;
    }
    this.host.select(id);
    this.drag = {
      pointerId: event.pointerId,
      id,
      element,
      sheet,
      startClientX: event.clientX,
      startClientY: event.clientY,
      lastClientY: event.clientY,
      zoom: z,
      origStyleLeft: element.style.left,
      origStyleTop: element.style.top,
      origLeftPx,
      origTopPx,
      origFrameX: frame.x,
      origFrameY: frame.y,
      sheetLeft: (elementRect.left - sheetRect.left) / z,
      sheetTop: (elementRect.top - sheetRect.top) / z,
      widthPx: elementRect.width / z,
      heightPx: elementRect.height / z,
      targetsX: [],
      targetsY: [],
      moved: false,
      frameX: frame.x,
      frameY: frame.y,
    };
    const targets = this.collectSnapTargets(element, sheetRect, z);
    this.drag.targetsX = targets.x;
    this.drag.targetsY = targets.y;
  };

  // ── flow drag (WP26c1) ────────────────────────────────────────────────────

  /** Starts a flow reorder gesture. Nothing moves visually: the drop line is
   * the affordance and the release posts one `move` op. */
  private beginFlowDrag(event: PointerEvent, id: string, element: HTMLElement, ir: ProjectIR): void {
    const loc = locateNode(ir, id);
    if (!loc) {
      return;
    }
    // The rendered wrapper carries the gap slot (`root` → null); the IR locator
    // is the fallback for a missing/stale attribute.
    const parentAttr = element.getAttribute("data-rs-parent");
    const originParentId =
      parentAttr === null || parentAttr === ""
        ? loc.parentId
        : parentAttr === ROOT_NODE_ID
          ? null
          : parentAttr;
    const indexAttr = element.getAttribute("data-rs-index");
    const parsedIndex = indexAttr === null ? Number.NaN : Number(indexAttr);
    this.flowDrag = {
      pointerId: event.pointerId,
      id,
      element,
      originParentId,
      originIndex: Number.isFinite(parsedIndex) ? parsedIndex : loc.index,
      startClientX: event.clientX,
      startClientY: event.clientY,
      lastClientY: event.clientY,
      moved: false,
      target: undefined,
    };
    this.host.select(id);
  }

  private moveFlowDrag(event: PointerEvent): void {
    const flow = this.flowDrag;
    if (!flow || event.pointerId !== flow.pointerId) {
      return;
    }
    flow.lastClientY = event.clientY;
    if (!flow.moved) {
      if (
        Math.abs(event.clientX - flow.startClientX) < DRAG_THRESHOLD_PX &&
        Math.abs(event.clientY - flow.startClientY) < DRAG_THRESHOLD_PX
      ) {
        return;
      }
      flow.moved = true;
      document.body.classList.add("rs-dragging", "rs-flow-dragging");
      try {
        flow.element.setPointerCapture(flow.pointerId);
      } catch {
        /* older engines */
      }
      this.host.layer()?.hideSelectionGuides();
      this.startAutoscroll();
    }
    const target = this.flowTargetAt(event.clientX, event.clientY);
    flow.target = target;
    if (target) {
      this.showDropLine(target);
    } else {
      this.hideDropLine();
    }
  }

  /** The gap under the pointer: the hovered block's top/bottom edge (before /
   * after) or, for a container in its middle 50%, inside at its end. Invalid
   * drops (self/descendant, same slot) yield no target and hide the line; off
   * any block the last valid gap is kept. */
  private flowTargetAt(clientX: number, clientY: number): FlowDropTarget | undefined {
    const flow = this.flowDrag;
    const ir = this.host.ir();
    if (!flow || !ir) {
      return undefined;
    }
    const hit = document.elementFromPoint(clientX, clientY);
    const hovered =
      hit && typeof hit.closest === "function"
        ? (hit.closest(BLOCK_SELECTOR) as HTMLElement | null)
        : null;
    if (!hovered || !this.sheets.contains(hovered)) {
      return flow.target; // off every block: keep the last valid gap
    }
    const hoveredId = hovered.getAttribute("data-rs-id");
    const dragged = findNode(ir, flow.id);
    if (!hoveredId || !dragged) {
      return flow.target;
    }
    // The dragged subtree can never be a target (the host cycle guard would
    // refuse it): hide the line instead of advertising an impossible drop.
    if (nodeContains(dragged, hoveredId)) {
      return undefined;
    }
    const hoveredNode = findNode(ir, hoveredId);
    const rect = hovered.getBoundingClientRect();
    if (!hoveredNode || rect.height < 1) {
      return flow.target;
    }
    const ratio = (clientY - rect.top) / rect.height;
    if (
      isContainerNode(hoveredNode) &&
      ratio > FLOW_CONTAINER_MIDDLE &&
      ratio < 1 - FLOW_CONTAINER_MIDDLE
    ) {
      // Inside at the end: the line sits on the last child's bottom edge and
      // spans the container's full width.
      const children = hoveredNode.children ?? [];
      const last = children.length > 0 ? children[children.length - 1] : undefined;
      const lastElement = last
        ? ((hovered.querySelector(`[data-rs-id="${cssEscape(last.id)}"]`) ??
            this.sheets.querySelector(`[data-rs-id="${cssEscape(last.id)}"]`)) as HTMLElement | null)
        : null;
      const edge = lastElement?.getBoundingClientRect() ?? rect;
      return this.acceptFlowTarget(
        ir,
        flow,
        { parentId: hoveredId, index: null },
        rect.left,
        edge.bottom,
        rect.width
      );
    }
    // Leaf/container edge: top half inserts before, bottom half after.
    const loc = locateNode(ir, hoveredId);
    const parentAttr = hovered.getAttribute("data-rs-parent");
    const parentId =
      parentAttr === null || parentAttr === ""
        ? (loc?.parentId ?? null)
        : parentAttr === ROOT_NODE_ID
          ? null
          : parentAttr;
    const indexAttr = Number(hovered.getAttribute("data-rs-index"));
    const slot = Number.isFinite(indexAttr) ? indexAttr : (loc?.index ?? 0);
    const after = ratio > 0.5;
    return this.acceptFlowTarget(
      ir,
      flow,
      { parentId, index: slot + (after ? 1 : 0) },
      rect.left,
      after ? rect.bottom : rect.top,
      rect.width
    );
  }

  /** Validates a gap and turns it into a drop line; undefined = hide/no op. */
  private acceptFlowTarget(
    ir: ProjectIR,
    flow: FlowDragState,
    slot: { parentId: string | null; index: number | null },
    left: number,
    top: number,
    width: number
  ): FlowDropTarget | undefined {
    if (!flowParentIsContainer(ir, slot.parentId)) {
      return undefined;
    }
    if (flowTargetIsOrigin(ir, slot, flow.originParentId, flow.originIndex)) {
      return undefined; // dropping back into the origin slot: no line, no op
    }
    return { ...slot, left, top, width: Math.max(width, 24) };
  }

  private showDropLine(target: FlowDropTarget): void {
    const line = this.dropLine ?? this.createDropLine();
    line.style.left = `${target.left}px`;
    line.style.top = `${target.top - 1}px`; // 2 px line centred on the edge
    line.style.width = `${target.width}px`;
  }

  private createDropLine(): HTMLElement {
    const line = document.createElement("div");
    line.className = "rs-drop-line";
    line.setAttribute("aria-hidden", "true");
    document.body.appendChild(line);
    this.dropLine = line;
    return line;
  }

  private hideDropLine(): void {
    this.dropLine?.remove();
    this.dropLine = undefined;
  }

  /** The release: one `move` op for a valid gap, nothing for cancel/no-op. */
  private commitFlowDrag(): void {
    const flow = this.flowDrag;
    if (!flow) {
      return;
    }
    this.flowDrag = undefined;
    this.endFlowPresentation(flow);
    this.host.layer()?.setSelection(this.host.selection());
    const target = flow.moved ? flow.target : undefined;
    if (!target) {
      return;
    }
    this.host.edit({ op: "move", id: flow.id, parentId: target.parentId, index: target.index });
  }

  /** Cancels a flow drag (Escape/pointercancel): the block never moved, so
   * there is nothing to restore and nothing to post. */
  public cancelFlowDrag(): boolean {
    const flow = this.flowDrag;
    if (!flow) {
      return false;
    }
    this.flowDrag = undefined;
    this.endFlowPresentation(flow);
    this.host.layer()?.setSelection(this.host.selection());
    return true;
  }

  private endFlowPresentation(flow: FlowDragState): void {
    document.body.classList.remove("rs-dragging", "rs-flow-dragging");
    this.stopAutoscroll();
    try {
      flow.element.releasePointerCapture(flow.pointerId);
    } catch {
      /* never captured */
    }
    this.hideDropLine();
  }

  private readonly onViewportChange = (): void => {
    if (!this.flowDrag) {
      return;
    }
    // A viewport shift invalidates the fixed line's gap: clear both so a
    // release without a fresh move can never commit a stale target.
    this.flowDrag.target = undefined;
    this.hideDropLine();
  };

  // ── resize gesture (WP26b) ────────────────────────────────────────────────

  private beginResize(event: PointerEvent, handle: HTMLElement): void {
    const direction = handle.getAttribute("data-rs-resize") as ResizeDirection | null;
    const element = handle.closest(BLOCK_SELECTOR) as HTMLElement | null;
    const ir = this.host.ir();
    if (!direction || !RESIZE_DIRECTIONS.includes(direction) || !element || !ir) {
      return;
    }
    if (!this.sheets.contains(element)) {
      return;
    }
    const id = element.getAttribute("data-rs-id");
    const node = id ? findNode(ir, id) : undefined;
    const frame = node?.frame;
    if (!id || !node || !frame) {
      return;
    }
    const sheet = element.closest(SHEET_SELECTOR);
    const sheetRect = sheet?.getBoundingClientRect();
    const elementRect = element.getBoundingClientRect();
    if (!sheet || !sheetRect || sheetRect.width < 1 || elementRect.width < 1) {
      return;
    }
    // `left`/`top` are relative to the containing block (the page for top-level
    // blocks, the parent box for nested ones): the preview offsets them by the
    // frame delta. `origin*` is page-absolute — the grid/guide snapping needs
    // the page origin. Both come from unscaled sources (computed style / the
    // measured rect divided by the zoom).
    const z = canvasZoom();
    const computed = window.getComputedStyle(element);
    const leftPx = parseFloat(computed.left);
    const topPx = parseFloat(computed.top);
    if (!Number.isFinite(leftPx) || !Number.isFinite(topPx)) {
      return;
    }
    // Child frames are parent-relative: clamp into the parent content box (the
    // page root's frame for top-level blocks).
    const parentId = locateNode(ir, id)?.parentId ?? null;
    const parentFrame = parentId === null ? ir.document.frame : findNode(ir, parentId)?.frame;
    const parentWidth = parentFrame?.width ?? frame.x + frame.width;
    const parentHeight = parentFrame?.height ?? frame.y + frame.height;
    const selector = `[data-rs-id="${cssEscape(id)}"]`;
    const instances: ResizeInstance[] = [];
    for (const instance of Array.from(this.sheets.querySelectorAll(selector))) {
      const el = instance as HTMLElement;
      instances.push({
        element: el,
        left: el.style.left,
        top: el.style.top,
        width: el.style.width,
        height: el.style.height,
      });
    }
    if (!instances.length) {
      return;
    }
    const targets = this.collectSnapTargets(element, sheetRect, z);
    this.resize = {
      pointerId: event.pointerId,
      id,
      direction,
      captureElement: element,
      startClientX: event.clientX,
      startClientY: event.clientY,
      lastClientY: event.clientY,
      sheet,
      zoom: z,
      frame: { ...frame },
      parentWidth,
      parentHeight,
      originXMm: (elementRect.left - sheetRect.left) / z / UNIT_PX.mm,
      originYMm: (elementRect.top - sheetRect.top) / z / UNIT_PX.mm,
      leftMm: leftPx / UNIT_PX.mm,
      topMm: topPx / UNIT_PX.mm,
      instances,
      targetsX: targets.x,
      targetsY: targets.y,
      config: this.host.precision(),
      frameNow: { ...frame },
    };
    // The press belongs to the handle, never to the block/menu/insertion bar.
    event.preventDefault();
    event.stopPropagation();
    try {
      element.setPointerCapture(event.pointerId);
    } catch {
      /* older engines */
    }
    document.body.classList.add("rs-resizing", `rs-resizing--${resizeCursorClass(direction)}`);
    this.host.layer()?.hideSelectionGuides();
    this.startAutoscroll();
  }

  private readonly onPointerMove = (event: PointerEvent): void => {
    if (this.resize) {
      if (event.pointerId === this.resize.pointerId) {
        this.moveResize(event);
      }
      return;
    }
    if (this.flowDrag) {
      if (event.pointerId === this.flowDrag.pointerId) {
        this.moveFlowDrag(event);
      }
      return;
    }
    const drag = this.drag;
    if (!drag || event.pointerId !== drag.pointerId) {
      return;
    }
    drag.lastClientY = event.clientY;
    const dxRaw = event.clientX - drag.startClientX;
    const dyRaw = event.clientY - drag.startClientY;
    if (!drag.moved) {
      // The threshold is a screen distance: compare raw client px.
      if (Math.abs(dxRaw) < DRAG_THRESHOLD_PX && Math.abs(dyRaw) < DRAG_THRESHOLD_PX) {
        return;
      }
      drag.moved = true;
      document.body.classList.add("rs-dragging");
      try {
        drag.element.setPointerCapture(drag.pointerId);
      } catch {
        /* older engines */
      }
      this.host.layer()?.hideSelectionGuides();
      this.startAutoscroll();
    }
    // Unscaled layout px: the preview styles and the mm commit both need it.
    const snapped = this.snap(drag, dxRaw / drag.zoom, dyRaw / drag.zoom);
    drag.element.style.left = `${drag.origLeftPx + snapped.dx}px`;
    drag.element.style.top = `${drag.origTopPx + snapped.dy}px`;
    drag.frameX = drag.origFrameX + snapped.dx / UNIT_PX.mm;
    drag.frameY = drag.origFrameY + snapped.dy / UNIT_PX.mm;
    this.host.layer()?.showDragGuides(drag.sheet, snapped.guidesV, snapped.guidesH);
  };

  private moveResize(event: PointerEvent): void {
    const state = this.resize;
    if (!state) {
      return;
    }
    state.lastClientY = event.clientY;
    // Measured client px → unscaled px → mm (the sheet is zoom-scaled).
    const dxMm = (event.clientX - state.startClientX) / state.zoom / UNIT_PX.mm;
    const dyMm = (event.clientY - state.startClientY) / state.zoom / UNIT_PX.mm;
    const { frame, guidesV, guidesH } = this.resizeFrame(state, dxMm, dyMm);
    state.frameNow = frame;
    const left = round3(state.leftMm + (frame.x - state.frame.x));
    const top = round3(state.topMm + (frame.y - state.frame.y));
    for (const instance of state.instances) {
      instance.element.style.left = `${left}mm`;
      instance.element.style.top = `${top}mm`;
      instance.element.style.width = `${round3(frame.width)}mm`;
      instance.element.style.height = `${round3(frame.height)}mm`;
    }
    this.host.layer()?.showDragGuides(state.sheet, guidesV, guidesH);
  }

  /** The live frame for a pointer delta: per-direction edge math, then the
   * moving edge snaps (smart guides first, grid step as the fallback) and the
   * result clamps into the parent content box at the 2 mm minimum. */
  private resizeFrame(
    state: ResizeState,
    dxMm: number,
    dyMm: number
  ): { frame: IrFrame; guidesV: number[]; guidesH: number[] } {
    const orig = state.frame;
    const east = state.direction.includes("e");
    const west = state.direction.includes("w");
    const south = state.direction.includes("s");
    const north = state.direction.includes("n");
    const config = state.config;
    const smart = config?.showSmartGuides !== false;
    // The grid step in mm (the visible grid is page-global: edges snap from
    // the page origin, the same reference the move gesture uses).
    const stepMm =
      config?.showGrid === true ? toPx(config.gridSize, config.unit) / toPx(1, "mm") : 0;
    const guidesV: number[] = [];
    const guidesH: number[] = [];
    let x = orig.x;
    let y = orig.y;
    let width = orig.width;
    let height = orig.height;

    if (east || west) {
      // Exactly one horizontal edge moves: east → right, west → left.
      let edgeMm = east
        ? state.originXMm + orig.width + dxMm
        : state.originXMm + dxMm;
      if (smart) {
        const best = closestSnap([edgeMm * UNIT_PX.mm], state.targetsX, SNAP_TOLERANCE_PX / state.zoom);
        if (best) {
          edgeMm = best.target / UNIT_PX.mm;
          guidesV.push(best.target);
        }
      }
      if (guidesV.length === 0 && stepMm > 0) {
        edgeMm = Math.round(edgeMm / stepMm) * stepMm;
      }
      if (east) {
        width = edgeMm - state.originXMm;
        width = clampMm(width, RESIZE_MIN_MM, state.parentWidth - orig.x);
      } else {
        x = orig.x + (edgeMm - state.originXMm);
        x = clampMm(x, 0, orig.x + orig.width - RESIZE_MIN_MM);
        width = orig.x + orig.width - x;
      }
    }

    if (north || south) {
      let edgeMm = south
        ? state.originYMm + orig.height + dyMm
        : state.originYMm + dyMm;
      if (smart) {
        const best = closestSnap([edgeMm * UNIT_PX.mm], state.targetsY, SNAP_TOLERANCE_PX / state.zoom);
        if (best) {
          edgeMm = best.target / UNIT_PX.mm;
          guidesH.push(best.target);
        }
      }
      if (guidesH.length === 0 && stepMm > 0) {
        edgeMm = Math.round(edgeMm / stepMm) * stepMm;
      }
      if (south) {
        height = edgeMm - state.originYMm;
        height = clampMm(height, RESIZE_MIN_MM, state.parentHeight - orig.y);
      } else {
        y = orig.y + (edgeMm - state.originYMm);
        y = clampMm(y, 0, orig.y + orig.height - RESIZE_MIN_MM);
        height = orig.y + orig.height - y;
      }
    }

    return { frame: { x, y, width, height }, guidesV, guidesH };
  }

  private endResizePresentation(state: ResizeState): void {
    document.body.classList.remove(
      "rs-resizing",
      "rs-resizing--ew",
      "rs-resizing--ns",
      "rs-resizing--nwse",
      "rs-resizing--nesw"
    );
    this.stopAutoscroll();
    try {
      state.captureElement.releasePointerCapture(state.pointerId);
    } catch {
      /* never captured */
    }
  }

  private restoreResizeStyles(state: ResizeState): void {
    for (const instance of state.instances) {
      instance.element.style.left = instance.left;
      instance.element.style.top = instance.top;
      instance.element.style.width = instance.width;
      instance.element.style.height = instance.height;
    }
  }

  private readonly onPointerUp = (event: PointerEvent): void => {
    if (this.resize && event.pointerId === this.resize.pointerId) {
      this.commitResize();
      return;
    }
    if (this.flowDrag && event.pointerId === this.flowDrag.pointerId) {
      if (this.flowDrag.element.isConnected) {
        this.commitFlowDrag();
      } else {
        this.cancelFlowDrag(); // the chunk replaced the sheet under the gesture
      }
      return;
    }
    const drag = this.drag;
    if (!drag || event.pointerId !== drag.pointerId) {
      return;
    }
    const { id, moved, frameX, frameY, origFrameX, origFrameY, element, origStyleLeft, origStyleTop } = drag;
    this.drag = undefined;
    document.body.classList.remove("rs-dragging");
    this.stopAutoscroll();
    try {
      element.releasePointerCapture(drag.pointerId);
    } catch {
      /* never captured */
    }
    this.host.layer()?.clearDragGuides();
    if (!moved) {
      return;
    }
    const values: Record<string, number> = {};
    // Only the moved axes commit: a pure vertical move keeps `gridRef`
    // (rpts-v2 §7 precedence — a horizontal frame edit clears it).
    if (Math.abs(frameX - origFrameX) > 0.0005) {
      values["frame.x"] = round3(frameX);
    }
    if (Math.abs(frameY - origFrameY) > 0.0005) {
      values["frame.y"] = round3(frameY);
    }
    if (Object.keys(values).length > 0) {
      this.host.edit({ op: "setProps", id, values });
    } else {
      // Snapping returned the block to its origin: no op, no stray preview.
      element.style.left = origStyleLeft;
      element.style.top = origStyleTop;
    }
    this.host.layer()?.setSelection(this.host.selection());
  };

  /** One gesture = one op: the release commits the four frame values (3-decimal
   * mm) only when the frame changed; a no-op release restores the preview. */
  private commitResize(): void {
    const state = this.resize;
    if (!state) {
      return;
    }
    this.resize = undefined;
    this.endResizePresentation(state);
    this.host.layer()?.clearDragGuides();
    const orig = state.frame;
    const now = state.frameNow;
    const changed =
      Math.abs(now.x - orig.x) > 0.0005 ||
      Math.abs(now.y - orig.y) > 0.0005 ||
      Math.abs(now.width - orig.width) > 0.0005 ||
      Math.abs(now.height - orig.height) > 0.0005;
    if (!changed) {
      this.restoreResizeStyles(state);
      this.host.layer()?.setSelection(this.host.selection());
      return;
    }
    this.host.edit({
      op: "setProps",
      id: state.id,
      values: {
        "frame.x": round3(now.x),
        "frame.y": round3(now.y),
        "frame.width": round3(now.width),
        "frame.height": round3(now.height),
      },
    });
    this.host.layer()?.setSelection(this.host.selection());
  }

  private readonly onPointerCancel = (event: PointerEvent): void => {
    if (this.resize && event.pointerId === this.resize.pointerId) {
      this.cancelResize();
      return;
    }
    if (this.flowDrag && event.pointerId === this.flowDrag.pointerId) {
      this.cancelFlowDrag();
      return;
    }
    if (this.drag && event.pointerId === this.drag.pointerId) {
      this.cancelDrag();
    }
  };

  // ── snapping ─────────────────────────────────────────────────────────────

  /** Snap targets in sheet-local unscaled px: page + content-box edges/centers
   * and every sibling box (same parent) edges/centers. Measured rects are
   * divided by the zoom, so the targets match the unscaled probe values. */
  private collectSnapTargets(element: HTMLElement, sheetRect: DOMRect, zoom: number): { x: number[]; y: number[] } {
    const sheetWidth = sheetRect.width / zoom;
    const sheetHeight = sheetRect.height / zoom;
    const x: number[] = [0, sheetWidth, sheetWidth / 2];
    const y: number[] = [0, sheetHeight, sheetHeight / 2];
    const setup = this.host.ir()?.pageSetup;
    if (setup) {
      const l = toPx(setup.margins.left, "mm");
      const r = toPx(setup.margins.right, "mm");
      const t = toPx(setup.margins.top, "mm");
      const b = toPx(setup.margins.bottom, "mm");
      x.push(l, sheetWidth - r, l + (sheetWidth - l - r) / 2);
      y.push(t, sheetHeight - b, t + (sheetHeight - t - b) / 2);
    }
    const container = element.parentElement;
    if (container) {
      for (const sibling of Array.from(container.children)) {
        if (sibling === element || !(sibling as HTMLElement).dataset?.rsId) {
          continue;
        }
        const rect = sibling.getBoundingClientRect();
        const width = rect.width / zoom;
        const height = rect.height / zoom;
        const left = (rect.left - sheetRect.left) / zoom;
        const top = (rect.top - sheetRect.top) / zoom;
        x.push(left, left + width, left + width / 2);
        y.push(top, top + height, top + height / 2);
      }
    }
    return { x, y };
  }

  private snap(
    drag: DragState,
    dxRaw: number,
    dyRaw: number
  ): { dx: number; dy: number; guidesV: number[]; guidesH: number[] } {
    let dx = dxRaw;
    let dy = dyRaw;
    const guidesV: number[] = [];
    const guidesH: number[] = [];
    const config = this.host.precision();
    const smart = config?.showSmartGuides !== false;
    const grid = config?.showGrid === true;
    const stepPx = config ? Math.max(1, toPx(config.gridSize, config.unit)) : 0;

    if (smart) {
      // Screen-constant tolerance: the probes/targets are unscaled, so a
      // 6 screen px tolerance is 6/z unscaled px.
      const tolerance = SNAP_TOLERANCE_PX / drag.zoom;
      const bestX = closestSnap(
        [drag.sheetLeft + dx, drag.sheetLeft + dx + drag.widthPx / 2, drag.sheetLeft + dx + drag.widthPx],
        drag.targetsX,
        tolerance
      );
      if (bestX) {
        dx += bestX.delta;
        guidesV.push(bestX.target);
      }
      const bestY = closestSnap(
        [drag.sheetTop + dy, drag.sheetTop + dy + drag.heightPx / 2, drag.sheetTop + dy + drag.heightPx],
        drag.targetsY,
        tolerance
      );
      if (bestY) {
        dy += bestY.delta;
        guidesH.push(bestY.target);
      }
    }
    if (guidesV.length === 0 && grid && stepPx > 0) {
      const snapped = Math.round((drag.sheetLeft + dx) / stepPx) * stepPx;
      dx = snapped - drag.sheetLeft;
    }
    if (guidesH.length === 0 && grid && stepPx > 0) {
      const snapped = Math.round((drag.sheetTop + dy) / stepPx) * stepPx;
      dy = snapped - drag.sheetTop;
    }
    return { dx, dy, guidesV, guidesH };
  }

  // ── auto-scroll ──────────────────────────────────────────────────────────

  private startAutoscroll(): void {
    if (this.dragRaf) {
      return;
    }
    const tick = (): void => {
      this.dragRaf = 0;
      // The same edge auto-scroll serves the move, resize and flow gestures.
      const gesture = this.resize ?? this.drag ?? this.flowDrag;
      if (!gesture) {
        return;
      }
      const height = window.innerHeight;
      const y = gesture.lastClientY;
      if (y < AUTOSCROLL_ZONE_PX) {
        window.scrollBy(0, -AUTOSCROLL_MAX_PX * (1 - Math.max(0, y) / AUTOSCROLL_ZONE_PX));
      } else if (y > height - AUTOSCROLL_ZONE_PX) {
        window.scrollBy(
          0,
          AUTOSCROLL_MAX_PX * ((y - (height - AUTOSCROLL_ZONE_PX)) / AUTOSCROLL_ZONE_PX)
        );
      }
      this.dragRaf = window.requestAnimationFrame(tick);
    };
    this.dragRaf = window.requestAnimationFrame(tick);
  }

  private stopAutoscroll(): void {
    if (this.dragRaf) {
      window.cancelAnimationFrame(this.dragRaf);
      this.dragRaf = 0;
    }
  }

  // ── context menu ─────────────────────────────────────────────────────────

  private readonly onContextMenu = (event: MouseEvent): void => {
    const target = event.target as Element | null;
    const element =
      target && typeof target.closest === "function" ? target.closest(BLOCK_SELECTOR) : null;
    if (!element || !this.sheets.contains(element)) {
      return;
    }
    const id = element.getAttribute("data-rs-id");
    if (!id) {
      return;
    }
    if (this.resize) {
      this.cancelResize();
    }
    if (this.drag) {
      this.cancelDrag();
    }
    if (this.flowDrag) {
      this.cancelFlowDrag();
    }
    event.preventDefault();
    this.host.select(id);
    const items = this.host.menuFor(id);
    if (items.length === 0) {
      return;
    }
    this.openMenu(event.clientX, event.clientY, items);
  };

  /** Keyboard path (D017 / WP31): ContextMenu / Shift+F10 on the selection
   * opens the same block menu the pointer opens, anchored to the block. */
  public openMenuForSelection(): boolean {
    const id = this.host.selection();
    if (!id) {
      return false;
    }
    const element = this.sheets.querySelector(
      `[data-rs-id="${cssEscape(id)}"]`
    ) as HTMLElement | null;
    const items = this.host.menuFor(id);
    if (!element || items.length === 0) {
      return false;
    }
    const rect = element.getBoundingClientRect();
    this.openMenu(rect.left + 8, rect.top + 8, items, true);
    return true;
  }

  private openMenu(
    x: number,
    y: number,
    items: MenuItem[],
    keyboard = false
  ): void {
    this.closeMenu();
    const menu = document.createElement("div");
    menu.className = "rs-menu";
    menu.setAttribute("role", "menu");
    menu.setAttribute("aria-label", t("menuLabel"));
    menu.setAttribute("aria-orientation", "vertical");
    menu.addEventListener("contextmenu", (event) => event.preventDefault());
    const buttons: HTMLButtonElement[] = [];
    for (const item of items) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "rs-menu-item";
      button.setAttribute("role", "menuitem");
      button.tabIndex = -1;
      button.textContent = item.label;
      button.disabled = item.disabled === true;
      button.addEventListener("click", (event) => {
        event.stopPropagation();
        this.closeMenu();
        item.run();
      });
      menu.appendChild(button);
      buttons.push(button);
    }
    // Roving tabindex: arrows move focus between enabled items, Home/End jump.
    const focusAt = (index: number): void => {
      const enabled = buttons.filter((button) => !button.disabled);
      if (enabled.length === 0) {
        return;
      }
      const next = ((index % enabled.length) + enabled.length) % enabled.length;
      for (const button of buttons) {
        button.tabIndex = -1;
      }
      enabled[next].tabIndex = 0;
      enabled[next].focus();
    };
    menu.addEventListener("keydown", (event) => {
      // The menu owns the keyboard while it is open: canvas shortcuts must not
      // also fire (Enter would focus Props, arrows would move the selection).
      event.stopPropagation();
      const enabled = buttons.filter((button) => !button.disabled);
      const current = enabled.indexOf(document.activeElement as HTMLButtonElement);
      switch (event.key) {
        case "ArrowDown":
          event.preventDefault();
          focusAt(current + 1);
          break;
        case "ArrowUp":
          event.preventDefault();
          focusAt(current - 1);
          break;
        case "Home":
          event.preventDefault();
          focusAt(0);
          break;
        case "End":
          event.preventDefault();
          focusAt(enabled.length - 1);
          break;
        case "Escape":
          event.preventDefault();
          this.closeMenu();
          break;
        case "Tab":
          // A menu is a modal popover: Tab closes it instead of escaping to
          // page chrome behind it.
          this.closeMenu();
          break;
      }
    });
    document.body.appendChild(menu);
    const rect = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(4, Math.min(x, window.innerWidth - rect.width - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(y, window.innerHeight - rect.height - 4))}px`;
    this.menu = menu;
    if (keyboard) {
      this.menuReturnFocus =
        document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
      focusAt(0);
    }
  }

  private closeMenu(): void {
    this.menu?.remove();
    this.menu = undefined;
    const target = this.menuReturnFocus;
    this.menuReturnFocus = undefined;
    if (target && target.isConnected) {
      target.focus({ preventScroll: true });
    }
  }
}

/** The snap candidate closest to any probe, within the tolerance (unscaled px),
 * or undefined. */
function closestSnap(
  probes: number[],
  targets: number[],
  tolerance: number = SNAP_TOLERANCE_PX
): { delta: number; target: number } | undefined {
  let best: { delta: number; target: number } | undefined;
  for (const target of targets) {
    for (const probe of probes) {
      const delta = target - probe;
      if (!best || Math.abs(delta) < Math.abs(best.delta)) {
        best = { delta, target };
      }
    }
  }
  return best && Math.abs(best.delta) <= tolerance ? best : undefined;
}
