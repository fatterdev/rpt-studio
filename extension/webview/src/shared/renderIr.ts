// Shared IR → HTML renderer: one renderer powers the designer
// canvas and the Paged.js preview tab. Design view renders speaking placeholders;
// data view evaluates bindings/repeats/conditionals against sample data per
// docs/FORMAT.md ("Evaluation semantics") — mirroring rpt-runtime-core's eval
// contract (loop-alias-first paths, JS truthiness, mixed-type compares).
import {
  IrBorderSide,
  IrConditionOperator,
  IrConditionSpec,
  IrExpr,
  IrField,
  IrFieldFormat,
  IrFrame,
  IrGroupDef,
  IrNode,
  IrNodeStyle,
  IrRepeatSpec,
  IrRunStyle,
  IrTableDef,
  IrTextRun,
  IrTotal,
  ProjectIR,
  ROOT_NODE_ID,
  walkNodes,
} from "../../../src/ir";

export interface RenderOptions {
  mode?: "design" | "data";
  sample?: unknown;
  /** External image assets for v2 `image.source` paths (rpts-v2 §5.6): a
   * reportset-relative path -> bytes or an already base64-encoded string.
   * Embedded `data:` sources need no entry; a missing path degrades to the
   * honest empty box + comment. */
  assets?: Record<string, string | Uint8Array>;
}

type Scope = { alias: string; row: unknown };

// ── expressions (D014 / WP5, docs/FORMAT.md §Expressions) ────────────────────
// The preview does NOT run a second expression engine: script bindings evaluate
// on the vendored runtime wasm via the evaluator hook below (one source of
// truth — the same engine renderIr's Rust twin uses). Before the engine is
// ready the field renders the unset placeholder; a failed evaluation renders
// the missing placeholder (never a guessed value).
export type ExprEvaluator = (
  ir: ProjectIR,
  source: string,
  scopes: Scope[],
  data: unknown
) => unknown;

let exprEvaluator: ExprEvaluator | undefined;

export function setExprEvaluator(evaluator: ExprEvaluator | undefined): void {
  exprEvaluator = evaluator;
}

export function exprEvaluatorReady(): boolean {
  return exprEvaluator !== undefined;
}

// ── barcode SVG (D014 / WP10, docs/FORMAT.md §Barcode) ──────────────────────
// The preview calls the vendored runtime wasm's encoder — one source of truth,
// no second symbology implementation in TS. Before the engine is ready, or
// when the value cannot be encoded, the node renders the honest empty box.
export type BarcodeSvgRenderer = (
  value: string,
  symbology: "code128" | "code39" | "ean13" | "qr",
  frame?: { width: number; height: number }
) => string;

let barcodeSvgRenderer: BarcodeSvgRenderer | undefined;

export function setBarcodeSvgRenderer(renderer: BarcodeSvgRenderer | undefined): void {
  barcodeSvgRenderer = renderer;
}

/// The barcode SVG through the runtime encoder hook: strings as-is, numbers
/// through the same String() conversion the fields render with; every other
/// value — a missing renderer, or an encoder rejection — stays the honest
/// empty box (the comment carries the reason, never a guessed symbol).
function barcodeSvg(
  _state: RenderState,
  value: unknown,
  symbology: "code128" | "code39" | "ean13" | "qr",
  frame?: { width: number; height: number }
): string {
  if (!barcodeSvgRenderer) {
    return "";
  }
  if (typeof value !== "string" && typeof value !== "number") {
    return "";
  }
  const text = typeof value === "string" ? value : jsNum(value);
  try {
    return barcodeSvgRenderer(text, symbology, frame);
  } catch (err) {
    return `<!-- rpt-studio: barcode could not be encoded (${escapeHtml(
      err instanceof Error ? err.message : String(err)
    )}) -->`;
  }
}

function evalExprBinding(state: RenderState, source: string): { ok: true; value: unknown } | { ok: false; reason: string } {
  return evalExprInScopes(state, source, state.scopes);
}

// ── crosstab table (D014 / WP10, docs/FORMAT.md §Crosstab) ───────────────────
// The preview calls the vendored runtime wasm's aggregation walk — one source
// of truth, no second matrix implementation in TS. Before the engine is ready,
// or when the walk fails, the node renders the honest empty box.
export type CrosstabHtmlRenderer = (
  ir: ProjectIR,
  data: unknown,
  nodeId: string
) => string;

let crosstabHtmlRenderer: CrosstabHtmlRenderer | undefined;

export function setCrosstabHtmlRenderer(renderer: CrosstabHtmlRenderer | undefined): void {
  crosstabHtmlRenderer = renderer;
}

/// The crosstab table through the runtime walk hook: a missing renderer or a
/// failed walk stays the honest empty box (the comment carries the reason,
/// never a guessed matrix).
function crosstabHtml(state: RenderState, nodeId: string): string {
  if (!crosstabHtmlRenderer) {
    return "";
  }
  try {
    return crosstabHtmlRenderer(state.ir, state.root, nodeId);
  } catch (err) {
    return `<!-- rpt-studio: crosstab could not be aggregated (${escapeHtml(
      err instanceof Error ? err.message : String(err)
    )}) -->`;
  }
}

// ── chart svg (D014 / WP10, docs/FORMAT.md §Chart) ───────────────────────────
// The preview calls the vendored runtime wasm's aggregation walk — one source
// of truth, no second geometry implementation in TS. Before the engine is
// ready, or when the walk fails, the node renders the honest empty box.
export type ChartSvgRenderer = (
  ir: ProjectIR,
  data: unknown,
  nodeId: string
) => string;

let chartSvgRenderer: ChartSvgRenderer | undefined;

export function setChartSvgRenderer(renderer: ChartSvgRenderer | undefined): void {
  chartSvgRenderer = renderer;
}

/// The chart SVG through the runtime walk hook: a missing renderer or a
/// failed walk stays the honest empty box (the comment carries the reason,
/// never a guessed geometry).
function chartSvg(state: RenderState, nodeId: string): string {
  if (!chartSvgRenderer) {
    return "";
  }
  try {
    return chartSvgRenderer(state.ir, state.root, nodeId);
  } catch (err) {
    return `<!-- rpt-studio: chart could not be aggregated (${escapeHtml(
      err instanceof Error ? err.message : String(err)
    )}) -->`;
  }
}

// Placement-scoped evaluation: the walker passes the job's loop scopes (the
// ambient `state.scopes` stack is not active during pagination).
function evalExprInScopes(
  state: RenderState,
  source: string,
  scopes: Scope[]
): { ok: true; value: unknown } | { ok: false; reason: string } {
  if (!exprEvaluator) {
    return { ok: false, reason: "the expression engine is not loaded yet" };
  }
  try {
    const value = exprEvaluator(state.ir, source, scopes, state.root);
    if (value === undefined || value === null) {
      return { ok: false, reason: "the expression has no value" };
    }
    return { ok: true, value };
  } catch (err) {
    return { ok: false, reason: err instanceof Error ? err.message : String(err) };
  }
}

export interface WrapperAttrs {
  id: string;
  parent: string;
  index: number;
}

