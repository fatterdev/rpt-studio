// Paginated WYSIWYG canvas (REWRITE-PLAN d3): renders IR → HTML (shared renderer)
// → Paged.js page sheets, with a selection/interaction overlay on top.
//
// Invariants (§4):
//  - Edits never happen inside the chunked DOM. Every gesture posts an `edit` op
//    to the host; the host is the single IR mutator and answers with `{type:"ir"}`,
//    which triggers a debounced re-chunk preserving scroll and selection.
//  - Selection is re-applied by logical id after every chunk (all chunked
//    instances of the id light up).
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { Previewer, registerHandlers } from "pagedjs";
import { CanvasOp, findNode, isContainerNode, locateNode } from "../../../src/canvasOps";
import {
  IrFrame,
  IrNode,
  ProjectIR,
  ROOT_NODE_ID,
  pageContentSizeMm,
  pageSetupCss,
} from "../../../src/ir";
import {
  MODEL_MIME,
  ModelDragPayload,
  ModelSourceTree,
  defaultAlias,
  modelSources,
  parseModelDragPayload,
  planModelInsertion,
  relativePathInRepeat,
  repeatModel,
} from "../../../src/modelTree";
import { renderIrToHtml, renderPositionedToHtml, exprEvaluatorReady } from "../shared/renderIr";
import { ensureExprEvaluator } from "../shared/runtimeClient";
import { PageTokensHandler } from "../../../runtime/src/pageTokens";
import { CanvasPrecisionLayer, RULER_STRIP_PX, cssEscape, type PrecisionConfig } from "./precision";
import { CanvasInteractions, type MenuItem } from "./interactions";
import { CanvasInsertionBars, type InsertTarget } from "./insertion";
import { CanvasInlineText } from "./inlineText";
import { FieldsPanel } from "./fieldsPanel";
import { ZOOM_STEP, canvasZoom, clampZoom, setCanvasZoom } from "./zoom";
import { kindName, setDesignerLocale, t } from "./strings";
import "../shared/tokens.css";
import "../shared/renderIr.css";
import "./styles.css";

declare function acquireVsCodeApi(): {
  postMessage(message: unknown): void;
};
const vscode = acquireVsCodeApi();

/** One validation finding for the inline markers (D017 / WP30). */
export interface CanvasProblem {
  nodeId?: string;
  severity: "error" | "warning";
  message: string;
}

interface HostMessage {
  type:
    | "load"
    | "ir"
    | "precision"
    | "mode"
    | "reveal"
    | "selectBlock"
    | "problems"
    | "model"
    | "assets";
  ir?: ProjectIR;
  precision?: unknown;
  mode?: "design" | "data";
  sample?: unknown;
  /** External image assets (v2 `image.source` paths): path -> base64. */
  assets?: Record<string, string>;
  id?: string | null;
  /** Webview URI of the expression engine's wasm (D014 / WP5). */
  wasmUri?: string;
  /** UI locale (D017 / WP31): `it` or `en`; missing = navigator language. */
  locale?: string;
  /** Validation findings with a node hint (inline markers). */
  problems?: CanvasProblem[];
  /** Host alias for the same findings (DesignerPanel.postProblems). */
  items?: CanvasProblem[];
  /** DM3: the declared data model as a designer tree. */
  model?: ModelSourceTree[];
}

type CanvasMessage =
  | { type: "ready" }
  | { type: "selectionChanged"; id: string | null }
  | { type: "edit"; op: CanvasOp }
  | { type: "save" }
  | { type: "history"; dir: "undo" | "redo" }
  | { type: "pickImage"; id: string }
  | { type: "command"; command: string; detail?: string }
  // Insertion gesture (WP25): the gap slot (flow) or the anchor block.
  | { type: "insertHere"; parentId?: string | null; index?: number | null; anchorId?: string }
  // DM3: a Fields panel keyboard/double-click insert (the host resolves scope).
  | { type: "insertModel"; kind: "field" | "collection"; path: string }
  // DM3: a Fields panel drop: the gesture owns the slot and positioned frame.
  | {
      type: "insertModelAt";
      kind: "field" | "collection";
      path: string;
      parentId: string | null;
      index: number | null;
      frame?: IrFrame;
    };

const RECHUNK_DEBOUNCE_MS = 150;
const PENDING_EDIT_TIMEOUT_MS = 1000;
// Zoom (D017 / WP26c2): the wrapper reserves the ruler overhang on every side
// (2 px extra so the 1 px ruler border is never clipped).
const ZOOM_PAD_PX = RULER_STRIP_PX + 2;
// Fit-width leaves this much room for the canvas padding + a scrollbar.
const FIT_GUTTER_PX = 48;

/** A pointer-anchored zoom (Ctrl+wheel): the page point under the cursor must
 * stay under it after the transform and the scroll adjustment. */
interface ZoomAnchor {
  clientX: number;
  clientY: number;
  /** The point in unscaled sheet coordinates. */
  contentX: number;
  contentY: number;
  scrollX: number;
  scrollY: number;
}

/** A live pan gesture (middle button or Space + left button). The scroll
 * target is absolute (drag delta from the press), so coalesced pointer moves
 * can never lose part of the gesture. */
interface PanState {
  pointerId: number;
  startX: number;
  startY: number;
  scrollX: number;
  scrollY: number;
}

// Break/keep rules must go through the Paged.js polisher (it derives the
// data-break-* attributes from CSS); visual chrome lives in the bundle CSS.
const BREAK_HINT_CSS = `
.rs-break-before-page { break-before: page; }
.rs-break-before-avoid { break-before: avoid; }
.rs-break-after-page { break-after: page; }
.rs-break-after-avoid { break-after: avoid; }
.rs-keep { break-inside: avoid; }
`;

// Positioned documents never go through Paged.js (docs/FORMAT.md): the runtime
// is their paginator and the canvas mirrors it, so the sheets CSS lives here.
// The bottom margin leaves room for the precision layer's horizontal rulers
// (18 px strips — keep in sync with precision.ts).
const POSITIONED_CSS = `
.rs-page { position: relative; overflow: hidden; margin: 0 auto 26px; background: #fff; box-shadow: 0 1px 4px rgba(0,0,0,.25); }
.rs-abs { position: absolute; box-sizing: border-box; margin: 0; cursor: move; }
.rs-abs.rs-text { white-space: pre-wrap; overflow: hidden; }
.rs-abs.rs-repeat-row { outline: 1px dashed rgba(0,120,215,.25); }
.rs-abs.rs-conditional { outline: 1px dashed rgba(160,80,220,.35); }
`;

// Flow body page tokens (docs/FORMAT.md §Page tokens, D014 / WP14): the
// stateless `@rpt-studio/runtime` handler resolves `{page}`/`{pages}` against
// the chunker's page cursor after rendering. The Previewer setting scopes it
// per render (`pageTokens: false` in the design view — the template literal is
// the WYSIWYG of the intent); no registry churn, so overlapping chunks never
// leak the substitution across modes.
registerHandlers(PageTokensHandler);

// Depth-first block order (selection navigation, §9) + parent map.
interface FlatEntry {
  id: string;
  parentId: string | null;
  container: boolean;
}

function flatten(ir: ProjectIR): FlatEntry[] {
  const out: FlatEntry[] = [];
  const walk = (node: IrNode, parentId: string | null): void => {
    const container = isContainerNode(node);
    out.push({ id: node.id, parentId, container });
    if (container) {
      for (const child of node.children ?? []) {
        walk(child, node.id);
      }
    }
  };
  for (const child of ir.document.kind === "section" ? ir.document.children ?? [] : [ir.document]) {
    walk(child, ROOT_NODE_ID);
  }
  return out;
}

// ── selection overlay ─────────────────────────────────────────────────────────

// All interaction queries are scoped to the chunked sheets — the hidden source
// container carries the same attributes and must never be painted or hit.
const SHEET_SCOPE = ".rs-sheets";

