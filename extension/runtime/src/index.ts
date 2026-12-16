// Client runtime for rpt-studio `.rpts` templates (docs/RUNTIME.md):
// template + data -> rendered HTML / PDF entirely in the client. Pure: no network
// calls, no telemetry, no persistence — data never leaves the host page.

// Parsed `.rpts` document (docs/formats/ir-schema-v2.json for v2, docs/
// ir-schema.json for the legacy v0/v1 forms). Structurally typed here so the
// package carries no dependency on the editor codebase.
export type RptsTemplate = { schemaVersion: string } & Record<string, unknown>;

export interface RenderOptions {
  /** Reserved for locale-aware formatting (v1.x); currently unused. */
  locale?: string;
  /**
   * External image assets for v2 `image.source` paths (rpts-v2 §5.6): a
   * reportset-relative path -> bytes (Uint8Array) or an already base64-encoded
   * string. Embedded `data:` sources need no entry; a declared source that
   * does not resolve is an `image.asset` error.
   */
  assets?: Record<string, string | Uint8Array>;
}

// `(string & {})` tolerates codes from newer runtimes instead of lying about the union.
export type DiagnosticCode =
  | "value.missing"
  | "value.required"
  | "field.unbound"
  | "condition.unbound"
  | "condition.operator"
  | "repeat.collection"
  | "repeat.source"
  | "checkbox.failed"
  | "barcode.failed"
  | "crosstab.failed"
  | "chart.failed"
  | "gauge.failed"
  | "sparkline.failed"
  | "map.failed"
  | "image.asset"
  | "image.encoding"
  | "image.data"
  | "visibility.failed"
  | "expr.failed"
  | "filter.failed"
  | "variable.failed"
  | "total.failed"
  | "groups.unsupported"
  | "table.cell"
  | "enum.unsupported"
  | "property.unknown"
  | "role.unknown"
  | "pdf.glyphs"
  | "layout.overflow"
  | "table.overflow"
  | "total.unresolved"
  | (string & {});

/** One structured runtime diagnostic (D018 / CE5). */
export interface RuntimeDiagnostic {
  code: DiagnosticCode;
  severity: "error" | "warning";
  nodeId?: string;
  path?: string;
  fieldPath?: string;
  message: string;
}

/** Compatibility alias: the warning list uses the same shape. */
export type RuntimeWarning = RuntimeDiagnostic;

export interface RenderResult {
  /** `false` means a construct error stopped the render; `html` is empty. */
  ok: boolean;
  html: string;
  warnings: RuntimeDiagnostic[];
  errors: RuntimeDiagnostic[];
}

/** Report-scope totals keyed by total id (docs/FORMAT.md §Totals). */
export type ComputedTotals = Record<string, number | string | boolean>;

export interface ComputeTotalsResult {
  values: ComputedTotals;
  warnings: RuntimeDiagnostic[];
}

/** One active loop scope of a script evaluation (docs/RUNTIME.md). */
export interface ExprScope {
  alias: string;
  row: unknown;
}

/** Host print state for a script evaluation (docs/RUNTIME.md, optional). */
export interface PrintState {
  pageNumber?: number;
  totalPages?: number;
  recordNumber?: number;
  groupNumber?: number;
  firstRecord?: boolean;
  lastRecord?: boolean;
  printDate?: string;
  printTime?: string;
  reportTitle?: string;
}

export type ExprValue = string | number | boolean | null;

/** The closed barcode symbology set (docs/FORMAT.md §Barcode). */
export type BarcodeSymbology = "code128" | "code39" | "ean13" | "qr";

/** Byte-direct PDF result (v2): the PDF file plus the same structured diagnostics. */
export interface PdfRenderResult {
  /** `false` means a construct error stopped the render; `bytes` is empty. */
  ok: boolean;
  bytes: Uint8Array;
  warnings: RuntimeDiagnostic[];
  errors: RuntimeDiagnostic[];
}

/** The frame extents for a positioned barcode SVG (mm). */
export interface BarcodeFrame {
  width: number;
  height: number;
}

/**
 * A reportset loaded straight from `.rptz` bytes (D016): the template, the
 * container's assets (already base64, ready for `RenderOptions.assets`) and the
 * optional sample data, plus render methods bound to that reportset. The decode
 * happens inside the WASM module — JS only parses JSON.
 */