function escapeHtml(value: string): string {
  return value.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

function attrs(a: WrapperAttrs, kind: string, extraClass: string): string {
  return ` class="${extraClass}" data-rs-id="${escapeHtml(a.id)}" data-rs-kind="${escapeHtml(kind)}" data-rs-parent="${escapeHtml(a.parent)}" data-rs-index="${a.index}"`;
}

// styleHints (§5, WP6 closed struct) → CSS classes the page stylesheet maps to
// break properties. The remaining visual declarations flow through
// nodeStyleToCss as the inline style (mirror of the exporters/runtime).
function hintClasses(node: IrNode): string {
  const hints = node.styleHints ?? {};
  const classes: string[] = [];
  if (hints.breakBefore === "page") {
    classes.push("rs-break-before-page");
  } else if (hints.breakBefore === "avoid") {
    classes.push("rs-break-before-avoid");
  }
  if (hints.breakAfter === "page") {
    classes.push("rs-break-after-page");
  } else if (hints.breakAfter === "avoid") {
    classes.push("rs-break-after-avoid");
  }
  return classes.length ? ` ${classes.join(" ")}` : "";
}

// ── styleHints → inline CSS ──────────────────────────────────────────────────
// Exact TS mirror of `rpt_export_core::css::style_hints_to_css`: same
// declaration set, same order. `keepWithNext` stays structural (the `.rs-keep`
// wrapper) — the one styleHints field without a CSS mapping.

// JS String(number) semantics: integral floats print without a decimal part
// (mirror of rpt_export_core::css::js_f64).
function jsNum(v: number): string {
  return String(v);
}

function borderCss(prop: string, side: IrBorderSide): string {
  // CSS shows a border only with a style: default solid so a width/color-only
  // declaration never renders as nothing.
  let shorthand = "";
  if (side.width !== undefined) {
    shorthand += `${jsNum(side.width)}pt `;
  }
  shorthand += side.style ?? "solid";
  if (side.color !== undefined) {
    shorthand += ` ${side.color}`;
  }
  return `${prop}: ${shorthand}`;
}

export function nodeStyleToCss(style: IrNodeStyle | undefined): string {
  if (!style) {
    return "";
  }
  const decls: string[] = [];
  if (style.fontFamily !== undefined) {
    decls.push(`font-family: ${style.fontFamily}`);
  }
  if (style.fontSize !== undefined) {
    decls.push(`font-size: ${jsNum(style.fontSize)}pt`);
  }
  if (style.bold === true) {
    decls.push("font-weight: 700");
  }
  if (style.italic === true) {
    decls.push("font-style: italic");
  }
  const decorations: string[] = [];
  if (style.underline === true) {
    decorations.push("underline");
  }
  if (style.strike === true) {
    decorations.push("line-through");
  }
  if (decorations.length) {
    decls.push(`text-decoration: ${decorations.join(" ")}`);
  }
  if (style.textTransform !== undefined) {
    decls.push(`text-transform: ${style.textTransform}`);
  }
  if (style.hAlign !== undefined) {
    decls.push(`text-align: ${style.hAlign}`);
  }
  if (style.vAlign !== undefined) {
    decls.push(`vertical-align: ${style.vAlign}`);
  }
  if (style.color !== undefined) {
    decls.push(`color: ${style.color}`);
  }
  if (style.background !== undefined) {
    decls.push(`background-color: ${style.background}`);
  }
  if (style.borderTop !== undefined) {
    decls.push(borderCss("border-top", style.borderTop));
  }
  if (style.borderRight !== undefined) {
    decls.push(borderCss("border-right", style.borderRight));
  }
  if (style.borderBottom !== undefined) {
    decls.push(borderCss("border-bottom", style.borderBottom));
  }
  if (style.borderLeft !== undefined) {
    decls.push(borderCss("border-left", style.borderLeft));
  }
  if (style.padding !== undefined) {
    decls.push(
      `padding: ${jsNum(style.padding.top ?? 0)}mm ${jsNum(style.padding.right ?? 0)}mm ${jsNum(
        style.padding.bottom ?? 0
      )}mm ${jsNum(style.padding.left ?? 0)}mm`
    );
  }
  if (style.letterSpacing !== undefined) {
    decls.push(`letter-spacing: ${jsNum(style.letterSpacing)}mm`);
  }
  if (style.lineHeight !== undefined) {
    decls.push(`line-height: ${jsNum(style.lineHeight)}`);
  }
  if (style.breakBefore !== undefined) {
    decls.push(`break-before: ${style.breakBefore}`);
  }
  if (style.breakAfter !== undefined) {
    decls.push(`break-after: ${style.breakAfter}`);
  }
  return decls.join("; ");
}

// Attribute-value escape for style="…": style text with quotes (font-family
// stacks) must not terminate the attribute.
function escapeStyle(css: string): string {
  return escapeHtml(css).replace(/"/g, "&quot;");
}

// ── rich runs (D014, docs/FORMAT.md §Runs) ───────────────────────────────────
// Exact TS mirror of `rpt_export_core::css::runs_to_html`: a `"\n"` run is
// the line break (`<br>`), styled runs carry a `<span>` with the run's own
// declarations (the node's styleHints stay on the block).

function runStyleToCss(style: IrRunStyle | undefined): string {
  if (!style) {
    return "";
  }
  const decls: string[] = [];
  if (style.fontFamily !== undefined) {
    decls.push(`font-family: ${style.fontFamily}`);
  }
  if (style.fontSize !== undefined) {
    decls.push(`font-size: ${jsNum(style.fontSize)}pt`);
  }
  if (style.bold === true) {
    decls.push("font-weight: 700");
  }
  if (style.italic === true) {
    decls.push("font-style: italic");
  }
  if (style.underline === true) {
    decls.push("text-decoration: underline");
  }
  if (style.color !== undefined) {
    decls.push(`color: ${style.color}`);
  }
  return decls.join("; ");
}

export function runsToHtml(runs: IrTextRun[] | undefined): string {
  if (!runs) {
    return "";
  }
  let out = "";
  for (const run of runs) {
    if (run.text === "\n") {
      out += "<br>";
      continue;
    }
    const body = escapeHtml(run.text);
    const css = runStyleToCss(run.style);
    out += css ? `<span style="${escapeStyle(css)}">${body}</span>` : body;
  }
  return out;
}

// The inline style attribute of a node: empty when no declaration is set.
function inlineStyle(node: IrNode): string {
  const css = nodeStyleToCss(node.styleHints);
  return css ? ` style="${escapeStyle(css)}"` : "";
}

// ── images (v2 §5.6) ─────────────────────────────────────────────────────────
// `image.source` is either a `data:` URI (inline, self-contained) or a
// reportset-relative path resolved from `RenderOptions.assets`. Missing bytes
// stay the honest empty box + comment (never a broken render).

const BASE64_ALPHABET =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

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

function mediaTypeForPath(path: string): string | undefined {
  const extension = path.split(".").pop()?.toLowerCase();
  switch (extension) {
    case "png":
      return "image/png";
    case "jpg":
    case "jpeg":
      return "image/jpeg";
    case "gif":
      return "image/gif";
    case "webp":
      return "image/webp";
    case "bmp":
      return "image/bmp";
    case "svg":
      return "image/svg+xml";
    default:
      return undefined;
  }
}

/** The renderable `src` of an image node, or `undefined` for an honest empty box. */
function imageSrc(state: RenderState, node: IrNode): string | undefined {
  const source = node.image?.source;
  if (!source) {
    return undefined;
  }
  if (source.startsWith("data:")) {
    const comma = source.indexOf(",");
    return comma >= 0 && comma < source.length - 1 ? source : undefined;
  }
  const provided = state.assets[source];
  if (provided === undefined) {
    return undefined;
  }
  if (provided.length === 0) {
    return undefined; // an empty asset is a missing asset, never a broken img
  }
  const base64 = typeof provided === "string" ? provided : bytesToBase64(provided);
  return `data:${mediaTypeForPath(source) ?? "application/octet-stream"};base64,${base64}`;
}

function imageFitCss(node: IrNode): string {
  const fit = node.image?.fit;
  return `object-fit:${fit === "cover" || fit === "fill" ? fit : "contain"}`;
}

function imageStyle(node: IrNode): string {
  const css = [nodeStyleToCss(node.styleHints), imageFitCss(node)].filter(Boolean).join("; ");
  return css ? ` style="${escapeStyle(css)}"` : "";
}

function conditionLabel(condition: IrConditionSpec): string {
  const path = condition.fieldPath || "?";
  const formatted =
    condition.value === undefined
      ? ""
      : typeof condition.value === "string"
        ? ` "${condition.value}"`
        : ` ${String(condition.value)}`;
  if (condition.operator === "equals") {
    return `if ${path} ==${formatted}`;
  }
  if (condition.operator === "notEquals") {
    return `if ${path} !=${formatted}`;
  }
  if (condition.operator === "falsy") {
    return `if !${path}`;
  }
  if (condition.operator === "truthy") {
    return `if ${path}`;
  }
  // Unknown operator from a newer producer: show it verbatim, degrade honestly.
  return `if ${path} ${condition.operator}${formatted}`;
}

// ── evaluation (data view) — mirrors rpt-runtime-core/src/eval.rs ─────────────

function walk(value: unknown, segments: string[]): unknown {
  let current: unknown = value;
  for (const segment of segments) {
    if (current && typeof current === "object" && !Array.isArray(current)) {
      current = (current as Record<string, unknown>)[segment];
    } else if (Array.isArray(current)) {
      const index = Number(segment);
      current = Number.isInteger(index) ? current[index] : undefined;
    } else {
      return undefined;
    }
  }
  return current;
}

function resolvePath(path: string, scopes: Scope[], root: unknown): unknown {
  const segments = path.split(".").filter((s) => s.length > 0);
  if (!segments.length) {
    return undefined;
  }
  for (let i = scopes.length - 1; i >= 0; i--) {
    const { alias, row } = scopes[i];
    if (alias === segments[0]) {
      // The alias matched but the remainder does not exist in the row: the path
      // belongs to the loop scope — do not fall through to the root.
      return segments.length > 1 ? walk(row, segments.slice(1)) : row;
    }
  }
  return walk(root, segments);
}

function jsTruthy(value: unknown): boolean {
  if (value === undefined || value === null) {
    return false;
  }
  if (typeof value === "boolean") {
    return value;
  }
  if (typeof value === "number") {
    return value !== 0 && !Number.isNaN(value);
  }
  if (typeof value === "string") {
    return value.length > 0;
  }
  return true; // arrays and objects
}

function compare(value: unknown, expected: unknown): boolean {
  if (typeof value === "number" && typeof expected === "number") {
    return value === expected;
  }
  if (value === undefined || value === null || expected === null) {
    return false;
  }
  return value === expected;
}

function evaluateCondition(condition: IrConditionSpec | undefined, scopes: Scope[], root: unknown): boolean {
  if (!condition || !condition.fieldPath) {
    return true; // unbound conditional renders its children once
  }
  const value = resolvePath(condition.fieldPath, scopes, root);
  const op: IrConditionOperator = condition.operator || "truthy";
  switch (op) {
    case "truthy":
      return jsTruthy(value);
    case "falsy":
      return !jsTruthy(value);
    case "equals":
      return compare(value, condition.value);
    case "notEquals":
      return !compare(value, condition.value);
    default:
      // Unknown operator from a newer producer: degrade honestly (children once).
      return true;
  }
}

// ── totals (D014 / WP4, docs/FORMAT.md §Totals) ──────────────────────────────
// TS mirror of the runtime engine (`rpt-runtime-core::totals`): one evaluation
// contract, so the designer preview shows the same values the runtime renders.

interface TotalRowSource {
  collectionPath: string;
  alias: string;
  collectionHead: string;
}

interface RunningSeries {
  values: (unknown | undefined)[];
  rows: unknown[];
}

interface RepeatEntry {
  node: IrNode;
  spec: IrRepeatSpec;
}

interface TotalsState {
  displayByNode: Map<string, IrTotal>;
  /** Inline repeat specs in document order (v2: `node.repeat`). */
  repeats: RepeatEntry[];
  rowSources: Map<string, TotalRowSource | undefined>;
  /** Report-scope final values (undefined = no value → honest placeholder). */
  reportBuckets: Map<string, unknown | undefined>;
  /** Running kinds: the per-row series (row identity by reference equality). */
  running: Map<string, RunningSeries>;
  /** Page buckets fed by the positioned paginator: `${id}#${page}` → rows. */
  pageBuckets: Map<string, Bucket>;
  /** Sealed page values: `${id}#${page}` → value (undefined = no value). */
  pageValues: Map<string, unknown | undefined>;
  pageSealed: boolean;
  /** Group buckets fed by the grouped walk (WP8): `${id}#${sig}` → rows. */
  groupBuckets: Map<string, Bucket>;
  /** Group running series per instance: `${id}#${sig}` → the series. */
  groupRunning: Map<string, RunningSeries>;
}

interface Bucket {
  rows: number;
  values: unknown[];
}

function numeric(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value) ? value : undefined;
}

function finalizeBucket(kind: string, bucket: Bucket): unknown | undefined {
  switch (kind) {
    case "sum":
      return bucket.values.reduce((acc: number, v) => acc + (numeric(v) ?? 0), 0);
    case "count":
      return bucket.rows;
    case "countDistinct": {
      const seen = new Set<string>();
      for (const value of bucket.values) {
        seen.add(JSON.stringify(value ?? null));
      }
      return seen.size;
    }
    case "avg": {
      const numbers = bucket.values.map(numeric).filter((v): v is number => v !== undefined);
      if (!numbers.length) {
        return undefined;
      }
      return numbers.reduce((a, b) => a + b, 0) / numbers.length;
    }
    case "min":
    case "max": {
      const numbers = bucket.values.map(numeric).filter((v): v is number => v !== undefined);
      if (numbers.length) {
        return kind === "min" ? Math.min(...numbers) : Math.max(...numbers);
      }
      const strings = bucket.values.filter((v): v is string => typeof v === "string");
      if (!strings.length) {
        return undefined;
      }
      return kind === "min"
        ? strings.reduce((a, b) => (a <= b ? a : b))
        : strings.reduce((a, b) => (a >= b ? a : b));
    }
    case "stDev":
    case "stDevP":
    case "var":
    case "varP": {
      const sample = kind === "var" || kind === "stDev";
      const numbers = bucket.values.map(numeric).filter((v): v is number => v !== undefined);
      if (!numbers.length || (sample && numbers.length < 2)) {
        return undefined;
      }
      const mean = numbers.reduce((a, b) => a + b, 0) / numbers.length;
      const squares = numbers.reduce((acc, v) => acc + (v - mean) * (v - mean), 0);
      const variance = squares / (sample ? numbers.length - 1 : numbers.length);
      return kind === "var" || kind === "varP" ? variance : Math.sqrt(variance);
    }
    default:
      return undefined; // running kinds never finalize from a bucket
  }
}

function rowValue(total: IrTotal, source: TotalRowSource | undefined, root: unknown, row: unknown): unknown {
  const parts = total.fieldPath.split(".").filter((s) => s.length > 0);
  if (!parts.length) {
    return undefined; // count/rowNumber never read values
  }
  const head = parts[0];
  const keyParts =
    source && (head === source.alias || source.collectionHead === head)
      ? parts.slice(1)
      : parts;
  if (!keyParts.length) {
    return row; // alias-only path: the row itself
  }
  return walk(row, keyParts) ?? walk(root, parts);
}

function rowsOf(source: TotalRowSource | undefined, root: unknown): unknown[] {
  if (!source) {
    return [];
  }
  const collection = walk(root, source.collectionPath.split(".").filter((s) => s.length > 0));
  return Array.isArray(collection) ? collection : [];
}

function repeatEntries(ir: ProjectIR): RepeatEntry[] {
  const repeats: RepeatEntry[] = [];
  walkNodes(ir, (node) => {
    if (node.repeat) {
      repeats.push({ node, spec: node.repeat });
    }
  });
  return repeats;
}

function primaryRepeat(repeats: RepeatEntry[]): RepeatEntry | undefined {
  return repeats.find(
    ({ node }) => node.role !== "pageHeader" && node.role !== "pageFooter"
  );
}

function rowSourceOf(repeat: IrRepeatSpec): TotalRowSource {
  return {
    collectionPath: repeat.collectionPath,
    alias: repeat.alias || "item",
    collectionHead: repeat.collectionPath.split(".").filter(Boolean)[0] ?? "",
  };
}

function buildTotalsState(ir: ProjectIR, root: unknown): TotalsState {
  const repeats = repeatEntries(ir);
  const state: TotalsState = {
    displayByNode: new Map(),
    repeats,
    rowSources: new Map(),
    reportBuckets: new Map(),
    running: new Map(),
    pageBuckets: new Map(),
    pageValues: new Map(),
    pageSealed: false,
    groupBuckets: new Map(),
    groupRunning: new Map(),
  };
  // v2 §5.1: display nodes point back at their total with `totalId`.
  walkNodes(ir, (node) => {
    if (!node.totalId || state.displayByNode.has(node.id)) {
      return;
    }
    const total = ir.totals.find((candidate) => candidate.id === node.totalId);
    if (total) {
      state.displayByNode.set(node.id, total);
    }
  });
  for (const total of ir.totals ?? []) {
    const head = total.fieldPath.split(".").filter(Boolean)[0] ?? "";
    let source: TotalRowSource | undefined;
    if (head) {
      const byAlias = repeats.find(({ spec }) => spec.alias && spec.alias === head);
      const byCollection = repeats.find(
        ({ spec }) => spec.collectionPath.split(".").filter(Boolean)[0] === head
      );
      const repeat = byAlias ?? byCollection;
      if (repeat) {
        source = rowSourceOf(repeat.spec);
      }
    }
    if (!source) {
      const primary = primaryRepeat(repeats);
      if (primary) {
        source = rowSourceOf(primary.spec);
      }
    }
    state.rowSources.set(total.id, source);
    if (total.scope !== "report") {
      continue; // page buckets are fed by the paginator; group stays unresolvable
    }
    const kind = String(total.kind);
    const sourceRows = rowsOf(source, root);
    if (kind === "runningValue" || kind === "rowNumber") {
      const series: RunningSeries = { values: [], rows: [] };
      let cumulative = 0;
      sourceRows.forEach((row, index) => {
        if (kind === "runningValue") {
          const value = numeric(rowValue(total, source, root, row));
          cumulative += value ?? 0;
          series.values.push(cumulative);
        } else {
          series.values.push(index + 1);
        }
        series.rows.push(row);
      });
      state.running.set(total.id, series);
      continue;
    }
    const bucket: Bucket = { rows: 0, values: [] };
    for (const row of sourceRows) {
      bucket.rows += 1;
      const value = rowValue(total, source, root, row);
      if (value !== undefined && value !== null) {
        bucket.values.push(value);
      }
    }
    state.reportBuckets.set(total.id, finalizeBucket(total.kind, bucket));
  }
  return state;
}

/** The positioned paginator feeds page-scope buckets while it places rows. */
function observeRow(state: TotalsState, ir: ProjectIR, root: unknown, alias: string, row: unknown, page: number): void {
  if (state.pageSealed) {
    return;
  }
  for (const total of ir.totals ?? []) {
    if (total.scope !== "page") {
      continue;
    }
    const source = state.rowSources.get(total.id);
    if (!source || source.alias !== alias) {
      continue;
    }
    const key = `${total.id}#${page}`;
    const bucket = state.pageBuckets.get(key) ?? { rows: 0, values: [] };
    bucket.rows += 1;
    const value = rowValue(total, source, root, row);
    if (value !== undefined && value !== null) {
      bucket.values.push(value);
    }
    state.pageBuckets.set(key, bucket);
  }
}

// ── groups (D014 / WP8, docs/FORMAT.md §Groups) ──────────────────────────────
// TS mirror of the positioned paginator's group walk: rows sort by the keys,
// key change opens/closes groups (header/footer bands print at the
// boundaries), and group-scope totals accumulate per instance — the same
// rules `rpt-runtime-core` applies, so the preview shows what the runtime
// renders.

/** Row-relative form of a path against a row source (alias/collection head
 * stripped) — the same rule `rpt-runtime-core::totals::row_relative` uses. */
function rowRelativeTs(path: string, source: TotalRowSource): string {
  const head = path.split(".").filter(Boolean)[0] ?? "";
  if ((head && head === source.alias) || (source.collectionHead && head === source.collectionHead)) {
    return path.slice(path.indexOf(".") + 1);
  }
  return path;
}

/** The row value of a group key path (head stripped; missing → null —
 * two rows without the key belong to the same group). */
function groupKeyValueTs(group: IrGroupDef, source: TotalRowSource, root: unknown, row: unknown): unknown {
  const parts = group.keyPath.split(".").filter(Boolean);
  if (!parts.length) {
    return null;
  }
  const head = parts[0];
  const keyParts =
    (source.alias && head === source.alias) || (source.collectionHead && head === source.collectionHead)
      ? parts.slice(1)
      : parts;
  if (!keyParts.length) {
    return null;
  }
  return walk(row, keyParts) ?? walk(root, parts) ?? null;
}

/** Deterministic key comparison: numbers numerically, strings/booleans
 * lexicographically, null first, mixed by canonical JSON (never equal). */
function compareKeyValuesTs(a: unknown, b: unknown): number {
  if (typeof a === "number" && typeof b === "number") {
    return a === b ? 0 : a < b ? -1 : 1;
  }
  if (a === null && b === null) {
    return 0;
  }
  if (a === null) {
    return -1;
  }
  if (b === null) {
    return 1;
  }
  if (typeof a === "string" && typeof b === "string") {
    return a < b ? -1 : a > b ? 1 : 0;
  }
  if (typeof a === "boolean" && typeof b === "boolean") {
    return a === b ? 0 : a ? 1 : -1;
  }
  const ka = JSON.stringify(a ?? null);
  const kb = JSON.stringify(b ?? null);
  return ka < kb ? -1 : ka > kb ? 1 : 0;
}

/** The group instance signature: the canonical JSON of the key values of the
 * levels up to the total's `resetOn` key. */
function groupSignatureTs(keys: unknown[]): string {
  return JSON.stringify(keys);
}

/** The group level a total's `resetOn` names (row-relative equality against
 * the repeat's group keys), or -1. */
function groupLevelTs(total: IrTotal, groups: IrGroupDef[], source: TotalRowSource): number {
  if (!total.resetOn) {
    return -1;
  }
  const normalized = rowRelativeTs(total.resetOn, source);
  return groups.findIndex((g) => rowRelativeTs(g.keyPath, source) === normalized);
}

/** The positioned walker feeds group-scope totals while it places the rows of
 * a repeat that carries groups (WP8). `keys` carries each level's key value. */
function observeGroupedRow(
  state: TotalsState,
  ir: ProjectIR,
  root: unknown,
  alias: string,
  row: unknown,
  groups: IrGroupDef[],
  keys: unknown[]
): void {
  for (const total of ir.totals ?? []) {
    if (total.scope !== "group") {
      continue;
    }
    const source = state.rowSources.get(total.id);
    if (!source || source.alias !== alias) {
      continue;
    }
    const level = groupLevelTs(total, groups, source);
    if (level < 0) {
      continue;
    }
    const sig = groupSignatureTs(keys.slice(0, level + 1));
    const kind = String(total.kind);
    if (kind === "runningValue" || kind === "rowNumber") {
      const key = `${total.id}#${sig}`;
      const series = state.groupRunning.get(key) ?? { values: [], rows: [] };
      if (kind === "runningValue") {
        const last = typeof series.values[series.values.length - 1] === "number"
          ? (series.values[series.values.length - 1] as number)
          : 0;
        const value = numeric(rowValue(total, source, root, row));
        series.values.push(last + (value ?? 0));
      } else {
        series.values.push(series.values.length + 1);
      }
      series.rows.push(row);
      state.groupRunning.set(key, series);
      continue;
    }
    const key = `${total.id}#${sig}`;
    const bucket = state.groupBuckets.get(key) ?? { rows: 0, values: [] };
    bucket.rows += 1;
    const value = rowValue(total, source, root, row);
    if (value !== undefined && value !== null) {
      bucket.values.push(value);
    }
    state.groupBuckets.set(key, bucket);
  }
}

/** Freezes the page buckets after placement (the paginator calls this once). */
function sealPageBuckets(state: TotalsState, ir: ProjectIR): void {
  state.pageSealed = true;
  for (const total of ir.totals ?? []) {
    if (total.scope !== "page") {
      continue;
    }
    for (const [key, bucket] of state.pageBuckets) {
      if (key.startsWith(`${total.id}#`)) {
        state.pageValues.set(key, finalizeBucket(total.kind, bucket));
      }
    }
  }
}

/**
 * The displayed value of a total node (`ok: false` → the honest placeholder;
 * the message mirrors the runtime's `UnresolvedTotal` warnings).
 */
function totalValueAt(
  state: RenderState,
  total: IrTotal,
  scopes: Scope[],
  page: number | undefined
): { ok: true; value: unknown } | { ok: false; reason: string } {
  const kind = String(total.kind);
  const known = [
    "sum",
    "count",
    "countDistinct",
    "avg",
    "min",
    "max",
    "stDev",
    "stDevP",
    "var",
    "varP",
    "runningValue",
    "rowNumber",
  ];
  if (!known.includes(kind)) {
    return { ok: false, reason: `total "${total.id}" uses kind "${kind}" which this runtime does not evaluate` };
  }
  if (total.scope === "group") {
    // WP8 (docs/FORMAT.md §Totals §Groups): the placement's row scope selects
    // the group instance; outside a grouped placement (design view, flow) the
    // placeholder renders.
    const source = state.totals.rowSources.get(total.id);
    const repeat = source
      ? state.totals.repeats.find(
          ({ spec }) => spec.alias === source.alias && (spec.groups?.length ?? 0) > 0
        )?.spec
      : undefined;
    if (!source || !repeat) {
      return {
        ok: false,
        reason: `total "${total.id}" has group scope; its row source repeat carries no groups`,
      };
    }
    const groups = repeat.groups ?? [];
    const level = groupLevelTs(total, groups, source);
    if (level < 0) {
      return {
        ok: false,
        reason: `total "${total.id}" resetOn "${total.resetOn ?? ""}" names no group key of its row source`,
      };
    }
    const match = [...scopes].reverse().find((s) => s.alias === source.alias);
    if (!match) {
      return {
        ok: false,
        reason: `total "${total.id}" has group scope; the placement carries no row of the grouped repeat`,
      };
    }
    const keys = groups.slice(0, level + 1).map((g) => groupKeyValueTs(g, source, state.root, match.row));
    const sig = groupSignatureTs(keys);
    if (kind === "runningValue" || kind === "rowNumber") {
      const series = state.totals.groupRunning.get(`${total.id}#${sig}`);
      if (!series) {
        return { ok: false, reason: `total "${total.id}" aggregated no rows for its group` };
      }
      const position = series.rows.indexOf(match.row);
      if (position < 0) {
        return { ok: false, reason: `total "${total.id}" has no value as of the placed row` };
      }
      const value = series.values[position];
      return value === undefined
        ? { ok: false, reason: `total "${total.id}" has no value as of the placed row` }
        : { ok: true, value };
    }
    if (!state.totals.groupBuckets.has(`${total.id}#${sig}`)) {
      return { ok: false, reason: `total "${total.id}" aggregated no rows for its group` };
    }
    const value = finalizeBucket(kind, state.totals.groupBuckets.get(`${total.id}#${sig}`)!);
    return value === undefined
      ? { ok: false, reason: `total "${total.id}" has no value for its group` }
      : { ok: true, value };
  }
  if (!["report", "page"].includes(total.scope)) {
    return {
      ok: false,
      reason: `total "${total.id}" has ${total.scope} scope; this consumer cannot resolve that bucket`,
    };
  }
  if (total.scope === "page") {
    if (page === undefined) {
      return {
        ok: false,
        reason: `total "${total.id}" has page scope; only the positioned runtime paginates`,
      };
    }
    if (!state.totals.pageValues.has(`${total.id}#${page}`)) {
      return { ok: false, reason: `total "${total.id}" aggregated no rows on page ${page + 1}` };
    }
    const value = state.totals.pageValues.get(`${total.id}#${page}`);
    if (value === undefined) {
      return { ok: false, reason: `total "${total.id}" has no value for page ${page + 1}` };
    }
    return { ok: true, value };
  }
  // Report scope. Running kinds prefer the current row (identity match).
  if (kind === "runningValue" || kind === "rowNumber") {
    const series = state.totals.running.get(total.id);
    if (series) {
      const source = state.totals.rowSources.get(total.id);
      if (source) {
        const match = [...scopes].reverse().find((s) => s.alias === source.alias);
        if (match) {
          const position = series.rows.indexOf(match.row);
          if (position >= 0) {
            const value = series.values[position];
            return value === undefined
              ? { ok: false, reason: `total "${total.id}" has no value as of row ${position + 1}` }
              : { ok: true, value };
          }
        }
      }
      for (let i = series.values.length - 1; i >= 0; i--) {
        if (series.values[i] !== undefined) {
          return { ok: true, value: series.values[i] };
        }
      }
    }
    return { ok: false, reason: `total "${total.id}" aggregated no rows` };
  }
  if (!state.totals.reportBuckets.has(total.id)) {
    return { ok: false, reason: `total "${total.id}" has no value` };
  }
  const value = state.totals.reportBuckets.get(total.id);
  if (value === undefined) {
    return { ok: false, reason: `total "${total.id}" has no value` };
  }
  return { ok: true, value };
}

// Non-scalar data is serialized verbatim (deterministic JSON) — honest about the
// shape received, never "[object Object]".
function valueToString(value: unknown): string {
  if (value === undefined || value === null) {
    return "";
  }
  if (typeof value === "string") {
    return value;
  }
  if (typeof value === "boolean") {
    return value ? "true" : "false";
  }
  if (typeof value === "number") {
    return Number.isNaN(value) ? "NaN" : String(value);
  }
  return JSON.stringify(value);
}

// ── value formatting (WP6, docs/FORMAT.md §Formatting) ───────────────────────
// TS mirror of the runtime's `apply_format` (rpt-runtime-core/src/render.rs):
// the closed token grammar, rendered deterministically. A value of a different
// kind than the format renders raw — formatting never invents data it cannot
// interpret.

// The format declared for a binding path: exact catalog match first, then the
// path with its first segment (loop alias / table qualifier) stripped — the
// same rule as rpt_core::field_format_for. An exact match without a format
// wins (no fallthrough); absent format = the raw value renders.
function fieldFormatFor(fields: IrField[], path: string): IrFieldFormat | undefined {
  const exact = fields.find((f) => f.path === path);
  if (exact) {
    return exact.format;
  }
  const dot = path.indexOf(".");
  if (dot < 0) {
    return undefined;
  }
  const rest = path.slice(dot + 1);
  return fields.find((f) => f.path === rest)?.format;
}

// The display string of a value with the field's optional declared format:
// formatted when the bound path declares one, raw otherwise.
export function applyFormat(fields: IrField[], path: string, value: unknown): string {
  const format = fieldFormatFor(fields, path);
  if (!format) {
    return valueToString(value);
  }
  if (format.kind === "number") {
    return formatNumber(format.pattern, value);
  }
  if (format.kind === "date") {
    return formatDate(format.pattern, value);
  }
  return formatBoolean(format.pattern, value);
}

// (prefix literal, numeric core, suffix literal) of a number pattern — the
// same quoted-literal grammar rpt_core::check_format_pattern accepts.
function numberPatternParts(pattern: string): { prefix: string; core: string; suffix: string } {
  let prefix = "";
  let rest = pattern;
  if (pattern.startsWith("'")) {
    const end = pattern.indexOf("'", 1);
    if (end >= 0) {
      prefix = pattern.slice(1, end);
      rest = pattern.slice(end + 1);
    }
  }
  let core = rest;
  let suffix = "";
  if (rest.endsWith("'")) {
    const head = rest.slice(0, -1);
    const start = head.lastIndexOf("'");
    if (start >= 0) {
      core = head.slice(0, start);
      suffix = head.slice(start + 1);
    }
  }
  return { prefix, core, suffix };
}

// (sign, integer digits, fraction digits) of a JSON number literal.
function splitDecimalLiteral(literal: string): { neg: boolean; int: string; frac: string } {
  const neg = literal.startsWith("-");
  const rest = neg ? literal.slice(1) : literal;
  const dot = rest.indexOf(".");
  let int = dot >= 0 ? rest.slice(0, dot) : rest;
  const frac = dot >= 0 ? rest.slice(dot + 1) : "";
  if (!int) {
    int = "0";
  }
  return { neg, int, frac };
}

// Add one to a digit list in place (half-up rounding carry).
function incrementDigits(digits: string[]): void {
  let carry = true;
  for (let i = digits.length - 1; i >= 0 && carry; i--) {
    if (digits[i] === "9") {
      digits[i] = "0";
    } else {
      digits[i] = String(Number(digits[i]) + 1);
      carry = false;
    }
  }
  if (carry) {
    digits.unshift("1");
  }
}

// Thousands separators every three digits of the integer part.
function groupThousands(intDigits: string): string {
  let out = "";
  for (let i = 0; i < intDigits.length; i++) {
    if (i > 0 && (intDigits.length - i) % 3 === 0) {
      out += ",";
    }
    out += intDigits[i];
  }
  return out;
}

// Number pattern: optional 'literal' prefix/suffix, grouping via `,`,
// decimals = the count of `0` after `.`, optional `%`. The value formats from
// the number's literal text (String(number) round-trips JSON-authored
// decimals — no extra precision hop), rounded half-up on the digit string.
// Non-number values render raw.
function formatNumber(pattern: string, value: unknown): string {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    return valueToString(value);
  }
  const literal = String(value);
  if (/e/i.test(literal)) {
    // Scientific literals are outside the simple decimal grammar: raw.
    return valueToString(value);
  }
  const { prefix, core, suffix } = numberPatternParts(pattern);
  if (!core || core.includes("'")) {
    return valueToString(value);
  }
  const percent = core.endsWith("%");
  const digitsCore = percent ? core.slice(0, -1) : core;
  const dot = digitsCore.indexOf(".");
  const intPart = dot >= 0 ? digitsCore.slice(0, dot) : digitsCore;
  const decimals = dot >= 0 ? digitsCore.slice(dot + 1) : "";
  const groups = intPart.includes(",");
  const decCount = decimals.length;
  const { neg, int, frac } = splitDecimalLiteral(literal);
  let intDigits = int;
  let fracDigits = frac;
  // `%` multiplies by 100: shift the decimal point two digits right.
  if (percent) {
    for (let i = 0; i < 2; i++) {
      const next = fracDigits.length ? fracDigits[0] : "0";
      if (fracDigits.length) {
        fracDigits = fracDigits.slice(1);
      }
      intDigits += next;
    }
  }
  // Round half-up to the pattern's decimal count on the digit string.
  const kept = Math.min(decCount, fracDigits.length);
  const combined = (
    intDigits + fracDigits.slice(0, kept) + "0".repeat(decCount - kept)
  ).split("");
  const roundDigit = fracDigits.length > decCount ? fracDigits[decCount] : "0";
  if (roundDigit >= "5") {
    incrementDigits(combined);
  }
  // Split back: the last decCount digits are decimals.
  const split = Math.max(0, combined.length - decCount);
  const rawInt = combined.slice(0, split).join("");
  const trimmed = rawInt.replace(/^0+/, "");
  const intOut = trimmed ? trimmed : "0";
  const fracOut = combined.slice(split).join("");
  const grouped = groups ? groupThousands(intOut) : intOut;
  let body = decCount > 0 ? `${grouped}.${fracOut}` : grouped;
  // The sign survives only when the rounded magnitude is not zero.
  if (neg && combined.some((c) => c !== "0")) {
    body = `-${body}`;
  }
  // The consumed `%` token stays in the output after the number.
  if (percent) {
    body += "%";
  }
  return `${prefix}${body}${suffix}`;
}

