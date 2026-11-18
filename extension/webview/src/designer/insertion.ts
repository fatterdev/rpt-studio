// Contextual insertion affordance (D017 / WP25): hovering a block shows a thin
// insertion line with a `+` button on the gap edge. The bar is presentation
// only — it posts an `insertHere` intent and the host owns the op (the single
// IR mutator, one undo step). No per-chunk rebuild: pointer delegation on the
// `.rs-sheets` container, the bar itself lives on <body> in fixed position.
//
// Flow: the line sits on the hovered edge (top half = insert before, bottom
// half = insert after) and the intent carries the parent/index slot.
// Positioned: the line sits on the block's bottom edge and the intent carries
// the anchor id — the host derives the slot and the gap frame.
import { ProjectIR, ROOT_NODE_ID } from "../../../src/ir";

export interface InsertTarget {
  parentId?: string | null;
  index?: number | null;
  anchorId?: string;
}

export interface InsertionHost {
  /** The live IR (the host is the single mutator; the canvas reads it). */
  ir(): ProjectIR | undefined;
  /** One insertion intent — the host shows the QuickPick and applies the op. */
  insert(target: InsertTarget): void;
}

const BLOCK_SELECTOR = "[data-rs-id]";
/** The insertion affordance only owns the block's edge band (WP26e): the middle
 * stays drag space, and at low zoom a short block must not be covered by the
 * `+` button. The band scales with the block height but stays clickable. */
const EDGE_ZONE_MAX_PX = 10;
const EDGE_ZONE_MIN_PX = 3;
const EDGE_ZONE_RATIO = 0.2;

export class CanvasInsertionBars {
  private bar: HTMLElement | undefined;
  private target: InsertTarget | undefined;

  constructor(
    private readonly sheets: HTMLElement,
    private readonly host: InsertionHost
  ) {
    this.sheets.addEventListener("pointermove", this.onPointerMove);
    this.sheets.addEventListener("pointerleave", this.onPointerLeave);
    // The bar is anchored to the viewport: any scroll/resize invalidates it.
    window.addEventListener("scroll", this.onScroll, true);
    window.addEventListener("resize", this.onResize);
    // A pointer press anywhere outside the bar hides it (and never lets the
    // bar start a drag: it is not a descendant of the sheets).
    window.addEventListener("pointerdown", this.onWindowPointerDown, true);
  }

  public dispose(): void {
    this.hide();
    this.sheets.removeEventListener("pointermove", this.onPointerMove);
    this.sheets.removeEventListener("pointerleave", this.onPointerLeave);
    window.removeEventListener("scroll", this.onScroll, true);
    window.removeEventListener("resize", this.onResize);
    window.removeEventListener("pointerdown", this.onWindowPointerDown, true);
  }

  /** Drop the bar (stale geometry after a re-chunk, Escape, …). */
  public hide(): void {
    this.target = undefined;
    this.bar?.remove();
    this.bar = undefined;
  }

  private readonly onScroll = (): void => this.hide();

  private readonly onResize = (): void => this.hide();

  private readonly onPointerLeave = (event: PointerEvent): void => {
    const next = event.relatedTarget as Node | null;
    if (next && this.bar?.contains(next)) {
      return; // moving onto the `+` keeps the affordance alive
    }
    this.hide();
  };

  private readonly onWindowPointerDown = (event: PointerEvent): void => {
    const target = event.target as Node | null;
    if (target && this.bar?.contains(target)) {
      return; // the bar handles its own click
    }
    this.hide();
  };

  private readonly onPointerMove = (event: PointerEvent): void => {
    // A flow drag owns the gap affordance (WP26c1): the drop line is the
    // target, and a stray `+` would fight it. The class is set after the
    // 3 px threshold and cleared on drop/cancel.
    if (document.body.classList.contains("rs-flow-dragging")) {
      this.hide();
      return;
    }
    const target = event.target as Element | null;
    const element =
      target && typeof target.closest === "function" ? target.closest(BLOCK_SELECTOR) : null;
    if (!element || !this.sheets.contains(element)) {
      this.hide();
      return;
    }
    const ir = this.host.ir();
    const id = element.getAttribute("data-rs-id");
    if (!ir || !id) {
      this.hide();
      return;
    }
    const rect = element.getBoundingClientRect();
    const zone = Math.min(
      EDGE_ZONE_MAX_PX,
      Math.max(EDGE_ZONE_MIN_PX, rect.height * EDGE_ZONE_RATIO)
    );
    if (ir.layout === "positioned") {
      // Positioned blocks insert below the hovered block: only the bottom edge
      // band owns the affordance.
      if (rect.bottom - event.clientY > zone) {
        this.hide();
        return;
      }
      this.show({ anchorId: id }, rect, rect.bottom);
      return;
    }
    // Flow: the gap is the hovered edge of the block. The block middle is drag
    // space — a `+` there would swallow the pointerdown of a short block.
    const topDistance = event.clientY - rect.top;
    const bottomDistance = rect.bottom - event.clientY;
    if (topDistance > zone && bottomDistance > zone) {
      this.hide();
      return;
    }
    const after = bottomDistance < topDistance;
    const parent = element.getAttribute("data-rs-parent");
    const parentId = !parent || parent === ROOT_NODE_ID ? null : parent;
    const slot = Number(element.getAttribute("data-rs-index") ?? "0");
    const index = (Number.isFinite(slot) ? slot : 0) + (after ? 1 : 0);
    this.show({ parentId, index }, rect, after ? rect.bottom : rect.top);
  };

  private show(target: InsertTarget, rect: DOMRect, y: number): void {
    const bar = this.ensureBar();
    this.target = target;
    bar.style.left = `${rect.left}px`;
    bar.style.top = `${y}px`;
    bar.style.width = `${Math.max(rect.width, 24)}px`;
  }

  private ensureBar(): HTMLElement {
    if (this.bar) {
      return this.bar;
    }
    const bar = document.createElement("div");
    bar.className = "rs-insert-bar";
    const button = document.createElement("button");
    button.type = "button";
    button.className = "rs-insert-plus";
    button.setAttribute("aria-label", "Insert block here");
    button.title = "Insert block or field";
    button.textContent = "+";
    // The bar is not part of the sheet selection/drag surface: keep the press
    // and the click from reaching the canvas listeners.
    button.addEventListener("pointerdown", (event) => event.stopPropagation());
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      const target = this.target;
      this.hide();
      if (target) {
        this.host.insert(target);
      }
    });
    bar.appendChild(button);
    document.body.appendChild(bar);
    this.bar = bar;
    return bar;
  }
}