function clearSelectionMarkers(): void {
  document.querySelectorAll(`${SHEET_SCOPE} .rs-selected`).forEach((el) => el.classList.remove("rs-selected"));
  document
    .querySelectorAll(`${SHEET_SCOPE} .rs-block-badge, ${SHEET_SCOPE} .rs-image-pick`)
    .forEach((el) => el.remove());
}

function paintSelection(
  id: string | null,
  onPickImage?: (id: string) => void
): void {
  clearSelectionMarkers();
  if (!id) {
    return;
  }
  document.querySelectorAll(`${SHEET_SCOPE} [data-rs-id="${cssEscape(id)}"]`).forEach((el) => {
    el.classList.add("rs-selected");
    // D020 / WP33: an empty Image block offers the picker in place (the box
    // is a state, not a dead end). The button stops the pointer gesture so
    // clicking it never re-selects or drags.
    if (el.classList.contains("rs-image--empty") && onPickImage) {
      const pick = document.createElement("button");
      pick.type = "button";
      pick.className = "rs-image-pick";
      pick.textContent = t("chooseImage");
      pick.addEventListener("pointerdown", (event) => event.stopPropagation());
      pick.addEventListener("click", (event) => {
        event.preventDefault();
        event.stopPropagation();
        onPickImage(id);
      });
      el.appendChild(pick);
      return;
    }
    const badge = document.createElement("span");
    badge.className = "rs-block-badge";
    badge.textContent = el.getAttribute("data-rs-kind") ?? "block";
    el.appendChild(badge);
  });
}

// Validation markers (D017 / WP30): a dashed outline plus a corner dot on every
// chunked instance of a block with a finding. Purely presentational — the
// Problems view owns the text.
function clearIssueMarkers(): void {
  document
    .querySelectorAll(`${SHEET_SCOPE} .rs-issue-error, ${SHEET_SCOPE} .rs-issue-warning`)
    .forEach((el) => {
      el.classList.remove("rs-issue-error", "rs-issue-warning");
      // Restore the renderer's original tooltip (e.g. the design-view binding
      // path); an element without one keeps no title.
      if (el.hasAttribute("data-rs-title")) {
        el.setAttribute("title", el.getAttribute("data-rs-title") ?? "");
        el.removeAttribute("data-rs-title");
      } else {
        el.removeAttribute("title");
      }
    });
}

function paintIssues(items: CanvasProblem[] | undefined): void {
  clearIssueMarkers();
  for (const item of items ?? []) {
    if (!item.nodeId) {
      continue;
    }
    document.querySelectorAll(`${SHEET_SCOPE} [data-rs-id="${cssEscape(item.nodeId)}"]`).forEach((el) => {
      if (!el.hasAttribute("data-rs-title")) {
        const original = el.getAttribute("title");
        if (original !== null) {
          el.setAttribute("data-rs-title", original);
        }
      }
      el.classList.add(item.severity === "error" ? "rs-issue-error" : "rs-issue-warning");
      el.setAttribute("title", item.message);
    });
  }
}

function firstInstance(id: string): Element | null {
  return document.querySelector(`${SHEET_SCOPE} [data-rs-id="${cssEscape(id)}"]`);
}

/** A short human name for the screen-reader selection announcement. */
function nodeLabel(node: IrNode | undefined, fallback: string): string {
  const label = typeof node?.label === "string" ? node.label.trim() : "";
  if (label) {
    return label;
  }
  if (node?.kind === "text") {
    const text = (node.text ?? "").replace(/\s+/g, " ").trim();
    if (text) {
      return text.length > 60 ? `${text.slice(0, 57)}…` : text;
    }
  }
  return fallback;
}

// ── Fields panel drops (D019 / DM3) ──────────────────────────────────────────

/** The drop-target highlight class (a dashed outline on the hovered block). */
const MODEL_DROP_CLASS = "rs-drop-target";
const DROP_FIELD_SIZE = { width: 40, height: 8 };
const DROP_REPEAT_SIZE = { width: 80, height: 24 };

function round3(value: number): number {
  return Math.round(value * 1000) / 1000;
}

function clampMm(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), Math.max(min, max));
}

/** The chunked sheet block under the pointer (never the hidden source tree). */
function dropTargetAt(clientX: number, clientY: number): HTMLElement | null {
  const element = document.elementFromPoint(clientX, clientY) as Element | null;
  const block = element?.closest("[data-rs-id]") as HTMLElement | null;
  return block && block.closest(SHEET_SCOPE) ? block : null;
}

/** The flow gap the pointer is over: before/after the hovered block. */
function flowSlotFor(
  target: HTMLElement | null,
  clientY: number
): { parentId: string | null; index: number | null } {
  if (!target) {
    return { parentId: null, index: null };
  }
  const rect = target.getBoundingClientRect();
  const after = clientY > rect.top + rect.height / 2;
  const parent = target.getAttribute("data-rs-parent");
  const parentId = !parent || parent === ROOT_NODE_ID ? null : parent;
  const slot = Number(target.getAttribute("data-rs-index") ?? "0");
  return {
    parentId,
    index: (Number.isFinite(slot) ? slot : 0) + (after ? 1 : 0),
  };
}

/** The positioned parent a drop lands in (the container under the pointer). */
function positionedParentFor(ir: ProjectIR, target: HTMLElement | null): string | null {
  if (!target) {
    return null;
  }
  const id = target.getAttribute("data-rs-id") ?? "";
  const kind = target.getAttribute("data-rs-kind");
  if (kind === "section" || kind === "repeat" || kind === "conditional") {
    return id;
  }
  return locateNode(ir, id)?.parentId ?? null;
}

/**
 * The frame of a positioned drop, in the parent content box (docs/FORMAT.md
 * §Positioned layout): the pointer is the box centre, clamped inside the
 * parent, at the 3-decimal mm quantum.
 */
function positionedDropFrame(
  ir: ProjectIR,
  clientX: number,
  clientY: number,
  parentId: string | null,
  size: { width: number; height: number }
): IrFrame | undefined {
  if (ir.layout !== "positioned") {
    return undefined;
  }
  const element = document.elementFromPoint(clientX, clientY) as Element | null;
  const pageEl = element?.closest(".rs-page") as HTMLElement | null;
  if (!pageEl) {
    return undefined;
  }
  const pageRect = pageEl.getBoundingClientRect();
  const content = pageContentSizeMm(ir.pageSetup);
  const margins = ir.pageSetup.margins;
  const pageWidth = content.width + margins.left + margins.right;
  const pageHeight = content.height + margins.top + margins.bottom;
  const scaleX = pageRect.width > 0 ? pageWidth / pageRect.width : 0;
  const scaleY = pageRect.height > 0 ? pageHeight / pageRect.height : 0;
  if (!(scaleX > 0) || !(scaleY > 0)) {
    return undefined;
  }
  const pointX = (clientX - pageRect.left) * scaleX;
  const pointY = (clientY - pageRect.top) * scaleY;
  let parentWidth = content.width;
  let parentHeight = content.height;
  let originX = pointX - margins.left;
  let originY = pointY - margins.top;
  if (parentId) {
    const parentEl = document.querySelector(
      `${SHEET_SCOPE} [data-rs-id="${cssEscape(parentId)}"]`
    ) as HTMLElement | null;
    const parentRect = parentEl?.getBoundingClientRect();
    const parentNode = findNode(ir, parentId);
    if (!parentRect || !parentNode?.frame) {
      return undefined;
    }
    const padding = parentNode.styleHints?.padding;
    const padLeft = padding?.left ?? 0;
    const padTop = padding?.top ?? 0;
    parentWidth = Math.max(
      0,
      parentNode.frame.width - padLeft - (padding?.right ?? 0)
    );
    parentHeight = Math.max(
      0,
      parentNode.frame.height - padTop - (padding?.bottom ?? 0)
    );
    originX = (clientX - parentRect.left) * scaleX - padLeft;
    originY = (clientY - parentRect.top) * scaleY - padTop;
  }
  const width = Math.min(size.width, parentWidth);
  const height = Math.min(size.height, parentHeight);
  return {
    x: round3(clampMm(originX - width / 2, 0, parentWidth - width)),
    y: round3(clampMm(originY - height / 2, 0, parentHeight - height)),
    width: round3(width),
    height: round3(height),
  };
}