interface DateParts {
  year: number;
  month: number;
  day: number;
  hour: number;
  minute: number;
  second: number;
}

const MONTHS_FULL: [string, string, string, string, string, string, string, string, string, string, string, string] = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December",
];

const MONTHS_ABBR: [string, string, string, string, string, string, string, string, string, string, string, string] = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
];

// Strict u32 parse (mirror of Rust's `u32::FromStr`): optional `+`, digits
// only, no sign-less whitespace, no decimals — anything else is unparseable.
function parseU32(text: string): number | undefined {
  if (!/^\+?\d+$/.test(text)) {
    return undefined;
  }
  const n = Number(text);
  return n > 4294967295 ? undefined : n;
}

// 12-hour clock value: 0 → 12, 13 → 1 (used by the `hh` element).
function hour12(hour: number): number {
  const h = hour % 12;
  return h === 0 ? 12 : h;
}

function dateElement(element: string, d: DateParts): string {
  switch (element) {
    case "yyyy":
      return String(d.year).padStart(4, "0");
    case "yy":
      return String(d.year % 100).padStart(2, "0");
    case "MMMM":
      return MONTHS_FULL[d.month - 1];
    case "MMM":
      return MONTHS_ABBR[d.month - 1];
    case "MM":
      return String(d.month).padStart(2, "0");
    case "M":
      return String(d.month);
    case "dd":
      return String(d.day).padStart(2, "0");
    case "d":
      return String(d.day);
    case "HH":
      return String(d.hour).padStart(2, "0");
    // 12-hour clock with a leading zero: 0 → 12, 13 → 01.
    case "hh":
      return String(hour12(d.hour)).padStart(2, "0");
    case "mm":
      return String(d.minute).padStart(2, "0");
    case "m":
      return String(d.minute);
    case "ss":
      return String(d.second).padStart(2, "0");
    case "s":
      return String(d.second);
    case "a":
      return d.hour >= 12 ? "PM" : "AM";
    default:
      return "";
  }
}