export interface LoadedReportset {
  template: RptsTemplate;
  /** path -> base64 bytes, ready for `RenderOptions.assets`. */
  assets: Record<string, string>;
  /** `sample-data.json` when the container carries one, else undefined. */
  sampleData?: unknown;
  renderToHtml(data: unknown, options?: RenderOptions): RenderResult;
  renderToPdf(data: unknown, options?: RenderOptions): PdfRenderResult;
}

export interface TemplateRuntime {
  supportedFormatVersions: string[];
  renderToHtml(template: RptsTemplate, data: unknown, options?: RenderOptions): RenderResult;
  /** v2: pure-WASM PDF writer (base-14 fonts, byte-direct, no print dialog). */
  renderToPdf(template: RptsTemplate, data: unknown, options?: RenderOptions): PdfRenderResult;
  sampleData(template: RptsTemplate): unknown;
  /**
   * Loads a sealed reportset (`.rptz`, D016) directly from its bytes: the
   * container is decoded inside the WASM module (no JS compression), the
   * manifest becomes `template`, `assets` stay base64 and `sampleData` is the
   * container's preview data. The bound render methods merge the container's
   * assets with the caller's (caller wins).
   */
  loadBytes(bytes: Uint8Array): LoadedReportset;
  /**
   * Report-scope totals keyed by total id (docs/FORMAT.md §Totals) — the map
   * the exported templates' engine calls (`rs-total "id"` / `Model.Totals["id"]`
   * / `totals.id`) resolve against. Page-scope buckets need the paginator (the
   * renderer computes them while rendering); group scope needs the repeat
   * groups: both surface as `unresolvedTotal` warnings, never guessed values.
   */
  computeTotals(template: RptsTemplate, data: unknown): ComputeTotalsResult;
  /**
   * Evaluate one lowered `bindings[].expr` script (docs/FORMAT.md §Expressions)
   * on the same engine the runtime renders with — the preview's single source
   * of truth (no second expression engine in the host page).
   */
  evalExpr(
    template: RptsTemplate,
    data: unknown,
    source: string,
    scopes?: ExprScope[],
    print?: PrintState
  ): ExprValue;
  /**
   * Encode one value to the barcode SVG (docs/FORMAT.md §Barcode) — the same
   * encoder the runtime renders with (`code128 | code39 | ean13 | qr`). Empty
   * frame = natural size; with a frame the SVG carries the explicit mm extents.
   * Throws the encoder's message when the value cannot be encoded.
   */
  barcodeSvg(value: string, symbology: BarcodeSymbology, frame?: BarcodeFrame): string;
  /**
   * Resolve one `barcode` node to its SVG by node id (the exported templates'
   * `rs-barcode "nodeId"` / `Model.Barcodes["nodeId"]` engine calls): symbology
   * from the IR, value from the binding with the active loop scopes. Throws
   * an error when the node is not a bound barcode or the value
   * cannot be encoded.
   */
  barcodeSvgByNode(
    template: RptsTemplate,
    data: unknown,
    nodeId: string,
    scopes?: ExprScope[],
    print?: PrintState
  ): string;
  /**
   * Resolve one `crosstab` node to its rendered table by node id (docs/
   * FORMAT.md §Crosstab — the exported templates' `rs-crosstab "nodeId"` /
   * `Model.Crosstabs["nodeId"]` engine calls): the def rides the IR, the
   * matrix aggregates over the row source against the data. Throws the
   * an error when the node is not a crosstab or the walk fails (no empty
   * table fallback).
   */
  crosstabHtmlByNode(template: RptsTemplate, data: unknown, nodeId: string): string;
  /**
   * Resolve one `chart` node to its rendered SVG by node id (docs/FORMAT.md
   * §Chart — the exported templates' `rs-chart "nodeId"` /
   * `Model.Charts["nodeId"]` engine calls): the def rides the IR, the points
   * aggregate over the row source against the data. Throws an error
   * when the node is not a chart or the walk fails (no empty
   * chart fallback).
   */
  chartSvgByNode(template: RptsTemplate, data: unknown, nodeId: string): string;
  /**
   * Resolve one `gauge` node to its rendered SVG by node id (docs/FORMAT.md
   * §Gauge, D018 / CE3): the def rides the IR, the value resolves against the
   * data. A missing value renders the scale without a needle.
   */
  gaugeSvgByNode(template: RptsTemplate, data: unknown, nodeId: string): string;
  /**
   * Resolve one `sparkline` node to its rendered SVG by node id (docs/FORMAT.md
   * §Sparkline): the def rides the IR, the points aggregate over the row
   * source.
   */
  sparklineSvgByNode(template: RptsTemplate, data: unknown, nodeId: string): string;
  /**
   * Resolve one `map` node to its rendered SVG by node id (docs/FORMAT.md
   * §Map): the def rides the IR, the host feature collection supplies the
   * GeoJSON geometry.
   */
  mapSvgByNode(template: RptsTemplate, data: unknown, nodeId: string): string;
}

