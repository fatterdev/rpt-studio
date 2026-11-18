// Canvas zoom factor (D017 / WP26c2, decision U4): ONE presentation-only scale
// shared by the render tree, the precision layer and the pointer interactions.
//
// The canvas renders real page sheets at 1:1 (96 dpi) and applies
// `transform: scale(z)` to the `.rs-sheets` element. Layout is untouched by a
// transform, so every *unscaled* quantity stays exactly what it was at z = 1:
// `toPx(mm)` / `UNIT_PX`, computed styles (`left`, `width`), `offsetWidth`,
// the IR frames. Every *measured* client px — `getBoundingClientRect()`,
// `event.clientX/Y` — is multiplied by z and MUST be divided by
// `canvasZoom()` before it meets unscaled geometry.
//
// Zoom never enters the IR and never posts an op: it is view state.

export const ZOOM_MIN = 0.25;
export const ZOOM_MAX = 3;
/** Chip/keyboard step (Ctrl+= / Ctrl+- / the − + buttons). */
export const ZOOM_STEP = 0.1;

let zoom = 1;

/** Clamps a zoom factor into the supported range (non-finite → 1). */
export function clampZoom(value: number): number {
  if (!Number.isFinite(value)) {
    return 1;
  }
  return Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, value));
}

/** Applies a zoom factor (clamped) and returns the value actually in effect. */
export function setCanvasZoom(value: number): number {
  zoom = clampZoom(value);
  return zoom;
}

/** The zoom factor the canvas is currently presenting. */
export function canvasZoom(): number {
  return zoom;
}

/**
 * A measured client px length converted back to unscaled layout px. Use on
 * every `getBoundingClientRect()` / pointer value before mm math; never on
 * `toPx(mm)`, computed styles or `offset*` values.
 */
export function zoomedPx(px: number): number {
  return px / zoom;
}