// ISO date/datetime parse: `YYYY-MM-DD` or `YYYY-MM-DD(T| )HH:MM(:SS)?`.
// Strict component counts and ranges (month 1–12, day 1–31); anything else is
// unparseable and renders raw.
function parseIsoDatetime(input: string): DateParts | undefined {
  const text = input.trim();
  const sep = text.search(/T| /);
  const date = sep >= 0 ? text.slice(0, sep) : text;
  const time = sep >= 0 ? text.slice(sep + 1) : undefined;
  const dateParts = date.split("-");
  if (dateParts.length !== 3) {
    return undefined;
  }
  const year = parseU32(dateParts[0]);
  const month = parseU32(dateParts[1]);
  const day = parseU32(dateParts[2]);
  if (year === undefined || month === undefined || day === undefined) {
    return undefined;
  }
  let hour = 0;
  let minute = 0;
  let second = 0;
  if (time !== undefined) {
    const parts = time.split(":");
    if (parts.length > 3) {
      return undefined;
    }
    const parsedHour = parseU32(parts[0]);
    if (parsedHour === undefined) {
      return undefined;
    }
    const parsedMinute = parts.length > 1 ? parseU32(parts[1]) : 0;
    if (parsedMinute === undefined) {
      return undefined;
    }
    const parsedSecond = parts.length > 2 ? parseU32(parts[2]) : 0;
    if (parsedSecond === undefined) {
      return undefined;
    }
    hour = parsedHour;
    minute = parsedMinute;
    second = parsedSecond;
  }
  if (
    !(month >= 1 && month <= 12) ||
    !(day >= 1 && day <= 31) ||
    hour > 23 ||
    minute > 59 ||
    second > 59
  ) {
    return undefined;
  }
  return { year, month, day, hour, minute, second };
}

// Date pattern tokens `yyyy yy MMMM MMM MM M dd d HH hh mm m ss s a` with
// literal separators (longest match first). Input: ISO `YYYY-MM-DD` or
// `YYYY-MM-DD(T| )HH:MM(:SS)?`. Unparseable input renders raw.
function formatDate(pattern: string, value: unknown): string {
  if (typeof value !== "string") {
    return valueToString(value);
  }
  const d = parseIsoDatetime(value);
  if (!d) {
    return valueToString(value);
  }
  const ELEMENTS = [
    "yyyy",
    "yy",
    "MMMM",
    "MMM",
    "MM",
    "M",
    "dd",
    "d",
    "HH",
    "hh",
    "mm",
    "m",
    "ss",
    "s",
    "a",
  ];
  let out = "";
  let rest = pattern;
  while (rest.length) {
    const element = ELEMENTS.find((e) => rest.startsWith(e));
    if (element) {
      out += dateElement(element, d);
      rest = rest.slice(element.length);
    } else {
      // Separator/literal character: passes through.
      out += rest[0];
      rest = rest.slice(1);
    }
  }
  return out;
}

// Boolean pattern tokens: `trueFalse | yesNo | onOff | oneZero | tF | yN`.
// Non-bool values render raw.
function formatBoolean(pattern: string, value: unknown): string {
  if (typeof value !== "boolean") {
    return valueToString(value);
  }
  switch (pattern) {
    case "trueFalse":
      return value ? "true" : "false";
    case "yesNo":
      return value ? "Yes" : "No";
    case "onOff":
      return value ? "On" : "Off";
    case "oneZero":
      return value ? "1" : "0";
    case "tF":
      return value ? "T" : "F";
    case "yN":
      return value ? "Y" : "N";
    default:
      return valueToString(value);
  }
}

// ── rendering ─────────────────────────────────────────────────────────────────

interface RenderState {
  ir: ProjectIR;
  mode: "design" | "data";
  scopes: Scope[];
  root: unknown;
  /** External image bytes keyed by `image.source` path (v2 §5.6). */
  assets: Record<string, string | Uint8Array>;
  /** Totals engine state (D014 / WP4); built once per render. */
  totals: TotalsState;
}