// wasm-bindgen web glue (bundled at build time; the .wasm is a sibling asset).
import init, {
  barcode_svg,
  barcode_svg_by_node,
  chart_svg_by_node,
  compute_totals,
  crosstab_html_by_node,
  eval_expr,
  gauge_svg_by_node,
  load_bytes,
  map_svg_by_node,
  sparkline_svg_by_node,
  render_to_html,
  render_to_pdf,
  sample_data,
  supported_format_versions,
} from "../wasm/rpt-runtime.js";
import type { InitInput } from "../wasm/rpt-runtime.js";
import wasmUrl from "../wasm/rpt-runtime_bg.wasm?url";

let ready: Promise<unknown> | undefined;

const BASE64_ALPHABET =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/** Standard padded base64 (no Buffer/btoa dependency: Node, browser, SSR). */
function bytesToBase64(bytes: Uint8Array): string {
  let out = "";
  for (let index = 0; index < bytes.length; index += 3) {
    const first = bytes[index];
    const second = index + 1 < bytes.length ? bytes[index + 1] : 0;
    const third = index + 2 < bytes.length ? bytes[index + 2] : 0;
    const value = (first << 16) | (second << 8) | third;
    out += BASE64_ALPHABET[(value >> 18) & 63];
    out += BASE64_ALPHABET[(value >> 12) & 63];
    out += index + 1 < bytes.length ? BASE64_ALPHABET[(value >> 6) & 63] : "=";
    out += index + 2 < bytes.length ? BASE64_ALPHABET[value & 63] : "=";
  }
  return out;
}

/**
 * The wasm facade's options JSON. `assets` travels as `path -> base64 bytes`
 * because JSON cannot carry raw bytes; the engine decodes it before rendering.
 */
function encodeOptions(options: RenderOptions): string {
  const assets: Record<string, string> = {};
  for (const [path, value] of Object.entries(options.assets ?? {})) {
    assets[path] = typeof value === "string" ? value : bytesToBase64(value);
  }
  return JSON.stringify({ locale: options.locale, assets });
}

/**
 * Loads the WASM engine and returns the runtime facade. Safe to call repeatedly.
 * `options.wasm` feeds the engine bytes directly (no fetch) for hosts without
 * file-URL fetch (Node, SSR); browsers can omit it and let the glue fetch the
 * sibling `rpt-runtime.wasm`.
 */
