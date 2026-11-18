// Canvas-native precision layer (D013 §7): one implementation over the real
// page sheets — positioned `.rs-page` boxes and Paged.js `.pagedjs_page`
// sheets. Presentation only: the layer never intercepts pointer events, never
// mutates the IR, and is rebuilt after every chunk.
//
//  - snap-grid overlay + margin guides, nested in the sheet itself
//    (`.rs-sheet-*`; the grid covers the page box, the guides trace the
//    content box — page minus margins, or the Paged.js content area);
//  - unit-aware rulers with minor/major ticks, cursor markers and a page-size
//    chip around every sheet (`.rs-ruler*`);
//  - a cursor readout (chip + crosshair) following the pointer over a sheet,
//    in page coordinates;
//  - smart guides for the selected block: edge lines, the content-box center
//    line and live distances to the content-box edges (`.rs-guide`, `.rs-dist`).
//
// All measurements are unscaled CSS px at 96 dpi, formatted in the active
// editor unit (mm/cm/in/pt/px). The layer lives INSIDE the zoomed
// `.rs-sheets` wrapper (D017 / WP26c2), so every `getBoundingClientRect()` /
// pointer value is a client px multiplied by the zoom and is divided back by
// `canvasZoom()` before it is written into an overlay (which is in unscaled px
// and therefore aligns at any zoom). `toPx(mm)` values are never divided.
import type { IrPageSetup } from "../../../src/ir";
import { canvasZoom, zoomedPx } from "./zoom";

export type EditorUnit = "mm" | "cm" | "in" | "pt" | "px";

export interface PrecisionConfig {
  unit: EditorUnit;
  gridSize: number;
  showGrid: boolean;
  showRulers: boolean;
  showSmartGuides: boolean;
}

const PX_PER_IN = 96;
export const UNIT_PX: Record<EditorUnit, number> = {
  mm: PX_PER_IN / 25.4,
  cm: (PX_PER_IN / 25.4) * 10,
  in: PX_PER_IN,
  pt: PX_PER_IN / 72,
  px: 1,
};

export function toPx(value: number, unit: EditorUnit): number {
  return value * UNIT_PX[unit];
}

export function fromPx(px: number, unit: EditorUnit): number {
  return px / UNIT_PX[unit];
}

function formatValue(value: number, unit: EditorUnit): string {
  const decimals = unit === "px" ? 0 : unit === "mm" || unit === "pt" ? 1 : 2;
  return value.toFixed(decimals);
}

export function formatPx(px: number, unit: EditorUnit): string {
  return formatValue(fromPx(px, unit), unit);
}

/** A millimetre length formatted in the active unit (page geometry). */
function formatMm(mm: number, unit: EditorUnit): string {
  return formatPx(toPx(mm, "mm"), unit);
}

// Attribute-safe selector escaping (shared with the canvas selection layer):
// uses the native CSS.escape when present, falls back to a literal escape
// elsewhere. The native API is read off the CSS namespace explicitly — never
// through this function's own name.
export function cssEscape(value: string): string {
  const nativeCss = (globalThis as { CSS?: { escape?: (v: string) => string } }).CSS;
  if (nativeCss && typeof nativeCss.escape === "function") {
    return nativeCss.escape(value);
  }
  return value.replace(/([^a-zA-Z0-9_\u00A0-\uFFFF-])/g, "\\$1");
}

// Minor/major ruler steps per unit (in unit space).
const RULER_STEPS: Record<EditorUnit, { minor: number; major: number }> = {
  mm: { minor: 5, major: 10 },
  cm: { minor: 0.5, major: 1 },
  in: { minor: 0.25, major: 1 },
  pt: { minor: 25, major: 100 },
  px: { minor: 50, major: 100 },
};

const PAGE_SIZES_MM: Record<string, [number, number]> = {
  A4: [210, 297],
  A5: [148, 210],
  Letter: [215.9, 279.4],
  Legal: [215.9, 355.6],
};