// v2 §5.1: the data source rides the node — no registry lookups.
function bindingOf(node: IrNode): string {
  return node.data?.fieldPath ?? "";
}

function exprOf(node: IrNode): IrExpr | undefined {
  // The only engine this producer writes is Rhai; an unknown additive engine
  // must never be executed as Rhai (the runtime reader warns and degrades to
  // the honest placeholder — the preview mirrors that).
  const expr = node.data?.expr;
  return expr && expr.lang === "rhai" ? expr : undefined;
}

function repeatOf(node: IrNode): IrRepeatSpec | undefined {
  return node.repeat;
}

// Row filter (D014 / WP11, docs/FORMAT.md §Filters): the data view walks the
// selected rows only — the repeat's lowered record selection evaluates on the
// same engine (evalExpr facade, no TS mirror) with the row scope active.
// Fail-safe: an un-evaluable script drops its row (the runtime warns).
function repeatFilterKeepsRow(
  state: RenderState,
  rep: IrRepeatSpec | undefined,
  alias: string,
  row: unknown
): boolean {
  const filter = rep?.filter;
  if (!filter || filter.lang !== "rhai" || !filter.source.trim()) {
    return true;
  }
  const resolved = evalExprInScopes(state, filter.source, [{ alias, row }]);
  return resolved.ok && jsTruthy(resolved.value);
}

function conditionOf(node: IrNode): IrConditionSpec | undefined {
  return node.condition;
}

/** v2 §5.3 visibility: absent = visible, `null` = unlowered guard (hidden),
 * `{lang, source}` = suppress-truthy evaluated on the runtime engine. */
function hiddenByGuard(state: RenderState, node: IrNode, scopes: Scope[]): boolean {
  if (state.mode === "design") {
    return false;
  }
  if (node.hideWhen === undefined) {
    return false;
  }
  if (node.hideWhen === null) {
    return true;
  }
  // Unknown additive engines are not executed as Rhai: the guard stays
  // unresolved (hidden, fail-safe) — the same degradation the runtime applies.
  if (node.hideWhen.lang !== "rhai") {
    return true;
  }
  const resolved = evalExprInScopes(state, node.hideWhen.source, scopes);
  return !resolved.ok || !jsTruthy(resolved.value);
}

function rootChildren(ir: ProjectIR): IrNode[] {
  return ir.document.kind === "section" ? ir.document.children ?? [] : [ir.document];
}

// Renders a sibling list; keepWithNext pairs a block with its follower in a
// break-inside: avoid wrapper (anti-orphan, §5).
function renderChildren(state: RenderState, children: IrNode[], parentId: string): string {
  const out: string[] = [];
  for (let i = 0; i < children.length; i++) {
    const node = children[i];
    const keeps = node.styleHints?.keepWithNext === true && i + 1 < children.length;
    if (keeps) {
      out.push(
        `<div class="rs-keep">${renderNode(state, node, { id: node.id, parent: parentId, index: i })}${renderNode(
          state,
          children[i + 1],
          { id: children[i + 1].id, parent: parentId, index: i + 1 }
        )}</div>`
      );
      i++; // the follower was consumed by the pair
    } else {
      out.push(renderNode(state, node, { id: node.id, parent: parentId, index: i }));
    }
  }
  return out.join("");
}

function renderNode(state: RenderState, node: IrNode, attrsIn: WrapperAttrs): string {
  const design = state.mode === "design";
  const hints = hintClasses(node);
  const a = attrsIn;
  // Visibility guard (v2 §5.3): the node is hidden where the guard script
  // evaluates truthy — the same engine the runtime uses (no TS mirror), row
  // scopes active. `hideWhen: null` hides too: fail-safe, never the killed
  // always-visible sink. The design view shows the template intent.
  if (hiddenByGuard(state, node, state.scopes)) {
    return "";
  }
  switch (node.kind) {
    case "section":
      return `<section${attrs(a, node.kind, `rs-section${hints}`)}${inlineStyle(node)}>${renderChildren(state, node.children ?? [], node.id)}</section>`;
    case "text": {
      // Rich runs (D014 / WP9, docs/FORMAT.md §Runs): the alternative content
      // shape — spans carry the run declarations, `"\n"` runs break the line.
      if (node.runs) {
        return `<p${attrs(a, node.kind, `rs-text${hints}`)}${inlineStyle(node)}>${runsToHtml(node.runs)}</p>`;
      }
      const text = typeof node.text === "string" ? node.text : "";
      return `<p${attrs(a, node.kind, `rs-text${hints}`)}${inlineStyle(node)}>${escapeHtml(text)}</p>`;
    }
    case "image": {
      // v2 §5.6: the hybrid source embeds a data URI or resolves a relative
      // path from the asset map; a placement without data renders the honest
      // empty box + comment.
      const src = imageSrc(state, node);
      const img = `<img${attrs(a, node.kind, `rs-image${hints}`)}${imageStyle(node)}${src ? ` src="${escapeHtml(src)}"` : ""}>`;
      return src ? img : `${img}<!-- rpt-studio: image "${escapeHtml(node.id)}" carries no asset data; the box renders empty -->`;
    }
    case "table": {
      // D014 / WP9 (docs/FORMAT.md §Tables): colgroup pins the authored
      // column widths; cell subtrees render like flow children.
      return `<table${attrs(a, node.kind, `rs-table${hints}`)}${inlineStyle(node)}>${renderTableGrid(state, node)}</table>`;
    }
    case "checkbox": {
      // D014 / WP10 (docs/FORMAT.md §Checkbox): the native input; the value
      // binds like a field (path or lowered script) and must be a boolean —
      // anything else renders unchecked (the runtime warns).
      const input = (checked: boolean, unset = false) =>
        `<input type="checkbox"${attrs(a, node.kind, `rs-checkbox${unset ? " rs-checkbox--unset" : ""}${hints}`)}${inlineStyle(node)} disabled${checked ? " checked" : ""}>`;
      const path = bindingOf(node);
      const expr = exprOf(node);
      if (state.mode === "design") {
        return input(false, true);
      }
      if (expr) {
        const resolved = evalExprBinding(state, expr.source);
        return input(resolved.ok && resolved.value === true);
      }
      if (!path) {
        return input(false, true);
      }
      const value = resolvePath(path, state.scopes, state.root);
      return input(value === true);
    }
    case "barcode": {
      // D014 / WP10 (docs/FORMAT.md §Barcode): the symbol renders through the
      // runtime encoder; the value binds like a field and must be text.
      const symbology = node.barcode?.symbology ?? "code128";
      const box = (inner: string, unset = false) =>
        `<span${attrs(a, node.kind, `rs-barcode${unset ? " rs-barcode--unset" : ""}${hints}`)}${inlineStyle(node)}>${inner}</span>`;
      const path = bindingOf(node);
      const expr = exprOf(node);
      if (state.mode === "design") {
        return box(
          `<span class="rs-barcode-tag">{{ ${escapeHtml(path || "?")} · ${symbology} }}</span>`,
          true
        );
      }
      if (expr) {
        const resolved = evalExprBinding(state, expr.source);
        return box(barcodeSvg(state, resolved.ok ? resolved.value : undefined, symbology));
      }
      if (!path) {
        return box("", true);
      }
      const value = resolvePath(path, state.scopes, state.root);
      return box(barcodeSvg(state, value, symbology));
    }
    case "crosstab": {
      // D014 / WP10 (docs/FORMAT.md §Crosstab): the matrix renders through the
      // runtime aggregation walk (no binding — the def paths are the source).
      const box = (inner: string, unset = false) =>
        `<div${attrs(a, node.kind, `rs-crosstab${unset ? " rs-crosstab--unset" : ""}${hints}`)}${inlineStyle(node)}>${inner}</div>`;
      const def = node.crosstab;
      if (state.mode === "design" || !def || !def.rowKeyPath || !def.colKeyPath) {
        return box(
          `<span class="rs-crosstab-tag">{{ ${escapeHtml(def?.rowKeyPath || "?")} × ${escapeHtml(def?.colKeyPath || "?")} · ${escapeHtml(def?.agg ?? "sum")} }}</span>`,
          true
        );
      }
      return box(crosstabHtml(state, node.id));
    }
    case "chart": {
      // D014 / WP10 (docs/FORMAT.md §Chart): the points render through the
      // runtime aggregation walk (no binding — the def paths are the source).
      const box = (inner: string, unset = false) =>
        `<div${attrs(a, node.kind, `rs-chart${unset ? " rs-chart--unset" : ""}${hints}`)}${inlineStyle(node)}>${inner}</div>`;
      const def = node.chart;
      if (state.mode === "design" || !def || !def.categoryPath || !def.series.length) {
        return box(
          `<span class="rs-chart-tag">{{ ${escapeHtml(def?.kind ?? "?")} · ${escapeHtml(def?.categoryPath || "?")} }}</span>`,
          true
        );
      }
      return box(chartSvg(state, node.id));
    }
    case "field": {
      const path = bindingOf(node);
      const total = state.totals.displayByNode.get(node.id);
      if (total) {
        // Total display node (one data source per node — no binding here).
        if (state.mode === "design") {
          return `<span${attrs(a, node.kind, `rs-field rs-field--unset${hints}`)}${inlineStyle(node)}>{{ total: ${escapeHtml(total.id)} }}</span>`;
        }
        const resolved = totalValueAt(state, total, state.scopes, undefined);
        if (!resolved.ok) {
          return `<span${attrs(a, node.kind, `rs-field rs-field--missing${hints}`)}${inlineStyle(node)}>—</span>`;
        }
        // A total's format rides on its total's field path (WP6).
        return `<span${attrs(a, node.kind, `rs-field${hints}`)}${inlineStyle(node)}>${escapeHtml(
          applyFormat(state.ir.fields, total.fieldPath, resolved.value)
        )}</span>`;
      }
      const expr = exprOf(node);
      if (expr) {
        // Script binding (D014 / WP5): the data source is the lowered Rhai
        // script, evaluated on the runtime engine (no TS mirror). Script
        // results render raw: no field format.
        if (state.mode === "design") {
          return `<span${attrs(a, node.kind, `rs-field rs-field--unset${hints}`)}${inlineStyle(node)}>{{ expr: ${escapeHtml(node.id)} }}</span>`;
        }
        const resolved = evalExprBinding(state, expr.source);
        if (!resolved.ok) {
          return `<span${attrs(a, node.kind, `rs-field rs-field--missing${hints}`)}${inlineStyle(node)} title="${escapeHtml(
            resolved.reason
          )}">—</span>`;
        }
        return `<span${attrs(a, node.kind, `rs-field${hints}`)}${inlineStyle(node)}>${escapeHtml(valueToString(resolved.value))}</span>`;
      }
      if (design) {
        return `<span${attrs(a, node.kind, `rs-field${path ? "" : " rs-field--unset"}${hints}`)}${inlineStyle(node)}>{{ ${escapeHtml(path || "?")} }}</span>`;
      }
      if (!path) {
        return `<span${attrs(a, node.kind, `rs-field rs-field--unset${hints}`)}${inlineStyle(node)}>{{ ? }}</span>`;
      }
      const value = resolvePath(path, state.scopes, state.root);
      if (value === undefined || value === null) {
        return `<span${attrs(a, node.kind, `rs-field rs-field--missing${hints}`)}${inlineStyle(node)}>—</span>`;
      }
      return `<span${attrs(a, node.kind, `rs-field${hints}`)}${inlineStyle(node)}>${escapeHtml(
        applyFormat(state.ir.fields, path, value)
      )}</span>`;
    }
    case "repeat": {
      const rep = repeatOf(node);
      const children = node.children ?? [];
      const tag = `repeat ${escapeHtml(rep?.collectionPath ?? "?")} as ${escapeHtml(rep?.alias ?? "?")}`;
      if (design) {
        return `<div${attrs(a, node.kind, `rs-repeat${hints}`)}${inlineStyle(node)}><div class="rs-repeat-tag">${tag}</div>${renderChildren(state, children, node.id)}</div>`;
      }
      const collectionPath = rep?.collectionPath ?? "";
      if (!collectionPath) {
        // Repeat without collectionPath: children render once + honest marker.
        return `<div${attrs(a, node.kind, `rs-repeat rs-repeat--unset${hints}`)}${inlineStyle(node)}><div class="rs-repeat-tag">${tag} — no collection</div>${renderChildren(state, children, node.id)}</div>`;
      }
      const collection = resolvePath(collectionPath, state.scopes, state.root);
      if (!Array.isArray(collection)) {
        return `<div${attrs(a, node.kind, `rs-repeat rs-repeat--unset${hints}`)}${inlineStyle(node)}><div class="rs-repeat-tag">${tag} — no data</div>${renderChildren(state, children, node.id)}</div>`;
      }
      const alias = rep?.alias || "item";
      return collection
        .map((row, index) => ({ row, index }))
        // Row filter (D014 / WP11, docs/FORMAT.md §Filters): the data view
        // walks the selected rows only — the lowered record selection
        // evaluates on the same engine per row (fail-safe: an un-evaluable
        // script drops its row, like the runtime).
        .filter(({ row }) => repeatFilterKeepsRow(state, rep, alias, row))
        .map(
          ({ row, index }) =>
            `<div${attrs(a, node.kind, `rs-repeat-row${hints}`)}${inlineStyle(node)} data-rs-row="${index}">${renderChildren(
              { ...state, scopes: [...state.scopes, { alias, row }] },
              children,
              node.id
            )}</div>`
        )
        .join("");
    }
    case "conditional": {
      const condition = conditionOf(node);
      const children = node.children ?? [];
      if (design) {
        const known = !condition || ["truthy", "falsy", "equals", "notEquals"].includes(condition.operator ?? "truthy");
        const label = condition
          ? `${conditionLabel(condition)} — placeholder: children shown`
          : "if — unbound condition — placeholder: children shown";
        return `<div${attrs(a, node.kind, `rs-conditional${known ? "" : " rs-conditional--unknown"}${hints}`)}${inlineStyle(node)}><div class="rs-conditional-tag">${escapeHtml(label)}</div>${renderChildren(state, children, node.id)}</div>`;
      }
      if (!condition) {
        // Unbound conditional: children render once (FORMAT honesty rule).
        return `<div${attrs(a, node.kind, `rs-conditional rs-conditional--unset${hints}`)}${inlineStyle(node)}><div class="rs-conditional-tag">if — unbound</div>${renderChildren(state, children, node.id)}</div>`;
      }
      if (!["truthy", "falsy", "equals", "notEquals"].includes(condition.operator)) {
        return `<div${attrs(a, node.kind, `rs-conditional rs-conditional--unknown${hints}`)}${inlineStyle(node)}><div class="rs-conditional-tag">if ${escapeHtml(condition.operator)} — unknown operator</div>${renderChildren(state, children, node.id)}</div>`;
      }
      if (!evaluateCondition(condition, state.scopes, state.root)) {
        return "";
      }
      return `<div${attrs(a, node.kind, `rs-conditional${hints}`)}${inlineStyle(node)}>${renderChildren(state, children, node.id)}</div>`;
    }
  }
}