export async function createRuntime(
  options: { wasm?: InitInput | Promise<InitInput> } = {}
): Promise<TemplateRuntime> {
  ready ??= init({
    module_or_path: options.wasm ?? new URL(wasmUrl, import.meta.url),
  });
  await ready;
  return {
    supportedFormatVersions: JSON.parse(supported_format_versions()) as string[],
    renderToHtml(
      template: RptsTemplate,
      data: unknown,
      options: RenderOptions = {}
    ): RenderResult {
      const json = JSON.parse(
        render_to_html(
          JSON.stringify(template),
          JSON.stringify(data ?? null),
          encodeOptions(options)
        )
      ) as RenderResult;
      return json;
    },
    renderToPdf(
      template: RptsTemplate,
      data: unknown,
      options: RenderOptions = {}
    ): PdfRenderResult {
      const result = render_to_pdf(
        JSON.stringify(template),
        JSON.stringify(data ?? null),
        encodeOptions(options)
      );
      return {
        ok: result.ok,
        bytes: result.bytes,
        warnings: JSON.parse(result.warnings) as RuntimeDiagnostic[],
        errors: JSON.parse(result.errors) as RuntimeDiagnostic[],
      };
    },
    sampleData(template: RptsTemplate): unknown {
      return JSON.parse(sample_data(JSON.stringify(template)));
    },
    loadBytes(bytes: Uint8Array): LoadedReportset {
      const loaded = JSON.parse(load_bytes(bytes)) as {
        manifest: string;
        assets: Record<string, string>;
        sampleData: unknown;
      };
      const template = JSON.parse(loaded.manifest) as RptsTemplate;
      const containerAssets = loaded.assets ?? {};
      const withAssets = (options?: RenderOptions): RenderOptions => ({
        ...options,
        assets: { ...containerAssets, ...(options?.assets ?? {}) },
      });
      return {
        template,
        assets: containerAssets,
        sampleData: loaded.sampleData ?? undefined,
        renderToHtml: (data: unknown, options?: RenderOptions) =>
          JSON.parse(
            render_to_html(
              loaded.manifest,
              JSON.stringify(data ?? null),
              encodeOptions(withAssets(options))
            )
          ) as RenderResult,
        renderToPdf: (data: unknown, options?: RenderOptions) => {
          const result = render_to_pdf(
            loaded.manifest,
            JSON.stringify(data ?? null),
            encodeOptions(withAssets(options))
          );
          return {
            ok: result.ok,
            bytes: result.bytes,
            warnings: JSON.parse(result.warnings) as RuntimeDiagnostic[],
            errors: JSON.parse(result.errors) as RuntimeDiagnostic[],
          };
        },
      };
    },
    computeTotals(template: RptsTemplate, data: unknown): ComputeTotalsResult {
      const json = JSON.parse(
        compute_totals(JSON.stringify(template), JSON.stringify(data ?? null))
      ) as ComputeTotalsResult;
      return json;
    },
    evalExpr(
      template: RptsTemplate,
      data: unknown,
      source: string,
      scopes: ExprScope[] = [],
      print?: PrintState
    ): ExprValue {
      return JSON.parse(
        eval_expr(
          JSON.stringify(template),
          JSON.stringify(data ?? null),
          source,
          JSON.stringify(scopes),
          print ? JSON.stringify(print) : ""
        )
      ) as ExprValue;
    },
    barcodeSvg(value: string, symbology: BarcodeSymbology, frame?: BarcodeFrame): string {
      return barcode_svg(value, symbology, frame ? JSON.stringify(frame) : "");
    },
    barcodeSvgByNode(
      template: RptsTemplate,
      data: unknown,
      nodeId: string,
      scopes: ExprScope[] = [],
      print?: PrintState
    ): string {
      return barcode_svg_by_node(
        JSON.stringify(template),
        JSON.stringify(data ?? null),
        nodeId,
        JSON.stringify(scopes),
        print ? JSON.stringify(print) : ""
      );
    },
    crosstabHtmlByNode(template: RptsTemplate, data: unknown, nodeId: string): string {
      return crosstab_html_by_node(
        JSON.stringify(template),
        JSON.stringify(data ?? null),
        nodeId
      );
    },
    chartSvgByNode(template: RptsTemplate, data: unknown, nodeId: string): string {
      return chart_svg_by_node(
        JSON.stringify(template),
        JSON.stringify(data ?? null),
        nodeId
      );
    },
    gaugeSvgByNode(template: RptsTemplate, data: unknown, nodeId: string): string {
      return gauge_svg_by_node(
        JSON.stringify(template),
        JSON.stringify(data ?? null),
        nodeId
      );
    },
    sparklineSvgByNode(template: RptsTemplate, data: unknown, nodeId: string): string {
      return sparkline_svg_by_node(
        JSON.stringify(template),
        JSON.stringify(data ?? null),
        nodeId
      );
    },
    mapSvgByNode(template: RptsTemplate, data: unknown, nodeId: string): string {
      return map_svg_by_node(
        JSON.stringify(template),
        JSON.stringify(data ?? null),
        nodeId
      );
    },
  };
}