export function pageSizeMm(setup: IrPageSetup): [number, number] {
  if (typeof setup.size === "string") {
    return PAGE_SIZES_MM[setup.size] ?? PAGE_SIZES_MM.A4;
  }
  return [setup.size.width, setup.size.height];
}

// ── layer ─────────────────────────────────────────────────────────────────────

const SHEET_SELECTOR = ".rs-page, .pagedjs_page";
/** Ruler strip thickness (unscaled px) — also the overhang the zoom wrapper
 * must reserve outside the sheet box (canvas.tsx). */
export const RULER_STRIP_PX = 18;
const RULER = RULER_STRIP_PX;

interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

interface SheetMetrics {
  sheet: Element;
  /** Sheet box in layer coordinates (unscaled px, scroll-invariant). */
  left: number;
  top: number;
  width: number;
  height: number;
  /** Content box (page minus margins / Paged.js area) in sheet-local px. */
  content: Box;
  rulerX?: HTMLElement;
  rulerY?: HTMLElement;
  cursorX?: HTMLElement;
  cursorY?: HTMLElement;
}

interface CursorSpot {
  sheet: Element;
  x: number;
  y: number;
}

/**
 * The canvas-native precision layer. Attach to the `.rs-sheets` container:
 * state arrives through the setters, `refresh()` rebuilds after every chunk
 * (the chunker replaces the sheet DOM — and the layer with it).
 */
export class CanvasPrecisionLayer {
  private config: PrecisionConfig | undefined;
  private pageSetup: IrPageSetup | undefined;
  private selection: string | null = null;
  private readonly metrics: SheetMetrics[] = [];
  private layer: HTMLDivElement | undefined;
  private cursor: CursorSpot | null = null;
  private cursorChip: HTMLDivElement | undefined;
  private cursorLineV: HTMLDivElement | undefined;
  private cursorLineH: HTMLDivElement | undefined;
  private resizeQueued = false;
  private readonly dragGuides: HTMLElement[] = [];

  constructor(private readonly sheets: HTMLElement) {
    this.sheets.addEventListener("mousemove", this.onMouseMove);
    this.sheets.addEventListener("mouseleave", this.onMouseLeave);
    window.addEventListener("resize", this.onResize);
    // A sheet can scroll internally (the renderer's nested placements may sit
    // below the page box) and the window scrolls the sheets: the overlays live
    // in layer coordinates, so a scroll re-places the selection guides and the
    // cursor readout against the new viewport.
    window.addEventListener("scroll", this.onScroll, true);
  }

  public setSelection(id: string | null): void {
    this.selection = id;
    if (this.config?.showSmartGuides) {
      this.renderGuides();
    }
  }

  /** Hides the selection smart guides while a drag previews the block. */
  public hideSelectionGuides(): void {
    this.layer?.querySelectorAll(".rs-guide:not(.rs-guide--drag), .rs-dist").forEach((el) => el.remove());
  }

  /** Draws the active drag's alignment guides (sheet-local px). */
  public showDragGuides(sheet: Element, vertical: number[], horizontal: number[]): void {
    this.clearDragGuides();
    const layer = this.layer;
    const metric = this.metrics.find((m) => m.sheet === sheet);
    if (!layer || !metric) {
      return;
    }
    const line = (cls: string, x: number, y: number, width: number, height: number): void => {
      const el = document.createElement("div");
      el.className = cls;
      el.style.left = `${Math.round(x)}px`;
      el.style.top = `${Math.round(y)}px`;
      el.style.width = `${width}px`;
      el.style.height = `${height}px`;
      layer.appendChild(el);
      this.dragGuides.push(el);
    };
    for (const x of vertical) {
      line("rs-guide rs-guide--drag rs-guide--v", metric.left + x, metric.top, 1, metric.height);
    }
    for (const y of horizontal) {
      line("rs-guide rs-guide--drag rs-guide--h", metric.left, metric.top + y, metric.width, 1);
    }
  }

  public clearDragGuides(): void {
    for (const el of this.dragGuides) {
      el.remove();
    }
    this.dragGuides.length = 0;
  }