// The `<colgroup>`+`<tr>` grid of a table node (docs/FORMAT.md §Tables):
// spans (only when they differ from 1) and the cell's own style declarations;
// cell children render through the same `renderNode` (guards included).
function renderTableGrid(state: RenderState, node: IrNode): string {
  const table: IrTableDef | undefined = node.table;
  if (!table) {
    return "";
  }
  let out = "<colgroup>";
  for (const column of table.columns) {
    out += `<col style="width:${jsNum(column)}mm">`;
  }
  out += "</colgroup>";
  table.rows.forEach((row, r) => {
    out += "<tr>";
    row.cells.forEach((cell, c) => {
      let attrsHtml = "";
      if (cell.colSpan !== undefined && cell.colSpan !== 1) {
        attrsHtml += ` colspan="${cell.colSpan}"`;
      }
      if (cell.rowSpan !== undefined && cell.rowSpan !== 1) {
        attrsHtml += ` rowspan="${cell.rowSpan}"`;
      }
      const css = nodeStyleToCss(cell.styleHints);
      if (css) {
        attrsHtml += ` style="${escapeStyle(css)}"`;
      }
      out += `<td${attrsHtml}>`;
      cell.children.forEach((child, i) => {
        out += renderNode(state, child, { id: child.id, parent: node.id, index: i });
      });
      out += "</td>";
      void r;
      void c;
    });
    out += "</tr>";
  });
  return out;
}

export function renderIrToHtml(ir: ProjectIR, options: RenderOptions = {}): string {
  const state: RenderState = {
    ir,
    mode: options.mode ?? "design",
    scopes: [],
    root: options.sample,
    assets: options.assets ?? {},
    totals: buildTotalsState(ir, options.sample),
  };
  return renderChildren(state, rootChildren(ir), ROOT_NODE_ID);
}

// ── positioned layout (docs/FORMAT.md §Positioned layout, WP3) ────────────────
// TS mirror of rpt-runtime-core/src/positioned.rs: the runtime is the paginator
// of positioned documents; the designer canvas renders the same placements so
// the WYSIWYG view matches the runtime and the PDF page for page.

export interface PositionedPlacement {
  page: number;
  depth: number;
  /** mm, absolute content-box origin (parent origins included for depth > 0). */
  x: number;
  y: number;
  node: IrNode;
  scopes: Scope[];
}

export interface PositionedPages {
  header: PositionedPlacement[];
  footer: PositionedPlacement[];
  body: PositionedPlacement[];
  pageCount: number;
}

function pageMm(ir: ProjectIR): { w: number; h: number } {
  const size = ir.pageSetup.size;
  if (typeof size === "string") {
    const presets: Record<string, [number, number]> = {
      A4: [210, 297],
      A5: [148, 210],
      Letter: [215.9, 279.4],
      Legal: [215.9, 355.6],
    };
    const preset = presets[size] ?? presets.A4;
    return { w: preset[0], h: preset[1] };
  }
  return { w: size.width, h: size.height };
}

function frameOf(node: IrNode): IrFrame {
  // Positioned nodes always carry frames (rpt-core validate enforces it); the
  // fallback keeps the TS renderer total for hand-built documents.
  return node.frame ?? { x: 0, y: 0, width: 40, height: 10 };
}

function extent(frame: IrFrame): number {
  return frame.y + frame.height;
}

/** v2 §8 effective behavior: unknown additive values use the v1 defaults. */
function overflowOf(node: IrNode): "wrap" | "truncate" {
  return node.behavior?.overflow === "truncate" ? "truncate" : "wrap";
}

function anchorOf(node: IrNode): "float" | "fixed" {
  return node.behavior?.anchor === "fixed" ? "fixed" : "float";
}

function childrenOf(node: IrNode): IrNode[] {
  return node.children ?? [];
}

// Depth-first expansion of containers/leaves without pagination — used for the
// page-header/footer stamps (their content never reflows). The visibility
// guard evaluates per page stamp (WP7): hidden stamps (and their subtrees)
// never reach the placement stream.
function expandStatic(
  jobs: { node: IrNode; ox: number; oy: number; page: number; depth: number; scopes: Scope[] }[],
  out: PositionedPlacement[],
  hiddenByVisibility: (node: IrNode, scopes: Scope[]) => boolean
): void {
  while (jobs.length) {
    const job = jobs.pop()!;
    if (hiddenByVisibility(job.node, job.scopes)) {
      continue;
    }
    // `ox`/`oy` are the parent box origin: the node's own frame places it, and
    // its children resolve against that placed origin (docs/FORMAT.md
    // §Positioned layout — child frames are parent-content-box relative).
    const frame = frameOf(job.node);
    const x = job.ox + frame.x;
    const y = job.oy + frame.y;
    out.push({ page: job.page, depth: job.depth, x, y, node: job.node, scopes: job.scopes });
    const kids = childrenOf(job.node);
    for (let i = kids.length - 1; i >= 0; i--) {
      jobs.push({
        node: kids[i],
        ox: x,
        oy: y,
        page: job.page,
        depth: job.depth + 1,
        scopes: job.scopes,
      });
    }
  }
}