// ── app ───────────────────────────────────────────────────────────────────────

function App() {
  const [ir, setIr] = useState<ProjectIR | undefined>(undefined);
  const [mode, setMode] = useState<"design" | "data">("design");
  const [sample, setSample] = useState<unknown>(undefined);
  // Bumps when the expression engine registers (re-render in data mode).
  const [exprTick, setTick] = useState(0);
  const [selection, setSelection] = useState<string | null>(null);
  // D017 / WP31: polite screen-reader announcements for canvas selection.
  const [announcement, setAnnouncement] = useState("");
  const [pageCount, setPageCount] = useState(0);
  const [currentPage, setCurrentPage] = useState(1);
  const [chunking, setChunking] = useState(false);
  const [chunkError, setChunkError] = useState<string | null>(null);
  const [precision, setPrecision] = useState<PrecisionConfig | undefined>(undefined);
  const precisionRef = useRef<PrecisionConfig | undefined>(undefined);
  // DM3: the declared data model (Fields panel) and its open state. The panel
  // starts closed and opens only on a user toggle (never automatically).
  const [model, setModel] = useState<ModelSourceTree[]>([]);
  const [fieldsOpen, setFieldsOpen] = useState(false);
  const dragPayloadRef = useRef<ModelDragPayload | undefined>(undefined);
  const dropTargetRef = useRef<HTMLElement | null>(null);
  // Zoom (D017 / WP26c2): presentation only. `sheetSize` is the UNSCALED
  // layout size of the sheets (offsetWidth/Height) — the wrapper is sized to
  // `sheetSize * zoom` so the page keeps the right scroll height.
  const [zoom, setZoomState] = useState(1);
  const [sheetSize, setSheetSize] = useState({ width: 0, height: 0 });
  const zoomRef = useRef(1);
  // "fit" re-fits on window resize; "manual" is the user's own zoom level.
  const zoomModeRef = useRef<"manual" | "fit">("manual");
  // The first-load fit decision is taken once per canvas (never after a manual
  // zoom), per U4.
  const autoFitDone = useRef(false);
  const zoomAnchorRef = useRef<ZoomAnchor | null>(null);
  // The canvas-native precision layer (rulers/guides/cursor) attaches to the
  // `.rs-sheets` container and is rebuilt after every chunk.
  const layerRef = useRef<CanvasPrecisionLayer | undefined>(undefined);
  // Pointer interactions (positioned drag + block menu) over the same sheets.
  const interactionsRef = useRef<CanvasInteractions | undefined>(undefined);
  // Contextual insertion affordance (WP25): hover a gap → `+` → host QuickPick.
  const insertionRef = useRef<CanvasInsertionBars | undefined>(undefined);
  // Inline text editing (WP26a): double-click a plain Text block → type on the
  // page; blur commits one op, Escape posts nothing.
  const inlineTextRef = useRef<CanvasInlineText | undefined>(undefined);

  const pagesRef = useRef<HTMLDivElement | null>(null);
  // Zoom wrapper: sized to the scaled sheets; the transform lives on the
  // sheets themselves so every measured overlay inside stays unscaled px.
  const zoomWrapRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLDivElement | null>(null);
  // Pan (middle button / Space + left): viewport scroll, never an IR op.
  const panRef = useRef<PanState | null>(null);
  const spaceHeld = useRef(false);
  // A pan release must not turn into a selection click.
  const suppressClick = useRef(false);
  // The chunker source must stay DETACHED from the live document (Paged.js
  // rebuilds the source tree while chunking — an attached source gets torn apart,
  // scattering one block per sheet). Same pattern as the preview tab.
  const sourceRef = useRef<HTMLDivElement | null>(null);
  if (sourceRef.current === null) {
    sourceRef.current = document.createElement("div");
  }
  const irRef = useRef<ProjectIR | undefined>(undefined);
  const modeRef = useRef<"design" | "data">("design");
  const sampleRef = useRef<unknown>(undefined);
  const assetsRef = useRef<Record<string, string>>({});
  const selectionRef = useRef<string | null>(null);
  const chunkTimer = useRef<number | undefined>(undefined);
  const pendingEdit = useRef(false);
  const pendingEditTimer = useRef<number | undefined>(undefined);
  const needImmediate = useRef(false);
  const chunkSeq = useRef(0);
  const pendingScrollId = useRef<string | null>(null);
  const problemsRef = useRef<CanvasProblem[] | undefined>(undefined);

  const post = useCallback((message: CanvasMessage) => {
    vscode.postMessage(message);
  }, []);

  const layer = useCallback((): CanvasPrecisionLayer | undefined => {
    const el = pagesRef.current;
    if (!el) {
      return undefined;
    }
    if (!layerRef.current) {
      layerRef.current = new CanvasPrecisionLayer(el);
    }
    return layerRef.current;
  }, []);

  const select = useCallback(
    (id: string | null, announce = true) => {
      selectionRef.current = id;
      setSelection(id);
      paintSelection(id, (nodeId) => post({ type: "pickImage", id: nodeId }));
      layer()?.setSelection(id);
      // The resize grips follow the selection (positioned documents only).
      interactionsRef.current?.refreshHandles();
      // D017 / WP31: a polite live region says what is selected, with its kind,
      // label and page. Screen readers never rely on the visual outline.
      if (id) {
        const currentIr = irRef.current;
        const node = currentIr ? findNode(currentIr, id) : undefined;
        // Flow documents chunk into `.pagedjs_page`; positioned documents use
        // `.rs-page`. The announcement covers both.
        const pages = document.querySelectorAll(".pagedjs_page, .rs-page");
        const pageElement = firstInstance(id)?.closest(".pagedjs_page, .rs-page");
        const page = pageElement ? Array.from(pages).indexOf(pageElement) + 1 : 1;
        setAnnouncement(
          t("selectionAnnouncement", {
            kind: kindName(node?.kind),
            label: nodeLabel(node, id),
            page: Math.max(1, page),
            pages: Math.max(1, pages.length),
          })
        );
      } else {
        setAnnouncement(t("selectionCleared"));
      }
      if (announce) {
        post({ type: "selectionChanged", id });
      }
    },
    [post, layer]
  );

  // ── zoom (D017 / WP26c2, U4) ─────────────────────────────────────────────
  // Presentation only: the sheets carry `transform: scale(z)`. The module zoom
  // is set synchronously (before the transform lands) so any measurement taken
  // in the same task divides by the right factor. A zoom change never posts an
  // op and never touches the IR.
  const applyZoom = useCallback(
    (value: number, mode: "manual" | "fit", anchor?: { clientX: number; clientY: number }) => {
      const previous = zoomRef.current;
      const next = clampZoom(value);
      const sheetsEl = pagesRef.current;
      if (anchor && sheetsEl) {
        const rect = sheetsEl.getBoundingClientRect();
        zoomAnchorRef.current = {
          clientX: anchor.clientX,
          clientY: anchor.clientY,
          contentX: (anchor.clientX - rect.left) / previous,
          contentY: (anchor.clientY - rect.top) / previous,
          scrollX: window.scrollX,
          scrollY: window.scrollY,
        };
      }
      zoomModeRef.current = mode;
      setCanvasZoom(next);
      zoomRef.current = next;
      if (next === previous) {
        zoomAnchorRef.current = null; // no commit: nothing to re-anchor
        return;
      }
      setZoomState(next);
    },
    []
  );

  /** Fit-width: the viewport (minus the canvas gutters) divided by the page
   * width in unscaled px, clamped to the supported zoom range. */
  const fitZoomFor = useCallback((sheetWidth: number): number => {
    if (!(sheetWidth > 0)) {
      return 1;
    }
    return clampZoom((window.innerWidth - FIT_GUTTER_PX) / sheetWidth);
  }, []);

  const zoomBy = useCallback(
    (delta: number) => {
      applyZoom(Math.round((zoomRef.current + delta) * 100) / 100, "manual");
    },
    [applyZoom]
  );

  const zoomToFit = useCallback(() => {
    applyZoom(fitZoomFor(pagesRef.current?.offsetWidth ?? 0), "fit");
  }, [applyZoom, fitZoomFor]);

  /**
   * Re-reads the sheets' UNSCALED layout size (the measured box divided by the
   * zoom) and drives the wrapper sizing. The first measurement decides the
   * initial zoom (U4): a page wider than the viewport opens fitted, otherwise
   * 1 — and a manual zoom is never overridden later.
   */
  const measureSheetSize = useCallback(() => {
    const el = pagesRef.current;
    if (!el) {
      return;
    }
    // The measured box is scaled by the live transform; dividing by the zoom
    // gives the exact unscaled layout size (offsetWidth would round it).
    const rect = el.getBoundingClientRect();
    const z = canvasZoom();
    const width = rect.width / z;
    const height = rect.height / z;
    if (width < 1 || height < 1) {
      return;
    }
    setSheetSize((prev) => (prev.width === width && prev.height === height ? prev : { width, height }));
    if (!autoFitDone.current) {
      autoFitDone.current = true;
      if (width > window.innerWidth - FIT_GUTTER_PX) {
        applyZoom(fitZoomFor(width), "fit");
      }
      return;
    }
    if (zoomModeRef.current === "fit" && Math.abs(fitZoomFor(width) - zoomRef.current) > 0.001) {
      applyZoom(fitZoomFor(width), "fit"); // a different page size while fitted
    }
  }, [applyZoom, fitZoomFor]);

  // The transform is already in the DOM when a layout effect runs: re-anchor
  // the pointer (Ctrl+wheel), then rebuild the precision layer at the new
  // scale and re-place the handles. The fixed insertion bar is stale.
  useLayoutEffect(() => {
    setCanvasZoom(zoom);
    zoomRef.current = zoom;
    const anchor = zoomAnchorRef.current;
    zoomAnchorRef.current = null;
    const sheetsEl = pagesRef.current;
    if (anchor && sheetsEl && zoomWrapRef.current) {
      // The sheets' box origin is the transform origin: keep the page point
      // that was under the pointer under it by scrolling the difference.
      const rect = sheetsEl.getBoundingClientRect();
      window.scrollTo({
        left: anchor.scrollX + (rect.left + anchor.contentX * zoom) - anchor.clientX,
        top: anchor.scrollY + (rect.top + anchor.contentY * zoom) - anchor.clientY,
      });
    }
    layer()?.refresh(precisionRef.current, irRef.current?.pageSetup, selectionRef.current);
    interactionsRef.current?.refreshHandles();
    insertionRef.current?.hide();
  }, [zoom, layer]);

  // A viewport resize re-fits only in fit mode (U4): a manual zoom is the
  // user's and is never overridden.
  useEffect(() => {
    const onResize = () => {
      const width = pagesRef.current?.offsetWidth ?? 0;
      if (zoomModeRef.current !== "fit" || width < 1) {
        return;
      }
      applyZoom(fitZoomFor(width), "fit");
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [applyZoom, fitZoomFor]);

  // The canvas element only exists once an IR has arrived (before that the
  // component renders the loading placeholder), so the viewport listeners below
  // must re-attach when that flips.
  const canvasReady = ir !== undefined;

  // Ends a pan without posting anything. Returns true when a pan was active.
  const endPan = useCallback((): boolean => {
    const pan = panRef.current;
    if (!pan) {
      return false;
    }
    panRef.current = null;
    document.body.classList.remove("rs-panning");
    // The release is not a selection click (the click follows the pointerup
    // within the same task; the window covers engines that defer it).
    suppressClick.current = true;
    window.setTimeout(() => {
      suppressClick.current = false;
    }, 150);
    const el = canvasRef.current;
    if (el) {
      try {
        el.releasePointerCapture(pan.pointerId);
      } catch {
        /* never captured */
      }
    }
    return true;
  }, []);

  // Ctrl+wheel zoom (pointer-centred) and pan (middle button / Space + left).
  // Both are viewport chrome: they live on `.rs-canvas`, outside the transform.
  // `canvasReady` re-runs the effect once the canvas replaces the loading
  // placeholder (the refs are null on the first render).
  useEffect(() => {
    const el = canvasRef.current;
    if (!el) {
      return;
    }
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey && !event.metaKey) {
        return; // a plain wheel keeps scrolling the page
      }
      event.preventDefault();
      if (event.deltaY === 0) {
        return;
      }
      const next = Math.round((zoomRef.current + (event.deltaY < 0 ? ZOOM_STEP : -ZOOM_STEP)) * 100) / 100;
      applyZoom(next, "manual", { clientX: event.clientX, clientY: event.clientY });
    };
    // Middle-click autoscroll/paste never belongs on the canvas.
    const onMouseDown = (event: MouseEvent) => {
      if (event.button === 1) {
        event.preventDefault();
      }
    };
    const onPointerDown = (event: PointerEvent) => {
      if (panRef.current) {
        return;
      }
      const target = event.target as Element | null;
      if (target && typeof target.closest === "function" && target.closest(".rs-zoom-chip")) {
        return; // the chip owns its presses
      }
      const middle = event.button === 1;
      const spaceLeft = event.button === 0 && spaceHeld.current;
      if (!middle && !spaceLeft) {
        return;
      }
      // Capture phase: a pan never becomes a block drag (the sheets handlers
      // run in the bubble phase and never see this press).
      event.preventDefault();
      event.stopPropagation();
      panRef.current = {
        pointerId: event.pointerId,
        startX: event.clientX,
        startY: event.clientY,
        scrollX: window.scrollX,
        scrollY: window.scrollY,
      };
      document.body.classList.add("rs-panning");
      try {
        el.setPointerCapture(event.pointerId);
      } catch {
        /* older engines */
      }
    };
    const onPointerMove = (event: PointerEvent) => {
      const pan = panRef.current;
      if (!pan || event.pointerId !== pan.pointerId) {
        return;
      }
      window.scrollTo({
        left: pan.scrollX + (event.clientX - pan.startX),
        top: pan.scrollY + (event.clientY - pan.startY),
      });
    };
    const onPointerEnd = (event: PointerEvent) => {
      const pan = panRef.current;
      if (pan && event.pointerId === pan.pointerId) {
        endPan();
      }
    };
    const onClickCapture = (event: MouseEvent) => {
      if (!suppressClick.current) {
        return;
      }
      suppressClick.current = false;
      event.preventDefault();
      event.stopPropagation();
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("pointerdown", onPointerDown, true);
    el.addEventListener("pointermove", onPointerMove);
    el.addEventListener("pointerup", onPointerEnd);
    el.addEventListener("pointercancel", onPointerEnd);
    el.addEventListener("mousedown", onMouseDown);
    el.addEventListener("click", onClickCapture, true);
    return () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("pointerdown", onPointerDown, true);
      el.removeEventListener("pointermove", onPointerMove);
      el.removeEventListener("pointerup", onPointerEnd);
      el.removeEventListener("pointercancel", onPointerEnd);
      el.removeEventListener("mousedown", onMouseDown);
      el.removeEventListener("click", onClickCapture, true);
      panRef.current = null;
      document.body.classList.remove("rs-panning");
    };
  }, [applyZoom, endPan, canvasReady]);

  // Space is the pan modifier: held → the canvas is grab-ready and a left
  // press pans instead of dragging a block. Typing surfaces keep their space.
  useEffect(() => {
    const isTypingTarget = (target: EventTarget | null): boolean => {
      const el = target as HTMLElement | null;
      if (!el || !el.tagName) {
        return false;
      }
      if (el.isContentEditable) {
        return true;
      }
      if (el.closest?.(".rs-fields, .rs-fields-toggle")) {
        return true; // the Fields panel owns its keyboard (DM3)
      }
      const tag = el.tagName.toLowerCase();
      return tag === "input" || tag === "textarea" || tag === "select" || tag === "button";
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== " " || event.repeat || event.ctrlKey || event.metaKey || event.altKey) {
        return;
      }
      if (isTypingTarget(event.target)) {
        return;
      }
      spaceHeld.current = true;
      document.body.classList.add("rs-space-pan");
      event.preventDefault(); // Space must not scroll the page here
    };
    const release = () => {
      spaceHeld.current = false;
      document.body.classList.remove("rs-space-pan");
    };
    const onKeyUp = (event: KeyboardEvent) => {
      if (event.key === " ") {
        release();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", release);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", release);
      release();
    };
  }, []);

  // ── edits ─────────────────────────────────────────────────────────────────
  const edit = useCallback(
    (op: CanvasOp) => {
      pendingEdit.current = true;
      if (pendingEditTimer.current) {
        window.clearTimeout(pendingEditTimer.current);
      }
      pendingEditTimer.current = window.setTimeout(() => {
        pendingEdit.current = false;
      }, PENDING_EDIT_TIMEOUT_MS);
      post({ type: "edit", op });
    },
    [post]
  );

  // ── pointer interactions (positioned drag + block menu) ───────────────────
  // The menu items are built here (the IR and its ops live host-side as
  // canvas state): positioned blocks reorder for z-order/stacking, flow blocks
  // reorder in the document flow and carry the break/keep toggles.
  const menuFor = useCallback(
    (id: string): MenuItem[] => {
      const currentIr = irRef.current;
      if (!currentIr) {
        return [];
      }
      const positioned = currentIr.layout === "positioned";
      const items: MenuItem[] = [];
      const entry = flatten(currentIr).find((e) => e.id === id);
      if (entry) {
        const siblings = siblingsOf(currentIr, entry.parentId);
        const index = siblings.indexOf(id);
        if (index >= 0) {
          items.push({
            label: t(positioned ? "bringForward" : "moveUp"),
            disabled: index <= 0,
            run: () => edit({ op: "move", id, parentId: entry.parentId, index: index - 1 }),
          });
          items.push({
            label: t(positioned ? "sendBackward" : "moveDown"),
            disabled: index >= siblings.length - 1,
            run: () => edit({ op: "move", id, parentId: entry.parentId, index: index + 2 }),
          });
        }
      }
      items.push({ label: t("duplicate"), run: () => edit({ op: "duplicate", id }) });
      items.push({ label: t("delete"), run: () => edit({ op: "remove", id }) });
      if (!positioned) {
        const node = findNode(currentIr, id);
        const breakBefore = node?.styleHints?.breakBefore === "page";
        items.push({
          label: t(breakBefore ? "breakBeforeOff" : "breakBeforePage"),
          run: () =>
            edit({ op: "setProps", id, values: { breakBefore: breakBefore ? "auto" : "page" } }),
        });
        const keep = node?.styleHints?.keepWithNext === true;
        items.push({
          label: t(keep ? "keepWithNextOff" : "keepWithNextOn"),
          run: () => edit({ op: "setProps", id, values: { keepWithNext: !keep } }),
        });
      }
      return items;
    },
    [edit]
  );

  const interactions = useCallback((): CanvasInteractions | undefined => {
    const el = pagesRef.current;
    if (!el) {
      return undefined;
    }
    if (!interactionsRef.current) {
      interactionsRef.current = new CanvasInteractions(el, {
        ir: () => irRef.current,
        precision: () => precisionRef.current,
        layer: () => layer(),
        selection: () => selectionRef.current,
        select: (id) => select(id),
        edit,
        menuFor,
      });
    }
    return interactionsRef.current;
  }, [layer, select, edit, menuFor]);

  const insertion = useCallback((): CanvasInsertionBars | undefined => {
    const el = pagesRef.current;
    if (!el) {
      return undefined;
    }
    if (!insertionRef.current) {
      insertionRef.current = new CanvasInsertionBars(el, {
        ir: () => irRef.current,
        insert: (target: InsertTarget) => post({ type: "insertHere", ...target }),
      });
    }
    return insertionRef.current;
  }, [post]);

  const inlineText = useCallback((): CanvasInlineText | undefined => {
    const el = pagesRef.current;
    if (!el) {
      return undefined;
    }
    if (!inlineTextRef.current) {
      inlineTextRef.current = new CanvasInlineText(el, {
        ir: () => irRef.current,
        edit,
        // Editing owns the keyboard/pointer: the gap affordance would overlap
        // the text being typed (WP26a).
        onStart: () => insertion()?.hide(),
      });
    }
    return inlineTextRef.current;
  }, [edit, insertion]);

  // DM3: a Fields panel drop. Dropping a leaf on a data leaf rebinds it (the
  // alias-relative path inside a repeat); dropping a collection on the Repeat
  // it already backs rebinds the repeat. Everything else is one intent: the
  // gesture owns the slot (and the positioned frame), the host plans the
  // repeat chain and commits one edit.
  const handleModelDrop = useCallback(
    (event: DragEvent, payload: ModelDragPayload): void => {
      const currentIr = irRef.current;
      if (!currentIr) {
        return;
      }
      const target = dropTargetAt(event.clientX, event.clientY);
      const targetId = target?.getAttribute("data-rs-id") ?? undefined;
      const targetKind = target?.getAttribute("data-rs-kind") ?? undefined;
      const repeatEl = target?.closest('[data-rs-kind="repeat"]') as HTMLElement | null;
      const repeatId = repeatEl?.getAttribute("data-rs-id") ?? undefined;
      if (
        targetId &&
        payload.kind === "field" &&
        (targetKind === "field" || targetKind === "checkbox" || targetKind === "barcode")
      ) {
        const relative = repeatId
          ? relativePathInRepeat(currentIr, repeatId, payload.path)
          : undefined;
        edit({
          op: "setProps",
          id: targetId,
          values: { fieldPath: relative ?? payload.path },
        });
        return;
      }
      if (targetId && targetKind === "repeat" && payload.kind === "collection") {
        const scope = repeatModel(currentIr, targetId);
        if (scope?.modelPath === payload.path) {
          edit({
            op: "setProps",
            id: targetId,
            values: {
              collectionPath: payload.path,
              alias: scope.alias || defaultAlias(payload.path),
            },
          });
          return;
        }
      }
      let parentId: string | null;
      let index: number | null;
      if (repeatId) {
        // Inside a repeat, at its end: the host derives the alias-relative path.
        parentId = repeatId;
        index = null;
      } else if (currentIr.layout === "positioned") {
        parentId = positionedParentFor(currentIr, target);
        index = null;
      } else if (
        targetId &&
        target &&
        (targetKind === "section" || targetKind === "conditional")
      ) {
        // A flow container's middle band drops inside (at its end); its edges
        // keep the before/after gap behaviour.
        const rect = target.getBoundingClientRect();
        const ratio = (event.clientY - rect.top) / Math.max(1, rect.height);
        if (ratio > 0.25 && ratio < 0.75) {
          parentId = targetId;
          index = null;
        } else {
          ({ parentId, index } = flowSlotFor(target, event.clientY));
        }
      } else {
        ({ parentId, index } = flowSlotFor(target, event.clientY));
      }
      const plan = planModelInsertion(currentIr, payload.path, payload.kind, {
        slot: { parentId, index },
      });
      const firstIsRepeat = plan.ok
        ? plan.plan.repeats.length > 0
        : payload.kind === "collection";
      const frame = positionedDropFrame(
        currentIr,
        event.clientX,
        event.clientY,
        parentId,
        firstIsRepeat ? DROP_REPEAT_SIZE : DROP_FIELD_SIZE
      );
      post({
        type: "insertModelAt",
        kind: payload.kind,
        path: payload.path,
        parentId,
        index,
        frame,
      });
    },
    [edit, post]
  );

  const handleModelDropRef = useRef<
    ((event: DragEvent, payload: ModelDragPayload) => void) | undefined
  >(undefined);
  useEffect(() => {
    handleModelDropRef.current = handleModelDrop;
  }, [handleModelDrop]);

  // Drop surface: the chunked sheets container survives re-chunks, so the
  // listeners attach once per canvas. Only our MIME is accepted.
  useEffect(() => {
    const el = pagesRef.current;
    if (!el) {
      return;
    }
    const clear = (): void => {
      dropTargetRef.current?.classList.remove(MODEL_DROP_CLASS);
      dropTargetRef.current = null;
    };
    const onDragOver = (event: DragEvent): void => {
      const types = Array.from(event.dataTransfer?.types ?? []);
      if (!dragPayloadRef.current && !types.includes(MODEL_MIME)) {
        return;
      }
      event.preventDefault();
      if (event.dataTransfer) {
        event.dataTransfer.dropEffect = "copy";
      }
      const target = dropTargetAt(event.clientX, event.clientY);
      if (dropTargetRef.current !== target) {
        dropTargetRef.current?.classList.remove(MODEL_DROP_CLASS);
        target?.classList.add(MODEL_DROP_CLASS);
        dropTargetRef.current = target;
      }
    };
    const onDragLeave = (event: DragEvent): void => {
      const related = event.relatedTarget as Node | null;
      if (related && el.contains(related)) {
        return;
      }
      clear();
    };
    const onDrop = (event: DragEvent): void => {
      const payload =
        dragPayloadRef.current ??
        parseModelDragPayload(event.dataTransfer?.getData(MODEL_MIME) ?? "");
      if (!payload) {
        return;
      }
      event.preventDefault();
      clear();
      dragPayloadRef.current = undefined;
      handleModelDropRef.current?.(event, payload);
    };
    el.addEventListener("dragover", onDragOver);
    el.addEventListener("dragleave", onDragLeave);
    el.addEventListener("drop", onDrop);
    return () => {
      el.removeEventListener("dragover", onDragOver);
      el.removeEventListener("dragleave", onDragLeave);
      el.removeEventListener("drop", onDrop);
      clear();
    };
  }, [canvasReady]);

  // ── chunking ──────────────────────────────────────────────────────────────
  const revealSelection = useCallback(() => {
    const id = selectionRef.current;
    if (!id) {
      return;
    }
    const el = firstInstance(id);
    if (el) {
      const page = el.closest(".pagedjs_page");
      const pages = Array.from(document.querySelectorAll(".pagedjs_page"));
      const pageIndex = pages.indexOf(page as Element);
      if (pageIndex >= 0) {
        setCurrentPage(pageIndex + 1);
      }
    }
  }, []);

  const chunk = useCallback(async () => {
    const currentIr = irRef.current;
    const pagesEl = pagesRef.current;
    const sourceEl = sourceRef.current;
    if (!currentIr || !pagesEl || !sourceEl) {
      return;
    }
    const scrollY = window.scrollY;
    // A failure (renderer or chunker) must never be silent: surface it in the
    // canvas and to the host; the sheets keep the last good chunk (WP24).
    const fail = (err: unknown): void => {
      const message = err instanceof Error ? `${err.name}: ${err.message}` : String(err);
      setChunkError(message);
      setChunking(false);
      (globalThis as { __lastChunkError?: string }).__lastChunkError =
        err instanceof Error ? (err.stack ?? err.message) : String(err);
      console.error("rpt-studio canvas: chunk failed", message);
      post({ type: "command", command: "rpt-studio.chunkError", detail: message });
    };
    // Positioned documents bypass Paged.js entirely: the runtime paginator's
    // placements render directly (docs/FORMAT.md §Positioned layout).
    if (currentIr.layout === "positioned") {
      try {
        pagesEl.innerHTML = renderPositionedToHtml(currentIr, {
          mode: modeRef.current,
          sample: sampleRef.current,
          assets: assetsRef.current,
        });
        const styleId = "rs-positioned-css";
        let style = document.getElementById(styleId) as HTMLStyleElement | null;
        if (!style) {
          style = document.createElement("style");
          style.id = styleId;
          document.head.appendChild(style);
        }
        style.textContent = `${pageSetupCss(currentIr.pageSetup)}\n${POSITIONED_CSS}`;
        const seq = ++chunkSeq.current;
        setChunking(false);
        setChunkError(null);
        if (seq === chunkSeq.current) {
          const pages = pagesEl.querySelectorAll(".rs-page").length;
          setPageCount(pages);
          window.scrollTo({ top: scrollY });
          paintSelection(selectionRef.current, (nodeId) =>
            post({ type: "pickImage", id: nodeId })
          );
          paintIssues(problemsRef.current);
          revealSelection();
          layer()?.refresh(precisionRef.current, currentIr.pageSetup, selectionRef.current);
          interactions();
          interactionsRef.current?.refreshHandles();
          inlineText();
          insertion()?.hide(); // stale gap geometry after a re-chunk
          measureSheetSize();
          const scrollId = pendingScrollId.current;
          if (scrollId) {
            pendingScrollId.current = null;
            firstInstance(scrollId)?.scrollIntoView({ block: "center", behavior: "auto" });
          }
        }
      } catch (err) {
        fail(err);
      }
      return;
    }
    setChunking(true);
    setChunkError(null);
    const seq = ++chunkSeq.current;
    try {
      // The renderer is inside the try too: an invalid IR must reach the host
      // as a chunk failure, not an uncaught page error.
      sourceEl.innerHTML = renderIrToHtml(currentIr, {
        mode: modeRef.current,
        sample: sampleRef.current,
        assets: assetsRef.current,
      });
      // Each Previewer owns a fresh .pagedjs_pages area appended to the target —
      // clear it first or every re-chunk stacks duplicate sheets.
      pagesEl.innerHTML = "";
      // Data view resolves the body page tokens (WP14); the design view keeps
      // the template literal — the handler reads the Previewer's setting.
      const previewer = new Previewer({ pageTokens: modeRef.current === "data" });
      await previewer.preview(sourceEl, [{ cssText: `${pageSetupCss(currentIr.pageSetup)}\n${BREAK_HINT_CSS}` }], pagesEl);
      if (seq !== chunkSeq.current) {
        return; // a newer chunk superseded this one — it owns the post-work
      }
      const pages = pagesEl.querySelectorAll(".pagedjs_page").length;
      setPageCount(pages);
      window.scrollTo({ top: scrollY });
      paintSelection(selectionRef.current, (nodeId) =>
        post({ type: "pickImage", id: nodeId })
      );
      paintIssues(problemsRef.current);
      revealSelection();
      layer()?.refresh(precisionRef.current, currentIr.pageSetup, selectionRef.current);
      interactions();
      interactionsRef.current?.refreshHandles();
      inlineText();
      insertion()?.hide(); // stale gap geometry after a re-chunk
      measureSheetSize();
      // Follow the block the host just inserted/revealed — otherwise on multi-sheet
      // documents it lands off-screen and reads as "disappeared".
      const scrollId = pendingScrollId.current;
      if (scrollId) {
        pendingScrollId.current = null;
        firstInstance(scrollId)?.scrollIntoView({ block: "center", behavior: "auto" });
      }
    } catch (err) {
      fail(err);
    } finally {
      setChunking(false);
    }
  }, [revealSelection, layer, interactions, insertion, inlineText, measureSheetSize, post]);

  const scheduleChunk = useCallback(() => {
    if (chunkTimer.current) {
      window.clearTimeout(chunkTimer.current);
    }
    chunkTimer.current = window.setTimeout(() => void chunk(), RECHUNK_DEBOUNCE_MS);
  }, [chunk]);

  // ── host protocol ─────────────────────────────────────────────────────────
  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      const msg = event.data as HostMessage;
      switch (msg.type) {
        case "load":
          if (msg.locale) {
            setDesignerLocale(msg.locale);
            document.documentElement.lang = msg.locale;
          }
          if (msg.ir) {
            irRef.current = msg.ir;
            setIr(msg.ir);
            setModel(msg.model ?? modelSources(msg.ir));
            if (msg.mode) {
              modeRef.current = msg.mode;
              setMode(msg.mode);
            }
            if ("sample" in msg) {
              sampleRef.current = msg.sample;
              setSample(msg.sample);
            }
            if (msg.assets) {
              assetsRef.current = msg.assets;
            }
            const problems = msg.problems ?? msg.items;
            if (problems) {
              problemsRef.current = problems;
            }
            if (msg.precision) {
              precisionRef.current = msg.precision as PrecisionConfig;
              setPrecision(msg.precision as PrecisionConfig);
            }
            needImmediate.current = true; // chunk runs post-commit (refs attached)
          }
          // The expression engine loads asynchronously (D014 / WP5); once the
          // evaluator is registered the canvas re-renders in data mode.
          ensureExprEvaluator(msg.wasmUri).then(() => {
            if (exprEvaluatorReady()) {
              needImmediate.current = true;
              setTick((t) => t + 1);
            }
          });
          break;
        case "ir":
          if (msg.ir) {
            pendingEdit.current = false;
            irRef.current = msg.ir;
            setIr(msg.ir);
            // The model tree is a projection of the IR: keep the Fields panel
            // in step even when the host sends only the document.
            setModel(modelSources(msg.ir));
            if ("sample" in msg) {
              sampleRef.current = msg.sample;
              setSample(msg.sample);
            }
          }
          break;
        case "model":
          setModel(msg.model ?? []);
          break;
        case "mode":
          if (msg.mode) {
            modeRef.current = msg.mode;
            setMode(msg.mode);
          }
          if ("sample" in msg) {
            sampleRef.current = msg.sample;
            setSample(msg.sample);
          }
          needImmediate.current = true;
          break;
        case "precision":
          if (msg.precision) {
            precisionRef.current = msg.precision as PrecisionConfig;
            setPrecision(msg.precision as PrecisionConfig);
            layer()?.refresh(precisionRef.current, irRef.current?.pageSetup, selectionRef.current);
          }
          break;
        case "problems": {
          const problems = msg.problems ?? msg.items;
          problemsRef.current = problems;
          paintIssues(problems);
          break;
        }
        case "assets":
          // D020 / WP33: the reportset asset map changed (add/remove); the
          // canvas re-renders so a just-picked image appears immediately.
          if (msg.assets) {
            assetsRef.current = msg.assets;
            needImmediate.current = true;
            setTick((t) => t + 1);
          }
          break;
        case "reveal":
        case "selectBlock":
          if (msg.id) {
            pendingScrollId.current = msg.id; // follow after the next chunk settles
            select(msg.id);
            firstInstance(msg.id)?.scrollIntoView({ block: "center", behavior: "auto" });
            revealSelection();
          }
          break;
      }
    };
    window.addEventListener("message", onMessage);
    post({ type: "ready" });
    return () => window.removeEventListener("message", onMessage);
  }, [post, select, revealSelection, layer]);

  // Chunk post-commit: the refs attach with the render that reflects the new
  // state, so scheduling from an effect (not from the message handler) is what
  // makes the first chunk actually run.
  useEffect(() => {
    if (!ir) {
      return;
    }
    const immediate = needImmediate.current;
    needImmediate.current = false;
    if (immediate) {
      void chunk();
    } else {
      scheduleChunk();
    }
  }, [ir, mode, sample, exprTick, chunk, scheduleChunk]);

  useEffect(
    () => () => {
      if (chunkTimer.current) {
        window.clearTimeout(chunkTimer.current);
      }
      if (pendingEditTimer.current) {
        window.clearTimeout(pendingEditTimer.current);
      }
      interactionsRef.current?.dispose();
      interactionsRef.current = undefined;
      insertionRef.current?.dispose();
      insertionRef.current = undefined;
      inlineTextRef.current?.dispose();
      inlineTextRef.current = undefined;
      layerRef.current?.dispose();
      layerRef.current = undefined;
    },
    []
  );

  // ── click selection (delegated; the sheet margin deselects) ───────────────
  useEffect(() => {
    const onClick = (event: MouseEvent) => {
      // The Fields panel owns its own presses: a click there never deselects
      // the canvas block (the panel is chrome, not the page).
      if ((event.target as Element | null)?.closest?.(".rs-fields, .rs-fields-toggle")) {
        return;
      }
      const target = (event.target as HTMLElement | null)?.closest?.("[data-rs-id]");
      const id = target?.getAttribute("data-rs-id") ?? null;
      if (id !== selectionRef.current) {
        select(id);
      }
      // D017 / WP31: clicking the page moves keyboard focus to the canvas, so
      // the arrow-key/context-menu path continues without a mouse. Chrome
      // controls (zoom chip, buttons, inputs) keep their own focus.
      const clicked = event.target as HTMLElement | null;
      const canvas = canvasRef.current;
      if (
        canvas?.contains(clicked) &&
        !clicked?.closest("button, input, select, textarea, a, [contenteditable='true']")
      ) {
        canvas.focus({ preventScroll: true });
      }
    };
    document.body.addEventListener("click", onClick);
    return () => document.body.removeEventListener("click", onClick);
  }, [select]);

  // ── keyboard map (§9) ─────────────────────────────────────────────────────
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      // Inline text editing (WP26a) and the Fields panel search (DM3) own the
      // keyboard: every canvas shortcut — including Ctrl+S and Ctrl+Z — yields
      // to the native editor. Commit with blur/Tab, then save.
      const target = event.target as HTMLElement | null;
      if (target?.isContentEditable) {
        return;
      }
      const tag = target?.tagName?.toLowerCase();
      if (tag === "input" || tag === "textarea" || tag === "select" || tag === "button") {
        return;
      }
      // The Fields panel owns its tree keyboard (arrows/Home/End/Enter).
      if (target?.closest?.(".rs-fields, .rs-fields-toggle")) {
        return;
      }
      const mod = event.ctrlKey || event.metaKey;
      const currentIr = irRef.current;
      if (!currentIr) {
        return;
      }

      // Keyboard context menu (D017 / WP31): ContextMenu / Shift+F10 opens the
      // block menu on the current selection; arrows/Home/End/Enter/Escape are
      // handled inside the menu itself.
      if (
        (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) &&
        selectionRef.current
      ) {
        if (interactionsRef.current?.openMenuForSelection()) {
          event.preventDefault();
          return;
        }
      }

      if (mod && event.key.toLowerCase() === "s") {
        event.preventDefault();
        post({ type: "save" });
        return;
      }
      if (mod && event.key.toLowerCase() === "z") {
        event.preventDefault();
        post({ type: "history", dir: event.shiftKey ? "redo" : "undo" });
        return;
      }
      if (mod && event.key.toLowerCase() === "d") {
        event.preventDefault();
        if (selectionRef.current) {
          edit({ op: "duplicate", id: selectionRef.current });
        }
        return;
      }
      if (mod && event.altKey && (event.key === "g" || event.key === "G")) {
        event.preventDefault();
        post({ type: "command", command: "rpt-studio.toggleGrid" });
        return;
      }
      if (mod && event.altKey && (event.key === "m" || event.key === "M")) {
        event.preventDefault();
        post({ type: "command", command: "rpt-studio.cycleUnit" });
        return;
      }
      // Zoom (D017 / WP26c2, U4): Ctrl+= / Ctrl+- step, Ctrl+0 fits the width.
      if (mod && (event.key === "=" || event.key === "+")) {
        event.preventDefault();
        zoomBy(ZOOM_STEP);
        return;
      }
      if (mod && (event.key === "-" || event.key === "_")) {
        event.preventDefault();
        zoomBy(-ZOOM_STEP);
        return;
      }
      if (mod && event.key === "0") {
        event.preventDefault();
        zoomToFit();
        return;
      }
      if (mod) {
        return;
      }

      if (event.key === "Escape") {
        event.preventDefault();
        if (endPan()) {
          return; // a pan consumed the Escape
        }
        if (interactions()?.handleEscape()) {
          return; // a drag/menu consumed the Escape
        }
        select(null);
        return;
      }
      if (event.key === "Delete" || event.key === "Backspace") {
        if (selectionRef.current) {
          event.preventDefault();
          edit({ op: "remove", id: selectionRef.current });
        }
        return;
      }
      if (event.key === "Enter" && selectionRef.current) {
        event.preventDefault();
        post({ type: "command", command: "rpt-studio.focusProps" });
        return;
      }
      if (event.key === "PageUp" || event.key === "PageDown") {
        event.preventDefault();
        const pages = Array.from(
          document.querySelectorAll(".pagedjs_page, .rs-page")
        );
        if (!pages.length) {
          return;
        }
        const next = event.key === "PageUp" ? Math.max(1, currentPage - 1) : Math.min(pages.length, currentPage + 1);
        pages[next - 1]?.scrollIntoView({ block: "start", behavior: "auto" });
        setCurrentPage(next);
        return;
      }

      const flat = flatten(currentIr);
      const index = flat.findIndex((e) => e.id === selectionRef.current);
      const arrow = event.key === "ArrowUp" || event.key === "ArrowDown" || event.key === "ArrowLeft" || event.key === "ArrowRight";
      if (!arrow) {
        return;
      }
      event.preventDefault();

      if (event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown") && selectionRef.current && index >= 0) {
        // Move ±1 slot (gap semantics) or jump first/last with Shift.
        const entry = flat[index];
        const siblings = siblingsOf(currentIr, entry.parentId);
        const pos = siblings.indexOf(entry.id);
        const len = siblings.length;
        const dir = event.key === "ArrowUp" ? -1 : 1;
        if (!event.shiftKey && ((dir < 0 && pos === 0) || (dir > 0 && pos === len - 1))) {
          return; // already at the edge
        }
        // Gap semantics: up lands in the gap before the previous sibling,
        // down in the gap after the next one; Shift jumps first/last.
        const gap = event.shiftKey ? (dir < 0 ? 0 : len) : dir < 0 ? pos - 1 : pos + 2;
        edit({ op: "move", id: entry.id, parentId: entry.parentId, index: gap });
        return;
      }
      if (event.altKey) {
        return; // Shift+Alt+←/→ is not mapped yet (d4 completes the map)
      }

      if (event.key === "ArrowRight") {
        const entry = flat[index];
        if (entry?.container) {
          const child = flat[index + 1];
          if (child && child.parentId === entry.id) {
            select(child.id);
          }
        }
        return;
      }
      if (event.key === "ArrowLeft") {
        const parentId = flat[index]?.parentId ?? null;
        if (parentId && parentId !== ROOT_NODE_ID) {
          select(parentId);
        } else {
          select(null);
        }
        return;
      }
      // ↑ / ↓ — previous / next block in IR order
      const nextIndex = event.key === "ArrowUp" ? index - 1 : index + 1;
      if (nextIndex >= 0 && nextIndex < flat.length) {
        select(flat[nextIndex].id);
        firstInstance(flat[nextIndex].id)?.scrollIntoView({ block: "nearest", behavior: "auto" });
      } else if (nextIndex < 0) {
        select(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [edit, post, select, currentPage, interactions, zoomBy, zoomToFit, endPan]);

  if (!ir) {
    return <div className="rs-loading">{t("loading")}</div>;
  }

  return (
    <div
      className="rs-canvas"
      ref={canvasRef}
      role="application"
      tabIndex={0}
      aria-label={t("canvas")}
      aria-describedby="rs-canvas-help"
    >
      <p id="rs-canvas-help" className="rs-sr-only">
        {t("canvasHelp")}
      </p>
      <div className="rs-sr-only" role="status" aria-live="polite" aria-atomic="true">
        {announcement}
      </div>
      <button
        type="button"
        className="rs-fields-toggle"
        aria-expanded={fieldsOpen}
        aria-label={t("fieldsToggle")}
        title={t("fieldsToggle")}
        onClick={(event) => {
          event.stopPropagation();
          setFieldsOpen((open) => !open);
        }}
      >
        {t("fieldsTitle")}
      </button>
      {fieldsOpen ? (
        <FieldsPanel
          sources={model}
          onInsertField={(path) => post({ type: "insertModel", kind: "field", path })}
          onInsertCollection={(path) =>
            post({ type: "insertModel", kind: "collection", path })
          }
          onDragPayload={(payload) => {
            dragPayloadRef.current = payload;
          }}
          onImport={() =>
            post({ type: "command", command: "rpt-studio.importDataModel" })
          }
        />
      ) : null}
      <div
        ref={zoomWrapRef}
        className="rs-zoom"
        style={{
          // Unscaled layout size × zoom + the ruler strip on every side (the
          // strip sits outside the sheet box but inside the wrapper, so the
          // rulers are never clipped and the page keeps the right scroll size).
          width: sheetSize.width > 0 ? sheetSize.width * zoom : undefined,
          height: sheetSize.height > 0 ? sheetSize.height * zoom : undefined,
          padding: ZOOM_PAD_PX * zoom,
        }}
      >
        <div
          ref={pagesRef}
          className="rs-sheets"
          style={{ transform: `scale(${zoom})`, transformOrigin: "top left" }}
        />
      </div>
      <div className="rs-zoom-chip" role="group" aria-label={t("zoomGroup")}>
        <button
          type="button"
          className="rs-zoom-btn"
          aria-label={t("zoomOut")}
          title={t("zoomOutTitle")}
          onClick={(event) => {
            event.stopPropagation();
            zoomBy(-ZOOM_STEP);
          }}
        >
          −
        </button>
        <span className="rs-zoom-label" aria-live="polite">
          {Math.round(zoom * 100)}%
        </span>
        <button
          type="button"
          className="rs-zoom-btn"
          aria-label={t("zoomIn")}
          title={t("zoomInTitle")}
          onClick={(event) => {
            event.stopPropagation();
            zoomBy(ZOOM_STEP);
          }}
        >
          +
        </button>
        <button
          type="button"
          className="rs-zoom-btn rs-zoom-fit"
          aria-label={t("zoomFit")}
          title={t("zoomFitTitle")}
          onClick={(event) => {
            event.stopPropagation();
            zoomToFit();
          }}
        >
          Fit
        </button>
      </div>
      <div className="rs-page-chip">
        {chunking ? `${t("chunking")} ` : ""}
        {Math.min(currentPage, Math.max(pageCount, 1))} / {Math.max(pageCount, 1)}
      </div>
      {chunkError ? (
        <div className="rs-chunk-error" role="alert">
          {t("chunkError", { detail: chunkError })}
        </div>
      ) : null}
      {selection ? null : <div className="rs-hint" aria-hidden="true">{t("hint")}</div>}
    </div>
  );
}

function siblingsOf(ir: ProjectIR, parentId: string | null): string[] {
  if (parentId === null || parentId === ROOT_NODE_ID) {
    return ir.document.kind === "section" ? (ir.document.children ?? []).map((n) => n.id) : [];
  }
  const find = (node: IrNode): string[] | undefined => {
    if (node.id === parentId) {
      return isContainerNode(node) ? node.children?.map((n) => n.id) : [];
    }
    if (isContainerNode(node)) {
      for (const child of node.children ?? []) {
        const found = find(child);
        if (found) {
          return found;
        }
      }
    }
    return undefined;
  };
  for (const child of ir.document.kind === "section" ? ir.document.children ?? [] : [ir.document]) {
    const found = find(child);
    if (found) {
      return found;
    }
  }
  return [];
}

const rootEl = document.getElementById("root");
if (rootEl) {
  createRoot(rootEl).render(<App />);
}