  /**
   * Rebuild every decoration with the given state (after a chunk, a config
   * change or a resize). The canvas pushes the full state on every call: the
   * first `load` arrives before the sheets container exists, so the layer
   * instance may be created later — state must never rely on an earlier call.
   */
  public refresh(config: PrecisionConfig | undefined, pageSetup: IrPageSetup | undefined, selection: string | null): void {
    this.config = config;
    this.pageSetup = pageSetup;
    this.selection = selection;
    this.metrics.length = 0;
    this.layer?.remove();
    this.layer = undefined;
    this.dragGuides.length = 0;
    this.cursorChip = undefined;
    this.cursorLineV = undefined;
    this.cursorLineH = undefined;
    if (this.cursor && !this.sheets.contains(this.cursor.sheet)) {
      this.cursor = null;
    }
    this.sheets.querySelectorAll(".rs-sheet-overlay").forEach((el) => el.remove());
    const current = this.config;
    if (!current) {
      return;
    }
    this.decorateSheets(current);
    this.layer = document.createElement("div");
    this.layer.className = "rs-precision-layer";
    this.sheets.appendChild(this.layer);
    this.measureSheets(current);
    if (current.showSmartGuides) {
      this.renderGuides();
    }
    this.renderCursor();
  }

  public dispose(): void {
    this.sheets.removeEventListener("mousemove", this.onMouseMove);
    this.sheets.removeEventListener("mouseleave", this.onMouseLeave);
    window.removeEventListener("resize", this.onResize);
    window.removeEventListener("scroll", this.onScroll, true);
    this.layer?.remove();
    this.layer = undefined;
    this.dragGuides.length = 0;
    this.sheets.querySelectorAll(".rs-sheet-overlay").forEach((el) => el.remove());
  }

  // ── sheet-nested overlays (no measurement needed) ──────────────────────────

  private decorateSheets(config: PrecisionConfig): void {
    const step = Math.max(1, toPx(config.gridSize, config.unit));
    for (const sheet of Array.from(this.sheets.querySelectorAll(SHEET_SELECTOR))) {
      const positioned = sheet.classList.contains("rs-page");
      if (config.showGrid) {
        const host = positioned ? sheet : sheet.querySelector(".pagedjs_pagebox");
        if (host) {
          const grid = document.createElement("div");
          grid.className = "rs-sheet-overlay rs-sheet-grid";
          grid.style.backgroundSize = `${step}px ${step}px`;
          host.appendChild(grid);
        }
      }
      if (config.showRulers) {
        if (positioned && this.pageSetup) {
          const m = this.pageSetup.margins;
          const margins = document.createElement("div");
          margins.className = "rs-sheet-overlay rs-sheet-margins";
          margins.style.left = `${toPx(m.left, "mm")}px`;
          margins.style.top = `${toPx(m.top, "mm")}px`;
          margins.style.right = `${toPx(m.right, "mm")}px`;
          margins.style.bottom = `${toPx(m.bottom, "mm")}px`;
          sheet.appendChild(margins);
        } else {
          const area = sheet.querySelector(".pagedjs_area");
          if (area) {
            const margins = document.createElement("div");
            margins.className = "rs-sheet-overlay rs-sheet-margins";
            area.appendChild(margins);
          }
        }
      }
    }
  }

  // ── measured decorations (rulers, guides, cursor) ──────────────────────────

