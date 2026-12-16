// Runtime engine bootstrap (D014 / WP5): the designer canvas and the preview
// load the vendored `@rpt-studio/runtime` wasm and register it as renderIr's
// expression evaluator — one engine, no TS mirror of Rhai.
//
// The host panel posts the webview URI of the single shipped copy
// (`runtime/dist/rpt-runtime.wasm`) with the first message (browsers need the
// resource URI, never a raw filesystem path); the webview build stubs the
// package's default `?url` import so no duplicate asset is emitted.
import { createRuntime, type TemplateRuntime } from "../../../runtime/src/index";
import { setCrosstabHtmlRenderer, setBarcodeSvgRenderer, setChartSvgRenderer, setExprEvaluator, setGaugeSvgRenderer, setMapSvgRenderer, setSparklineSvgRenderer } from "./renderIr";

let pending: Promise<TemplateRuntime | undefined> | undefined;

/**
 * Loads the wasm engine once and registers the expression evaluator. `wasmUri`
 * is the webview resource URI of `runtime-wasm.wasm` (posted by the host
 * panel). Safe to call from every message handler; the first call wins.
 */
export function ensureExprEvaluator(
  wasmUri: string | undefined
): Promise<TemplateRuntime | undefined> {
  pending ??= load(wasmUri);
  return pending;
}

async function load(wasmUri: string | undefined): Promise<TemplateRuntime | undefined> {
  if (!wasmUri) {
    return undefined;
  }
  try {
    const response = await fetch(wasmUri);
    if (!response.ok) {
      throw new Error(`runtime wasm fetch failed (${response.status})`);
    }
    const bytes = await response.arrayBuffer();
    const runtime = await createRuntime({ wasm: bytes });
    setExprEvaluator((ir, source, scopes, data) =>
      runtime.evalExpr(
        ir as unknown as Parameters<typeof runtime.evalExpr>[0],
        data,
        source,
        scopes.map((s) => ({ alias: s.alias, row: s.row })),
        undefined
      )
    );
    // The barcode preview calls the same encoder the runtime renders with —
    // one source of truth (no second symbology implementation in TS).
    setBarcodeSvgRenderer((value, symbology, frame) =>
      runtime.barcodeSvg(value, symbology, frame)
    );
    // The crosstab preview calls the same aggregation walk the runtime
    // renders with — one source of truth (no second matrix in TS).
    setCrosstabHtmlRenderer((ir, data, nodeId) =>
      runtime.crosstabHtmlByNode(ir as unknown as Parameters<typeof runtime.crosstabHtmlByNode>[0], data, nodeId)
    );
    // The chart preview calls the same aggregation walk the runtime renders
    // with — one source of truth (no second geometry in TS).
    setChartSvgRenderer((ir, data, nodeId) =>
      runtime.chartSvgByNode(ir as unknown as Parameters<typeof runtime.chartSvgByNode>[0], data, nodeId)
    );
    // The CE3 visual kinds (gauge/sparkline/map) render through the same
    // runtime geometry — one source of truth (no second SVG in TS).
    setGaugeSvgRenderer((ir, data, nodeId) =>
      runtime.gaugeSvgByNode(ir as unknown as Parameters<typeof runtime.gaugeSvgByNode>[0], data, nodeId)
    );
    setSparklineSvgRenderer((ir, data, nodeId) =>
      runtime.sparklineSvgByNode(ir as unknown as Parameters<typeof runtime.sparklineSvgByNode>[0], data, nodeId)
    );
    setMapSvgRenderer((ir, data, nodeId) =>
      runtime.mapSvgByNode(ir as unknown as Parameters<typeof runtime.mapSvgByNode>[0], data, nodeId)
    );
    return runtime;
  } catch (err) {
    console.warn("rpt-studio: the expression engine did not load:", err);
    setExprEvaluator(undefined);
    setBarcodeSvgRenderer(undefined);
    setCrosstabHtmlRenderer(undefined);
    setChartSvgRenderer(undefined);
    setGaugeSvgRenderer(undefined);
    setSparklineSvgRenderer(undefined);
    setMapSvgRenderer(undefined);
    return undefined;
  }
}