export function paginatePositioned(ir: ProjectIR, state: RenderState): PositionedPages {
  const { w: pageW, h: pageH } = pageMm(ir);
  const m = ir.pageSetup.margins;
  const contentW = Math.max(1, pageW - m.left - m.right);
  const contentH = Math.max(1, pageH - m.top - m.bottom);
  const rootKids = rootChildren(ir);
  const headerSrc = rootKids.filter((n) => n.kind === "section" && n.role === "pageHeader");
  const footerSrc = rootKids.filter((n) => n.kind === "section" && n.role === "pageFooter");
  const bodySrc = rootKids.filter(
    (n) => !(n.kind === "section" && (n.role === "pageHeader" || n.role === "pageFooter"))
  );
  const headerExtent = Math.max(0, ...headerSrc.map((n) => extent(frameOf(n))));
  const lowestFooterY = footerSrc.length
    ? Math.min(...footerSrc.map((n) => frameOf(n).y))
    : contentH;
  const footerExtent = Math.max(0, contentH - lowestFooterY);
  const bodyTop = Math.min(headerExtent, contentH);
  const bodyH = Math.max(1, contentH - bodyTop - footerExtent);
  const columns = Math.max(1, Math.floor(ir.pageSetup.columns ?? 1));
  const colW = contentW / columns;

  const header: PositionedPlacement[] = [];
  const footer: PositionedPlacement[] = [];
  const body: PositionedPlacement[] = [];
  const overflowWarned = new Set<string>();
  let pageCount = 1;

  type Job = { node: IrNode; ox: number; oy: number; page: number; depth: number; scopes: Scope[] };

  // Visibility guard (v2 §5.3): evaluated at the placement with the
  // placement's loop scopes active; `hideWhen: null` hides too (fail-safe).
  const hiddenByVisibility = (node: IrNode, scopes: Scope[]): boolean =>
    hiddenByGuard(state, node, scopes);

  // Depth-first placement inside a container: children at their frames relative
  // to the parent box; nested repeats stack rows (no nested page breaks).
  const placeTree = (stack: Job[]): void => {
    while (stack.length) {
      const job = stack.pop()!;
      const { node, ox, oy, page, depth, scopes } = job;
      const id = node.id;
      // A hidden node (and its subtree) never enters the placement stream.
      if (hiddenByVisibility(node, scopes)) {
        continue;
      }
      if (node.kind === "repeat") {
        const rep = node.repeat;
        const collectionPath = rep?.collectionPath ?? "";
        if (!collectionPath) {
          body.push({ page, depth, x: ox + frameOf(node).x, y: oy + frameOf(node).y, node, scopes });
          const frame = frameOf(node);
          for (const child of childrenOf(node).slice().reverse()) {
            stack.push({ node: child, ox: ox + frame.x, oy: oy + frame.y, page, depth: depth + 1, scopes });
          }
          continue;
        }
        const collection = resolvePath(collectionPath, scopes, state.root);
        if (!Array.isArray(collection) || collection.length === 0) {
          body.push({ page, depth, x: ox + frameOf(node).x, y: oy + frameOf(node).y, node, scopes });
          const frame = frameOf(node);
          for (const child of childrenOf(node).slice().reverse()) {
            stack.push({ node: child, ox: ox + frame.x, oy: oy + frame.y, page, depth: depth + 1, scopes });
          }
          continue;
        }
        const alias = rep?.alias || "item";
        const frame = frameOf(node);
        const stride = Math.max(0, frame.height);
        const bodyBottom = bodyTop + bodyH;
        // WP8 (docs/FORMAT.md §Groups): a nested repeat's groups cannot
        // execute (groups break at body level only) — rows render flat + the
        // honest warning, the bands never print (mirrors the Rust paginator).
        if ((rep?.groups?.length ?? 0) > 0) {
          console.warn(
            `rpt-studio: nested repeat "${id}" carries groups; groups break at body level only — rendering rows flat (the group bands do not print)`
          );
        }
        for (let i = 0; i < collection.length; i++) {
          const row = collection[i];
          const rowY = oy + frame.y + stride * i;
          if (rowY + stride > bodyBottom && !overflowWarned.has(id)) {
            overflowWarned.add(id);
            console.warn(
              `rpt-studio: nested repeat "${id}" overflows the page body; rows keep drawing below (overlap allowed, no nested page breaks)`
            );
          }
          const rowScopes = [...scopes, { alias, row }];
          // Page-scope totals accumulate per placed row (FORMAT.md §Totals).
          observeRow(state.totals, ir, state.root, alias, row, page);
          body.push({ page, depth, x: ox + frame.x, y: rowY, node, scopes: rowScopes });
          for (const child of childrenOf(node).slice().reverse()) {
            stack.push({
              node: child,
              // Row children resolve against the row box origin.
              ox: ox + frame.x,
              oy: rowY,
              page,
              depth: depth + 1,
              scopes: rowScopes,
            });
          }
        }
        continue;
      }
      if (node.kind === "conditional") {
        const condition = node.condition;
        if (condition && ["truthy", "falsy", "equals", "notEquals"].includes(condition.operator)) {
          if (!evaluateCondition(condition, scopes, state.root)) {
            continue;
          }
        }
        // Unbound/unknown-operator conditionals render children once (honesty).
        const frame = frameOf(node);
        body.push({ page, depth, x: ox + frame.x, y: oy + frame.y, node, scopes });
        for (const child of childrenOf(node).slice().reverse()) {
          stack.push({
            node: child,
            ox: ox + frame.x,
            oy: oy + frame.y,
            page,
            depth: depth + 1,
            scopes,
          });
        }
        continue;
      }
      const frame = frameOf(node);
      body.push({ page, depth, x: ox + frame.x, y: oy + frame.y, node, scopes });
      for (const child of childrenOf(node).slice().reverse()) {
        stack.push({
          node: child,
          ox: ox + frame.x,
          oy: oy + frame.y,
          page,
          depth: depth + 1,
          scopes,
        });
      }
    }
  };

  let cursor = 0;
  let col = 0;
  let page = 0;
  const advance = (): void => {
    cursor = 0;
    if (col + 1 < columns) {
      col += 1;
    } else {
      col = 0;
      page += 1;
      pageCount = Math.max(pageCount, page + 1);
    }
  };

  for (const node of bodySrc) {
    const frame = frameOf(node);
    // A body-level guard hides the whole subtree; a static slot stays
    // reserved (the source geometry keeps the neighbours in place), a
    // repeat's rows collapse (WP7 — mirrors the Rust paginator).
    if (hiddenByVisibility(node, [])) {
      if (node.kind !== "repeat") {
        cursor += frame.y + frame.height;
      }
      continue;
    }
    if (node.kind === "conditional") {
      // Body-level conditional: evaluate the declarative guard (unbound and
      // unknown operators render their children once, the honesty rule).
      const condition = node.condition;
      if (
        condition &&
        ["truthy", "falsy", "equals", "notEquals"].includes(condition.operator) &&
        !evaluateCondition(condition, [], state.root)
      ) {
        continue;
      }
    }
    if (node.kind === "repeat") {
      const rep = node.repeat;
      const collectionPath = rep?.collectionPath ?? "";
      const collection = collectionPath
        ? resolvePath(collectionPath, [], state.root)
        : undefined;
      if (Array.isArray(collection) && collection.length > 0) {
        const alias = rep?.alias || "item";
        const stride = Math.max(0, frame.height);
        const groups = rep?.groups ?? [];
        // Row filter (D014 / WP11, docs/FORMAT.md §Filters): the data view
        // walks the selected rows only — the record selection drops the
        // non-truthy rows before grouping/placement (the design view shows
        // the template intent: every row).
        const selected =
          state.mode === "design"
            ? collection.map((row, index) => ({ row, index }))
            : collection
                .map((row, index) => ({ row, index }))
                .filter(({ row }) => repeatFilterKeepsRow(state, rep, alias, row));
        if (selected.length === 0) {
          // The selection is empty: nothing to place (the collection
          // existed — no warning, matching the Rust paginator).
          continue;
        }
        if (groups.length > 0) {
          // WP8 (docs/FORMAT.md §Groups): the grouped walk mirrors
          // rpt-runtime-core::positioned — rows sort by the keys, key change
          // opens/closes groups (bands print at the boundaries), a page break
          // inside a group re-prints the open headers, the last row closes
          // every group. The design view shows the template intent: the bands
          // render once (before the first / after the last row), rows flat.
          placeGroupedRepeat(node, groups, selected, alias, collectionPath, stride, frame, childrenOf(node));
          continue;
        }
        const fixedRows = anchorOf(node) === "fixed";
        const truncateRows = overflowOf(node) === "truncate";
        for (const { row, index } of selected) {
          // A row never splits: it moves whole to the next column/page.
          // v2 §8: `fixed` rows keep the absolute y and are exempt from
          // pushes; `truncate` rows clip at frame.height and do not push.
          if (!fixedRows && !truncateRows && cursor + stride > bodyH && cursor > 0) {
            advance();
          }
          const x = col * colW + frame.x;
          const y = fixedRows ? bodyTop + frame.y : bodyTop + cursor + frame.y;
          const rowScopes = [{ alias, row }];
          // Page-scope totals accumulate per placed row (FORMAT.md §Totals).
          observeRow(state.totals, ir, state.root, alias, row, page);
          body.push({ page, depth: 0, x, y, node, scopes: rowScopes });
          const jobs: Job[] = childrenOf(node)
            .slice()
            .reverse()
            .map((child) => ({
              node: child,
              // Row children resolve against the row box origin.
              ox: x,
              oy: y,
              page,
              depth: 1,
              scopes: rowScopes,
            }));
          placeTree(jobs);
          if (!fixedRows && !truncateRows) {
            cursor += stride;
          }
        }
        continue;
      }
      // No collection: children once at the repeat box (honesty rule).
    }
    const fx = frame.x;
    const fy = frame.y;
    const fh = frame.height;
    // v2 §8: `fixed` keeps the absolute y and is exempt from stack pushes;
    // `truncate` clips at frame.height and does not push.
    const fixed = anchorOf(node) === "fixed";
    const truncate = overflowOf(node) === "truncate";
    if (!fixed && !truncate && cursor + fy + fh > bodyH && cursor > 0) {
      advance();
    }
    const x = col * colW + fx;
    const y = fixed ? bodyTop + fy : bodyTop + cursor + fy;
    body.push({ page, depth: 0, x, y, node, scopes: [] });
    const jobs: Job[] = childrenOf(node)
      .slice()
      .reverse()
      .map((child) => ({
        node: child,
        // Children resolve against the placed box origin (their frames are
        // relative to the parent content box).
        ox: x,
        oy: y,
        page,
        depth: 1,
        scopes: [],
      }));
    placeTree(jobs);
    if (!fixed && !truncate) {
      cursor += fy + fh;
    }
  }

  for (let p = 0; p < pageCount; p++) {
    const stampJobs = (src: IrNode[], out: PositionedPlacement[]): void => {
      const jobs: Job[] = src
        .slice()
        .reverse()
        .map((node) => ({
          node,
          ox: 0,
          oy: 0,
          page: p,
          depth: 0,
          scopes: [],
        }));
      expandStatic(jobs, out, hiddenByVisibility);
    };
    stampJobs(headerSrc, header);
    stampJobs(footerSrc, footer);
  }

  // Page-scope buckets are complete once the body walk is done.
  sealPageBuckets(state.totals, ir);

  /** The grouped walk (WP8) — mirrors rpt-runtime-core::positioned. The
   * `selected` rows carry their source index (WP11: the walk sorts the
   * record-selection survivors). */
  function placeGroupedRepeat(
    repeatNode: IrNode,
    groups: IrGroupDef[],
    selected: { row: unknown; index: number }[],
    alias: string,
    collectionPath: string,
    stride: number,
    frame: IrFrame,
    rowChildren: IrNode[]
  ): void {
    const collectionHead = collectionPath.split(".").filter(Boolean)[0] ?? "";
    const source: TotalRowSource = {
      collectionPath,
      alias,
      collectionHead,
    };
    // Row keys per level (missing → null; two rows without the key belong to
    // the same group).
    const keys: unknown[][] = selected.map(({ row }) =>
      groups.map((g) => groupKeyValueTs(g, source, state.root, row))
    );
    // Stable sort by the key chain (levels with a declared direction only).
    const order: number[] = selected.map((_, i) => i);
    order.sort((a, b) => {
      for (let level = 0; level < groups.length; level++) {
        const dir = groups[level].sortDir ?? "asc";
        let cmp: number;
        if (dir === "desc") {
          cmp = compareKeyValuesTs(keys[b][level], keys[a][level]);
        } else if (dir === "asc") {
          cmp = compareKeyValuesTs(keys[a][level], keys[b][level]);
        } else {
          cmp = 0; // none / unknown direction: the level never reorders
        }
        if (cmp !== 0) {
          return cmp;
        }
      }
      return 0;
    });

    // One entry per level: the active key value, null when closed.
    const active: (unknown | null)[] = groups.map(() => null);
    let lastRow: unknown = null;
    let lastPosition = -1;

    const placeBand = (band: IrNode, scopeRow: unknown): void => {
      const bandFrame = frameOf(band);
      const scopes: Scope[] = scopeRow === null ? [] : [{ alias, row: scopeRow }];
      if (!hiddenByVisibility(band, scopes)) {
        const x = col * colW + bandFrame.x;
        const y = bodyTop + cursor + bandFrame.y;
        body.push({ page, depth: 0, x, y, node: band, scopes });
        const jobs: Job[] = (band.children ?? [])
          .slice()
          .reverse()
          .map((child) => ({
            node: child,
            // Band children resolve against the band box origin.
            ox: x,
            oy: y,
            page,
            depth: 1,
            scopes,
          }));
        placeTree(jobs);
      }
      cursor += bandFrame.y + bandFrame.height;
    };
    const reprintOpenHeaders = (upTo: number, scopeRow: unknown): void => {
      for (let level = 0; level < Math.min(upTo, groups.length); level++) {
        if (active[level] === null || groups[level].repeatHeader === false) {
          continue;
        }
        const band = groups[level].header;
        if (band) {
          placeBand(band, scopeRow);
        }
      }
    };

    for (const position of order) {
      const row = selected[position].row;
      const rowKeys = keys[position];
      // The first level whose key changed (or that is not open) splits.
      let split = groups.length;
      for (let level = 0; level < groups.length; level++) {
        const open = active[level];
        if (open === null || compareKeyValuesTs(open, rowKeys[level]) !== 0) {
          split = level;
          break;
        }
      }
      // Close the deeper levels: footers print innermost first.
      for (let level = groups.length - 1; level >= split; level--) {
        if (active[level] === null) {
          continue;
        }
        const band = groups[level].footer;
        if (band) {
          placeBand(band, lastRow);
        }
        active[level] = null;
      }
      // Open the changed levels: headers print outermost first (the group's
      // first row active), keep-with-next against the first row.
      for (let level = split; level < groups.length; level++) {
        const band = groups[level].header;
        if (band) {
          const bandFrame = frameOf(band);
          if (cursor + bandFrame.y + bandFrame.height + stride > bodyH && cursor > 0) {
            advance();
            reprintOpenHeaders(level, row);
          }
          placeBand(band, row);
        }
        active[level] = rowKeys[level];
      }
      // The row break test: a mid-group break re-prints the open headers.
      if (cursor + stride > bodyH && cursor > 0) {
        advance();
        reprintOpenHeaders(groups.length, row);
        if (cursor + stride > bodyH && cursor > 0) {
          advance();
        }
      }
      const x = col * colW + frame.x;
      const y = bodyTop + cursor + frame.y;
      const rowScopes: Scope[] = [{ alias, row }];
      // Page- and group-scope totals accumulate per placed row.
      observeRow(state.totals, ir, state.root, alias, row, page);
      observeGroupedRow(state.totals, ir, state.root, alias, row, groups, rowKeys);
      body.push({ page, depth: 0, x, y, node: repeatNode, scopes: rowScopes });
      const jobs: Job[] = rowChildren
        .slice()
        .reverse()
        .map((child) => ({
          node: child,
          // Row children resolve against the row box origin.
          ox: x,
          oy: y,
          page,
          depth: 1,
          scopes: rowScopes,
        }));
      placeTree(jobs);
      cursor += stride;
      lastRow = row;
      lastPosition = selected[position].index;
    }
    // Close the remaining groups: footers print innermost first.
    for (let level = groups.length - 1; level >= 0; level--) {
      if (active[level] === null) {
        continue;
      }
      const band = groups[level].footer;
      if (band) {
        placeBand(band, lastRow);
      }
      active[level] = null;
    }
    void lastPosition; // source index of the group's last row (WP11 cursor semantics)
  }

  return { header, footer, body, pageCount };
}