  private measureSheets(config: PrecisionConfig): void {
    const layer = this.layer;
    if (!layer) {
      return;
    }
    // Client px → unscaled layout px: the sheets live inside the zoom
    // transform, so every measured box is scaled by `z` (D017 / WP26c2).
    const z = canvasZoom();
    const base = this.sheets.getBoundingClientRect();
    for (const sheet of Array.from(this.sheets.querySelectorAll(SHEET_SELECTOR))) {
      const rect = sheet.getBoundingClientRect();
      const width = rect.width / z;
      const height = rect.height / z;
      if (width < 1 || height < 1) {
        continue; // no layout engine (headless): rulers would be meaningless
      }
      const positioned = sheet.classList.contains("rs-page");
      let content: Box;
      if (positioned && this.pageSetup) {
        const m = this.pageSetup.margins;
        const left = toPx(m.left, "mm");
        const top = toPx(m.top, "mm");
        content = {
          left,
          top,
          width: Math.max(0, width - left - toPx(m.right, "mm")),
          height: Math.max(0, height - top - toPx(m.bottom, "mm")),
        };
      } else {
        const area = sheet.querySelector(".pagedjs_area");
        const areaRect = area?.getBoundingClientRect();
        content =
          areaRect && areaRect.width > 0
            ? {
                left: (areaRect.left - rect.left) / z,
                top: (areaRect.top - rect.top) / z,
                width: areaRect.width / z,
                height: areaRect.height / z,
              }
            : { left: 0, top: 0, width, height };
      }
      const metric: SheetMetrics = {
        sheet,
        left: (rect.left - base.left) / z,
        top: (rect.top - base.top) / z,
        width,
        height,
        content,
      };
      if (config.showRulers) {
        this.addRulers(metric, config.unit);
      }
      this.metrics.push(metric);
    }
  }

  private addRulers(metric: SheetMetrics, unit: EditorUnit): void {
    const layer = this.layer;
    if (!layer) {
      return;
    }
    const { minor, major } = RULER_STEPS[unit];
    const minorPx = toPx(minor, unit);
    const majorPx = toPx(major, unit);

    const rulerX = document.createElement("div");
    rulerX.className = "rs-ruler rs-ruler--x";
    rulerX.style.left = `${metric.left}px`;
    rulerX.style.top = `${metric.top - RULER}px`;
    rulerX.style.width = `${metric.width}px`;
    rulerX.style.height = `${RULER}px`;
    const countX = Math.floor(metric.width / minorPx);
    for (let i = 0; i <= countX; i++) {
      const p = i * minorPx;
      const isMajor = Math.abs(p / majorPx - Math.round(p / majorPx)) < 1e-6;
      const tick = document.createElement("div");
      tick.className = `rs-ruler-tick${isMajor ? " rs-ruler-tick--major" : ""}`;
      tick.style.left = `${p}px`;
      tick.style.top = "0";
      tick.style.width = "1px";
      tick.style.height = `${isMajor ? 10 : 5}px`;
      rulerX.appendChild(tick);
      if (isMajor) {
        const label = document.createElement("div");
        label.className = "rs-ruler-label";
        label.style.left = `${p + 3}px`;
        label.style.top = "8px";
        label.textContent = formatPx(p, unit);
        rulerX.appendChild(label);
      }
    }
    const cursorX = document.createElement("div");
    cursorX.className = "rs-ruler-cursor";
    rulerX.appendChild(cursorX);
    metric.cursorX = cursorX;

    const rulerY = document.createElement("div");
    rulerY.className = "rs-ruler rs-ruler--y";
    rulerY.style.left = `${metric.left - RULER}px`;
    rulerY.style.top = `${metric.top}px`;
    rulerY.style.width = `${RULER}px`;
    rulerY.style.height = `${metric.height}px`;
    const countY = Math.floor(metric.height / minorPx);
    for (let i = 0; i <= countY; i++) {
      const p = i * minorPx;
      const isMajor = Math.abs(p / majorPx - Math.round(p / majorPx)) < 1e-6;
      const tick = document.createElement("div");
      tick.className = `rs-ruler-tick${isMajor ? " rs-ruler-tick--major" : ""}`;
      tick.style.top = `${p}px`;
      tick.style.left = "0";
      tick.style.height = "1px";
      tick.style.width = `${isMajor ? 10 : 5}px`;
      rulerY.appendChild(tick);
      if (isMajor) {
        const label = document.createElement("div");
        label.className = "rs-ruler-label";
        label.style.top = `${p + 2}px`;
        label.style.left = "12px"; // rotated along the strip (styles.css)
        label.textContent = formatPx(p, unit);
        rulerY.appendChild(label);
      }
    }
    const cursorY = document.createElement("div");
    cursorY.className = "rs-ruler-cursor";
    rulerY.appendChild(cursorY);
    metric.cursorY = cursorY;

    if (this.pageSetup) {
      const [w, h] = pageSizeMm(this.pageSetup);
      const chip = document.createElement("div");
      chip.className = "rs-ruler-size";
      chip.textContent = `${formatMm(w, unit)} × ${formatMm(h, unit)} ${unit}`;
      rulerX.appendChild(chip);
    }

    layer.append(rulerX, rulerY);
    metric.rulerX = rulerX;
    metric.rulerY = rulerY;
  }