function mmNum(v: number): string {
  return String(v);
}

function boxStyle(ir: ProjectIR, placement: PositionedPlacement, frame: IrFrame): string {
  const m = ir.pageSetup.margins;
  // docs/FORMAT.md §Positioned layout: a child frame is relative to the parent
  // content box. A page-level box (depth 0) sits against the page content box,
  // so it carries the margin offset; a nested box lives inside its parent's
  // absolute div and keeps its own (already parent-relative) frame offsets.
  const left = placement.depth === 0 ? m.left + placement.x : frame.x;
  const top = placement.depth === 0 ? m.top + placement.y : frame.y;
  return `left:${mmNum(left)}mm;top:${mmNum(top)}mm;width:${mmNum(
    frame.width
  )}mm;height:${mmNum(frame.height)}mm;`;
}

function wrapperAttrs(placement: PositionedPlacement, kind: string, extraClass: string, style: string): string {
  return ` class="${extraClass}" data-rs-id="${escapeHtml(placement.node.id)}" data-rs-kind="${escapeHtml(
    kind
  )}" data-rs-parent="" data-rs-index="0" style="${escapeStyle(style)}"`;
}

// Renders one placement; containers stay OPEN (children nest inside by depth),
// leaves are self-contained. Returns true when a container was opened.
// Geometry follows the depth rule: depth 0 = page margins + placement, nested
// boxes = their own (parent-relative) frame offsets — docs/FORMAT.md
// §Positioned layout.
function renderPositionedItem(
  state: RenderState,
  out: string[],
  placement: PositionedPlacement
): boolean {
  const design = state.mode === "design";
  const node = placement.node;
  const frame = frameOf(node);
  // Frame geometry first, then the styleHints declarations — the same
  // concatenation the Rust runtime applies to its positioned boxes. v2 §8:
  // `truncate` declares the clip at frame.height.
  const box = boxStyle(state.ir, placement, frame);
  const hints = nodeStyleToCss(node.styleHints);
  const clip = overflowOf(node) === "truncate" ? "overflow:hidden;" : "";
  const style = `${box}${hints}${clip}`;
  const kind = node.kind;
  switch (kind) {
    case "section":
      // A div, not a <section>: the placement stream closes containers with
      // `</div>`, and the runtime renders positioned sections as divs too
      // (`rs-section` class — HTML parity with rpt-runtime-core::render).
      out.push(`<div${wrapperAttrs(placement, kind, "rs-abs rs-section", style)}>`);
      return true;
    case "repeat": {
      // The walker emits the ROW box (scope active) as the repeat placement.
      out.push(`<div${wrapperAttrs(placement, kind, "rs-abs rs-repeat-row", style)}>`);
      return true;
    }
    case "conditional": {
      const condition = node.condition;
      const label = condition ? conditionLabel(condition) : "if — unbound";
      out.push(
        `<div${wrapperAttrs(placement, kind, "rs-abs rs-conditional", style)}><div class="rs-conditional-tag">${escapeHtml(
          design ? `${label} — placeholder: children shown` : label
        )}</div>`
      );
      return true;
    }
    case "text": {
      // Rich runs (D014 / WP9, docs/FORMAT.md §Runs): spans carry the run
      // declarations; the plain `text` stays the other content shape.
      const body = node.runs
        ? runsToHtml(node.runs)
        : escapeHtml(typeof node.text === "string" ? node.text : "");
      out.push(`<p${wrapperAttrs(placement, kind, "rs-abs rs-text", style)}>${body}</p>`);
      return false;
    }
    case "image": {
      // v2 §5.6: hybrid source (data URI or asset-map path); a placement
      // without data renders the honest empty box + comment.
      const src = imageSrc(state, node);
      const imgStyle = `${style}${imageFitCss(node)};`;
      out.push(
        `<img${wrapperAttrs(placement, kind, "rs-abs rs-image", imgStyle)}${src ? ` src="${escapeHtml(src)}"` : ""}>`
      );
      if (!src) {
        out.push(
          `<!-- rpt-studio: image "${escapeHtml(node.id)}" carries no asset data; the box renders empty -->`
        );
      }
      return false;
    }
    case "table": {
      // D014 / WP9 (docs/FORMAT.md §Tables): the grid renders inside the
      // frame box; cell children evaluate with the placement scopes.
      out.push(
        `<table${wrapperAttrs(placement, kind, "rs-abs rs-table", style)}>${renderTableGrid(
          { ...state, scopes: placement.scopes },
          node
        )}</table>`
      );
      return false;
    }
    case "field": {
      const path = bindingOf(node);
      const total = state.totals.displayByNode.get(node.id);
      if (total) {
        if (design) {
          out.push(
            `<span${wrapperAttrs(placement, kind, "rs-abs rs-field rs-field--unset", style)}>{{ total: ${escapeHtml(total.id)} }}</span>`
          );
          return false;
        }
        const resolved = totalValueAt(state, total, placement.scopes, placement.page);
        if (!resolved.ok) {
          out.push(
            `<span${wrapperAttrs(placement, kind, "rs-abs rs-field rs-field--missing", style)}>—</span>`
          );
          return false;
        }
        // A total's format rides on its total's field path (WP6).
        out.push(
          `<span${wrapperAttrs(placement, kind, "rs-abs rs-field", style)}>${escapeHtml(
            applyFormat(state.ir.fields, total.fieldPath, resolved.value)
          )}</span>`
        );
        return false;
      }
      const expr = exprOf(node);
      if (expr) {
        // Script binding (D014 / WP5): evaluated on the runtime engine.
        // Script results render raw: no field format.
        if (design) {
          out.push(
            `<span${wrapperAttrs(placement, kind, "rs-abs rs-field rs-field--unset", style)}>{{ expr: ${escapeHtml(node.id)} }}</span>`
          );
          return false;
        }
        const resolved = evalExprBinding(state, expr.source);
        if (!resolved.ok) {
          out.push(
            `<span${wrapperAttrs(placement, kind, "rs-abs rs-field rs-field--missing", style)} title="${escapeHtml(
              resolved.reason
            )}">—</span>`
          );
          return false;
        }
        out.push(
          `<span${wrapperAttrs(placement, kind, "rs-abs rs-field", style)}>${escapeHtml(valueToString(resolved.value))}</span>`
        );
        return false;
      }
      if (design || !path) {
        out.push(
          `<span${wrapperAttrs(placement, kind, `rs-abs rs-field${path ? "" : " rs-field--unset"}`, style)}>{{ ${escapeHtml(
            path || "?"
          )} }}</span>`
        );
        return false;
      }
      const value = resolvePath(path, placement.scopes, state.root);
      if (value === undefined || value === null) {
        out.push(
          `<span${wrapperAttrs(placement, kind, "rs-abs rs-field rs-field--missing", style)}>—</span>`
        );
        return false;
      }
      out.push(
        `<span${wrapperAttrs(placement, kind, "rs-abs rs-field", style)}>${escapeHtml(
          applyFormat(state.ir.fields, path, value)
        )}</span>`
      );
      return false;
    }
    case "checkbox": {
      // D014 / WP10 (docs/FORMAT.md §Checkbox): the native input in the frame
      // box; the value binds like a field and must be a boolean.
      const input = (checked: boolean, unset = false) =>
        `<input type="checkbox"${wrapperAttrs(
          placement,
          kind,
          `rs-abs rs-checkbox${unset ? " rs-checkbox--unset" : ""}`,
          style
        )} disabled${checked ? " checked" : ""}>`;
      const path = bindingOf(node);
      const expr = exprOf(node);
      if (state.mode === "design") {
        out.push(input(false, true));
        return false;
      }
      if (expr) {
        const resolved = evalExprInScopes(state, expr.source, placement.scopes);
        out.push(input(resolved.ok && resolved.value === true));
        return false;
      }
      if (!path) {
        out.push(input(false, true));
        return false;
      }
      const value = resolvePath(path, placement.scopes, state.root);
      out.push(input(value === true));
      return false;
    }
    case "barcode": {
      // D014 / WP10 (docs/FORMAT.md §Barcode): the wrapper box carries the
      // frame geometry; the SVG comes from the runtime encoder (the value
      // binds like a field and must be text).
      const symbology = node.barcode?.symbology ?? "code128";
      const box = (inner: string, unset = false) =>
        `<div${wrapperAttrs(
          placement,
          kind,
          `rs-abs rs-barcode${unset ? " rs-barcode--unset" : ""}`,
          style
        )}>${inner}</div>`;
      const path = bindingOf(node);
      const expr = exprOf(node);
      if (state.mode === "design") {
        out.push(
          box(
            `<span class="rs-barcode-tag">{{ ${escapeHtml(path || "?")} · ${symbology} }}</span>`,
            true
          )
        );
        return false;
      }
      const extents = { width: frame.width, height: frame.height };
      if (expr) {
        const resolved = evalExprInScopes(state, expr.source, placement.scopes);
        out.push(box(barcodeSvg(state, resolved.ok ? resolved.value : undefined, symbology, extents)));
        return false;
      }
      if (!path) {
        out.push(box("", true));
        return false;
      }
      const value = resolvePath(path, placement.scopes, state.root);
      out.push(box(barcodeSvg(state, value, symbology, extents)));
      return false;
    }
    case "crosstab": {
      // D014 / WP10 (docs/FORMAT.md §Crosstab): the wrapper box carries the
      // frame geometry; the table comes from the runtime aggregation walk
      // (no binding — the def paths are the source).
      const box = (inner: string, unset = false) =>
        `<div${wrapperAttrs(
          placement,
          kind,
          `rs-abs rs-crosstab${unset ? " rs-crosstab--unset" : ""}`,
          style
        )}>${inner}</div>`;
      const def = node.crosstab;
      if (state.mode === "design" || !def || !def.rowKeyPath || !def.colKeyPath) {
        out.push(
          box(
            `<span class="rs-crosstab-tag">{{ ${escapeHtml(def?.rowKeyPath || "?")} × ${escapeHtml(def?.colKeyPath || "?")} · ${escapeHtml(def?.agg ?? "sum")} }}</span>`,
            true
          )
        );
        return false;
      }
      out.push(box(crosstabHtml(state, node.id)));
      return false;
    }
    case "chart": {
      // D014 / WP10 (docs/FORMAT.md §Chart): the wrapper box carries the
      // frame geometry; the SVG comes from the runtime aggregation walk
      // (no binding — the def paths are the source).
      const box = (inner: string, unset = false) =>
        `<div${wrapperAttrs(
          placement,
          kind,
          `rs-abs rs-chart${unset ? " rs-chart--unset" : ""}`,
          style
        )}>${inner}</div>`;
      const def = node.chart;
      if (state.mode === "design" || !def || !def.categoryPath || !def.series.length) {
        out.push(
          box(
            `<span class="rs-chart-tag">{{ ${escapeHtml(def?.kind ?? "?")} · ${escapeHtml(def?.categoryPath || "?")} }}</span>`,
            true
          )
        );
        return false;
      }
      out.push(box(chartSvg(state, node.id)));
      return false;
    }
  }
}

// Positioned IR → HTML: one absolute page box per page; depth-first placements
// rebuild the box tree by nesting on depth (same contract as the Rust runtime).
export function renderPositionedToHtml(ir: ProjectIR, options: RenderOptions = {}): string {
  const state: RenderState = {
    ir,
    mode: options.mode ?? "design",
    scopes: [],
    root: options.sample,
    assets: options.assets ?? {},
    totals: buildTotalsState(ir, options.sample),
  };
  const pages = paginatePositioned(ir, state);
  const { w: pageW, h: pageH } = pageMm(ir);
  const out: string[] = [];
  for (let page = 0; page < pages.pageCount; page++) {
    out.push(
      `<section class="rs-page" data-rs-page="${page + 1}" style="width:${mmNum(pageW)}mm;height:${mmNum(
        pageH
      )}mm">`
    );
    const items = [...pages.header, ...pages.footer, ...pages.body].filter((p) => p.page === page);
    const open: number[] = [];
    for (const placement of items) {
      while (open.length && open[open.length - 1] >= placement.depth) {
        open.pop();
        out.push("</div>");
      }
      if (renderPositionedItem(state, out, placement)) {
        open.push(placement.depth);
      }
    }
    while (open.length) {
      open.pop();
      out.push("</div>");
    }
    out.push("</section>");
  }
  return out.join("\n");
}