  // ── smart guides ───────────────────────────────────────────────────────────

  private renderGuides(): void {
    const layer = this.layer;
    if (!layer) {
      return;
    }
    layer.querySelectorAll(".rs-guide, .rs-dist").forEach((el) => el.remove());
    const id = this.selection;
    if (!id) {
      return;
    }
    const selector = `[data-rs-id="${cssEscape(id)}"]`;
    for (const metric of this.metrics) {
      const el = metric.sheet.querySelector(selector);
      if (!el) {
        continue;
      }
      // Both boxes are measured NOW: the delta is scroll-invariant (the layer
      // moves with the sheets) and the zoom divides out, so the guide lands on
      // the block edge even after the window scrolled since the last refresh.
      const z = canvasZoom();
      const sheetRect = metric.sheet.getBoundingClientRect();
      const rect = el.getBoundingClientRect();
      const box: Box = {
        left: metric.left + (rect.left - sheetRect.left) / z,
        top: metric.top + (rect.top - sheetRect.top) / z,
        width: rect.width / z,
        height: rect.height / z,
      };
      this.addGuides(metric, box);
      return; // the first chunked instance drives the guides
    }
  }

  private addGuides(metric: SheetMetrics, box: Box): void {
    const layer = this.layer;
    if (!layer) {
      return;
    }
    const line = (cls: string, x: number, y: number, width: number, height: number): void => {
      const el = document.createElement("div");
      el.className = cls;
      el.style.left = `${Math.round(x)}px`;
      el.style.top = `${Math.round(y)}px`;
      el.style.width = `${width}px`;
      el.style.height = `${height}px`;
      layer.appendChild(el);
    };
    line("rs-guide rs-guide--v", box.left, metric.top, 1, metric.height);
    line("rs-guide rs-guide--v", box.left + box.width, metric.top, 1, metric.height);
    line("rs-guide rs-guide--h", metric.left, box.top, metric.width, 1);
    line("rs-guide rs-guide--h", metric.left, box.top + box.height, metric.width, 1);
    const centerX = metric.left + metric.content.left + metric.content.width / 2;
    line("rs-guide rs-guide--center", centerX, metric.top, 1, metric.height);

    const unit = this.config?.unit ?? "mm";
    const chip = (x: number, y: number, px: number): void => {
      if (px <= 1) {
        return;
      }
      const el = document.createElement("div");
      el.className = "rs-dist";
      el.style.left = `${Math.round(x)}px`;
      el.style.top = `${Math.round(y)}px`;
      el.textContent = `${formatPx(px, unit)} ${unit}`;
      layer.appendChild(el);
    };
    const cLeft = metric.left + metric.content.left;
    const cTop = metric.top + metric.content.top;
    const cRight = cLeft + metric.content.width;
    const cBottom = cTop + metric.content.height;
    chip((cLeft + box.left) / 2, box.top + box.height / 2, box.left - cLeft);
    chip((box.left + box.width + cRight) / 2, box.top + box.height / 2, cRight - (box.left + box.width));
    chip(box.left + box.width / 2, (cTop + box.top) / 2, box.top - cTop);
    chip(box.left + box.width / 2, (box.top + box.height + cBottom) / 2, cBottom - (box.top + box.height));
  }

  // ── cursor readout ─────────────────────────────────────────────────────────

  private renderCursor(): void {
    const layer = this.layer;
    const config = this.config;
    if (!layer || !config) {
      return;
    }
    if (!this.cursorChip || !this.cursorLineV || !this.cursorLineH) {
      const chip = document.createElement("div");
      chip.className = "rs-cursor-chip";
      const lineV = document.createElement("div");
      lineV.className = "rs-cursor-line";
      const lineH = document.createElement("div");
      lineH.className = "rs-cursor-line";
      layer.append(chip, lineV, lineH);
      this.cursorChip = chip;
      this.cursorLineV = lineV;
      this.cursorLineH = lineH;
    }
    const chip = this.cursorChip;
    const lineV = this.cursorLineV;
    const lineH = this.cursorLineH;
    for (const metric of this.metrics) {
      if (metric.cursorX) {
        metric.cursorX.style.display = "none";
      }
      if (metric.cursorY) {
        metric.cursorY.style.display = "none";
      }
    }
    const cursor = this.cursor;
    const metric = cursor ? this.metrics.find((m) => m.sheet === cursor.sheet) : undefined;
    if (!cursor || !metric || !config.showRulers) {
      chip.style.display = "none";
      lineV.style.display = "none";
      lineH.style.display = "none";
      return;
    }
    const x = Math.min(Math.max(cursor.x, 0), metric.width);
    const y = Math.min(Math.max(cursor.y, 0), metric.height);
    const unit = config.unit;
    chip.style.display = "block";
    chip.style.left = `${Math.round(metric.left + x + 12)}px`;
    chip.style.top = `${Math.round(metric.top + y + 14)}px`;
    chip.textContent = `${formatPx(x, unit)}, ${formatPx(y, unit)} ${unit}`;
    lineV.style.display = "block";
    lineV.style.left = `${Math.round(metric.left + x)}px`;
    lineV.style.top = `${metric.top}px`;
    lineV.style.width = "1px";
    lineV.style.height = `${metric.height}px`;
    lineH.style.display = "block";
    lineH.style.left = `${metric.left}px`;
    lineH.style.top = `${Math.round(metric.top + y)}px`;
    lineH.style.width = `${metric.width}px`;
    lineH.style.height = "1px";
    if (metric.cursorX) {
      metric.cursorX.style.display = "block";
      metric.cursorX.style.left = `${Math.round(x)}px`;
    }
    if (metric.cursorY) {
      metric.cursorY.style.display = "block";
      metric.cursorY.style.top = `${Math.round(y)}px`;
    }
  }

  private readonly onMouseMove = (event: MouseEvent): void => {
    const target = event.target as Element | null;
    const sheet = target && typeof target.closest === "function" ? target.closest(SHEET_SELECTOR) : null;
    if (!sheet || !this.sheets.contains(sheet)) {
      return;
    }
    const rect = sheet.getBoundingClientRect();
    if (rect.width < 1 || rect.height < 1) {
      return;
    }
    // Pointer client px → page coordinates in unscaled px (the readout is
    // written into the transformed layer, so it must be unscaled).
    const x = zoomedPx(event.clientX - rect.left);
    const y = zoomedPx(event.clientY - rect.top);
    const previous = this.cursor;
    if (previous && previous.sheet === sheet && Math.abs(previous.x - x) < 0.5 && Math.abs(previous.y - y) < 0.5) {
      return;
    }
    this.cursor = { sheet, x, y };
    this.renderCursor();
  };

  private readonly onMouseLeave = (): void => {
    if (!this.cursor) {
      return;
    }
    this.cursor = null;
    this.renderCursor();
  };

  private readonly onResize = (): void => {
    if (this.resizeQueued) {
      return;
    }
    this.resizeQueued = true;
    window.requestAnimationFrame(() => {
      this.resizeQueued = false;
      this.refresh(this.config, this.pageSetup, this.selection);
    });
  };

  /** A scroll (window or inside a sheet) moves the sheets under the fixed
   * layer: re-place the guides and the cursor, keep the rulers as they are. */
  private readonly onScroll = (): void => {
    if (!this.config) {
      return;
    }
    if (this.config.showSmartGuides) {
      this.renderGuides();
    }
    this.renderCursor();
  };
}
