// The v2 document model (docs/formats/ir-schema-v2.json, docs/formats/rpts-v2.md).
//
// This module is the TypeScript mirror of `crates/rpt-core/src/v2/types.rs`:
// the v0/v1 side tables are gone — `data`, `repeat`, `condition`, `hideWhen` and
// `totalId` live on the node, `layout` is explicit, the grid is a checked
// projection of `frame`, and images carry a hybrid `source` (relative path or
// `data:` URI). The extension host migrates/validates/writes through the Rust
// core facade (`coreWasm.ts`); this file only describes the shape and the pure
// grid helpers shared by the host and the canvas.
export type IrFieldType = "string" | "number" | "date" | "boolean";

// The value class a format applies to (WP6, EXECUTIVE-PLAN §3.5): number, date,
// boolean — strings have no formatting.
export type IrFormatKind = "number" | "date" | "boolean";

// Display format of a field value over the closed token grammar
// (docs/FORMAT.md §Formatting): number patterns like `#,##0.00` with optional
// `'literal'` prefix/suffix, `%` and a `;negative` section; date tokens
// yyyy/yy/MMMM/MMM/MM/M/dddd/ddd/dd/d/HH/hh/mm/m/ss/s/a; boolean tokens
// trueFalse|yesNo|onOff|oneZero|tF|yN. `suppressIfZero` renders the empty
// string for a zero magnitude; `reverseSign` flips the displayed sign (PR4).
export interface IrFieldFormat {
  kind: IrFormatKind;
  pattern: string;
  suppressIfZero?: boolean;
  reverseSign?: boolean;
}

export interface IrField {
  path: string;
  type: IrFieldType;
  label?: string;
  /** Human/AI-facing field description (v2 §9). */
  description?: string;
  /** References a `dataSources[].id` (validated by the core). */
  sourceId?: string;
  /** Absolute leaf path inside the source's model (D019, §9.1):
   * dot-separated segments, `@attr`/`#text` included. Requires `sourceId`. */
  modelPath?: string;
  /** Display format (WP6, EXECUTIVE-PLAN §3.5); absent = the raw value renders. */
  format?: IrFieldFormat;
  /** Parameter prompt text (the string a host shows when asking for a value). */
  prompt?: string;
  /** Parameter default value (scalar). */
  default?: string | number | boolean;
  /** Parameter accepts multiple values (binds as an array). */
  multi?: boolean;
}

/** The closed model-kind set (D019, §9.1): an unknown value is a hard read
 * error, never a silent fallback. */
export type IrModelKind =
  | "object"
  | "array"
  | "string"
  | "number"
  | "date"
  | "boolean"
  | "mixed";

/** One declarative model segment (D019, §9.1): `object` carries non-empty
 * `children`, `array` carries `item`, leaves carry neither; sibling names are
 * unique; depth <= 32. */
export interface IrModelNode {
  /** Segment name (no dots); `@attr`/`#text` are the XML segments. */
  name: string;
  kind: IrModelKind;
  label?: string;
  description?: string;
  /** Leaf value may be null/absent (leaves only). */
  nullable?: boolean;
  /** Free-form provenance (JSON Pointer or XPath). */
  sourcePath?: string;
  /** object only: the named members. */
  children?: IrModelNode[];
  /** array only: the element shape. */
  item?: IrModelNode;
}

/** The neutral, inert data model of one source (D019, §9.1): shape only,
 * never values; opens no connection and executes no query (D006/D010). */
export interface IrDataModel {
  /** Model contract version (this version writes 1). */
  version: number;
  root: IrModelNode;
}

/** A declarative data source (v2 §9): documentation only, never executed. */
export interface IrDataSource {
  id: string;
  kind: string;
  description?: string;
  query?: string;
  /** Project-shared model reference (D021): mutually exclusive with inline `model`. */
  modelRef?: string;
  /** The neutral data model (D019, §9.1); absent = no model. */
  model?: IrDataModel;
}

export interface IrMargins {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export type IrPageSize = "A4" | "A5" | "Letter" | "Legal" | { width: number; height: number };

export interface IrPageSetup {
  size: IrPageSize;
  margins: IrMargins;
  /** Positioned layout only: page columns, interpreted by the paginator. */
  columns?: number;
  /** Positioned layout only: the AI-facing X-axis grid (v2 §7). */
  grid?: { columns: number };
  runningHeader?: string;
  runningFooter?: string;
  showPageNumbers?: boolean;
}

// Layout model (docs/FORMAT.md §Positioned layout, v2 §3): v2 decouples the
// placement model from `schemaVersion`; `flow` chunks via Paged.js, `positioned`
// carries a frame on every node and the runtime paginates it.
export type IrLayout = "flow" | "positioned";

export interface IrFrame {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Grid intent (v2 §7): `col ≥ 0`, `span ≥ 1`, `col + span ≤ columns`. */
export interface IrGridRef {
  col: number;
  span: number;
}

/** Section role (v2 §6). `pageHeader`/`pageFooter` are behavioral; the others
 * are inert provenance (outline labels only, never evaluation semantics). */
export type IrRole =
  | "pageHeader"
  | "pageFooter"
  | "reportHeader"
  | "reportFooter"
  | "groupHeader"
  | "groupFooter"
  | "detail"
  | (string & {});

/** Explicit placement behavior (v2 §8); absent keys use the v1 defaults. */
export type IrOverflow = "wrap" | "truncate" | (string & {});
export type IrAnchor = "float" | "fixed" | (string & {});

export interface IrBehavior {
  overflow?: IrOverflow;
  anchor?: IrAnchor;
}

// Rich runs (D014 / WP9 + PR2, docs/FORMAT.md §Runs): the alternative content
// shape of a text node — `text` (plain) or non-empty `runs`, never both. A run
// whose text is exactly "\n" is the line break. A run is literal xor dynamic
// (`fieldPath`/`expr` resolved inline); `paragraph` starts a paragraph. The
// closed run-style grammar: fontFamily, fontSize (pt), bold, italic,
// underline, strike, color, letterSpacing (mm).
export interface IrRunStyle {
  fontFamily?: string;
  fontSize?: number; // pt
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  /** Strikethrough (PR2: the Crystal run grammar). */
  strike?: boolean;
  color?: string;
  /** Extra tracking in mm (PR2: the Crystal character spacing). */
  letterSpacing?: number;
}

/** Paragraph line spacing (PR2): exactly one of `multiple` (a ratio of the
 * natural line height) or `exact` (a fixed pitch in mm). */
export interface IrLineSpacing {
  multiple?: number;
  exact?: number; // mm
}

/** Paragraph indents (PR2), mm; `firstLine` may be negative (hanging). */
export interface IrParagraphIndent {
  left?: number;
  right?: number;
  firstLine?: number;
}

/** The paragraph attributes that start at one run (PR2, docs/FORMAT.md §Runs):
 * line spacing and indents. */
export interface IrParagraphStyle {
  lineSpacing?: IrLineSpacing;
  indent?: IrParagraphIndent;
}

/** One rich run: literal text xor an inline `fieldPath`/`expr` binding, plus
 * the closed run style and the optional paragraph attributes that start at
 * this run (the first run after a `"\n"` break). */
export interface IrTextRun {
  text?: string;
  style?: IrRunStyle;
  fieldPath?: string;
  expr?: IrExpr;
  paragraph?: IrParagraphStyle;
}

// Table grid (D014 / WP9, docs/FORMAT.md §Tables): columns in mm, rows of
// spanned cells; cell subtrees are full nodes.
export interface IrTableCell {
  children: IrNode[];
  colSpan?: number;
  rowSpan?: number;
  styleHints?: IrNodeStyle;
}

export interface IrTableRow {
  cells: IrTableCell[];
}

export interface IrTableDef {
  columns: number[];
  rows: IrTableRow[];
}

// One border side; `width` in pt (print convention, like fontSize), `color` in
// CSS syntax (absent = currentColor).
export interface IrBorderSide {
  width?: number;
  style?: "solid" | "dashed" | "dotted" | "double";
  color?: string;
}

// The closed style struct on every node (WP6, EXECUTIVE-PLAN §3.5) - never a
// free map: unknown keys fail the read, and the retired sinks (`margin*`,
// `width`, `display`) are hard errors (docs/FORMAT.md §styleHints). Lengths:
// fontSize and border widths in pt; letterSpacing and padding in mm. Colors are
// CSS color strings as authored. `keepWithNext` is structural (the canvas
// keep-together wrapper), not a CSS declaration.
export interface IrNodeStyle {
  fontFamily?: string;
  fontSize?: number; // pt
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  /** CSS `text-transform`: casing applied to the rendered words. */
  textTransform?: "uppercase" | "lowercase" | "capitalize";
  color?: string;
  background?: string;
  borderTop?: IrBorderSide;
  borderRight?: IrBorderSide;
  borderBottom?: IrBorderSide;
  borderLeft?: IrBorderSide;
  padding?: { top?: number; right?: number; bottom?: number; left?: number }; // mm
  hAlign?: "left" | "center" | "right" | "justify";
  vAlign?: "top" | "middle" | "bottom";
  letterSpacing?: number; // mm
  lineHeight?: number; // ratio of font size
  breakBefore?: "page" | "avoid";
  breakAfter?: "page" | "avoid";
  keepWithNext?: boolean;
  /** PR3 grow-to-fit (positioned): the runtime measures the content and grows
   * the frame downward; following body siblings/rows shift. */
  canGrow?: boolean;
  /** PR3 rotated text (positioned text/field leaves): 0 | 90 | 180 | 270. */
  textRotation?: 0 | 90 | 180 | 270;
  /** PR3 drop-shadow preset (positioned): 1.5 mm offset, 35% black. */
  dropShadow?: boolean;
  /** PR3 corner radius in mm (positioned). */
  cornerRadius?: number;
}

export type IrCheckboxDef = Record<string, never>;

/** The closed barcode symbology set (D014 / WP10, docs/FORMAT.md §Barcode). */
export type IrBarcodeSymbology = "code128" | "code39" | "ean13" | "qr";

export type IrBarcodeDef = { symbology: IrBarcodeSymbology };

/** The closed crosstab aggregation set (D014 / WP10, docs/FORMAT.md §Crosstab)
 * — the finalizable `TotalKind` values (running kinds never finalize a cell). */
export type IrCrosstabAgg =
  | "sum"
  | "count"
  | "countDistinct"
  | "avg"
  | "min"
  | "max"
  | "stDev"
  | "stDevP"
  | "var"
  | "varP";

export type IrCrosstabTotals = { perRow?: boolean; perColumn?: boolean };

/** The closed crosstab def (D014 / WP10, docs/FORMAT.md §Crosstab): one row
 * key, one column key, one measure, one aggregation; the matrix aggregates at
 * render time over the row source (never stored on the node). The import-only
 * knobs (grid / empty suppression) are not editable in the designer MVP. */
export type IrCrosstabDef = {
  rowKeyPath: string;
  colKeyPath: string;
  measurePath: string;
  agg: IrCrosstabAgg;
  totals?: IrCrosstabTotals;
  grid?: boolean;
  suppressEmptyRows?: boolean;
  suppressEmptyColumns?: boolean;
  /** Multi-level row keys (D018 / CE3): the complete level list; the first
   * entry equals `rowKeyPath`. Absent = the single `rowKeyPath` level. */
  rowKeys?: string[];
  /** Multi-level column keys, same rule as `rowKeys`. */
  colKeys?: string[];
};

/** The closed gauge kind set (D018 / CE3, docs/FORMAT.md §Gauge). */
export type IrGaugeKind = "arc" | "linear";

export type IrGaugeBand = { from: number; to: number; color: string };

/** The closed gauge def: one value path on a declared scale. The value
 * resolves per placement; the scale and bands are authoring constants. */
export type IrGaugeDef = {
  kind: IrGaugeKind;
  valuePath: string;
  min: number;
  max: number;
  bands?: IrGaugeBand[];
  label?: string;
};

/** The closed sparkline kind set (D018 / CE3, docs/FORMAT.md §Sparkline). */
export type IrSparklineKind = "line" | "bar";

/** The closed sparkline def: one compact series over the row source. */
export type IrSparklineDef = {
  kind: IrSparklineKind;
  categoryPath: string;
  valuePath: string;
  agg: IrCrosstabAgg;
  markers?: boolean;
};

/** The closed map def (D018 / CE3, docs/FORMAT.md §Map): a choropleth over a
 * host-supplied GeoJSON feature collection (the geometry is host data). */
export type IrMapDef = {
  regionsPath: string;
  namePath: string;
  valuePath: string;
  geometryPath: string;
  palette?: string[];
  legend?: boolean;
};

/** The closed chart kind set (D014 / WP10, docs/FORMAT.md §Chart) — a source
 * chart outside it stays an `Open` ledger row at import. */
export type IrChartKind = "bar" | "line" | "pie";

/** One chart series (D014 / WP10, docs/FORMAT.md §Chart): the value path plus
 * its per-category aggregation (the finalizable `TotalKind` values). */
export type IrChartSeries = { path: string; agg: IrCrosstabAgg };

/** The closed chart def (D014 / WP10, docs/FORMAT.md §Chart): one kind, one
 * category path, the value series; the points aggregate at render time over
 * the row source (never stored on the node). Not editable beyond the def
 * members in the designer MVP. */
export type IrChartDef = {
  kind: IrChartKind;
  categoryPath: string;
  series: IrChartSeries[];
  /** Explicit empty chart (D018 / CE6): the source carried no definition. */
  empty?: boolean;
};

export interface IrExpr {
  lang: string;
  source: string;
}

/**
 * `node.data` (v2 §5.1): exactly one data source — `fieldPath` xor `expr`.
 * The v1 `bindings[]` registry is gone.
 */
export interface IrNodeData {
  fieldPath?: string;
  expr?: IrExpr;
}

export type IrSortDir = "asc" | "desc" | "none" | (string & {});

/** The group union rule (D018 / CE3, docs/FORMAT.md §Groups). */
export type IrGroupUnion = "none" | "withFirstDetail" | "onEveryPage";

/** Calendar-period bucketing of a group key (PR5, docs/FORMAT.md §Groups). */
export type IrGroupPeriod = "day" | "week" | "month" | "quarter" | "year";

export interface IrGroupDef {
  /** Unique within the repeat (`^[A-Za-z0-9_-]+$`). */
  id: string;
  /** Row-relative key path (same head rules as totals[].fieldPath). */
  keyPath: string;
  /** Bucket the key value by a calendar period before sorting/breaking. */
  period?: IrGroupPeriod;
  /** Row ordering the paginator applies before breaking (default asc). */
  sortDir: IrSortDir;
  /** Re-print the header when the group continues on the next page. */
  repeatHeader?: boolean;
  /** The whole instance stays on one page where it fits (D018 / CE3). */
  keepTogether?: boolean;
  /** At most this many instances of the group per page (absent = unlimited). */
  visibleGroupsPerPage?: number;
  /** Every instance starts on a new page. */
  startNewPage?: boolean;
  /** The group union rule. */
  union?: IrGroupUnion;
  /** Minimum remaining page body (mm) required to open the instance. */
  minHeightToStartNewPage?: number;
  /** Restart the displayed page number at each instance. */
  resetPageNumber?: boolean;
  /** Band printed when the group opens (section node, repeat-box-relative). */
  header?: IrNode;
  /** Band printed when the group closes. */
  footer?: IrNode;
}

/** `node.repeat` (v2 §5.5): the iteration source, evaluated groups and row filter. */
export interface IrRepeatSpec {
  collectionPath: string;
  alias: string;
  groups?: IrGroupDef[];
  filter?: IrExpr;
}

// The `(string & {})` arm keeps completion for the known operators while tolerating
// operators written by newer producers (additive enum values, same schemaVersion):
// consumers apply the documented fallback, never hard-fail on same-version files.
export type IrConditionOperator = "truthy" | "falsy" | "equals" | "notEquals" | (string & {});

/** `node.condition` (v2 §5.2): the declarative conditional guard. */
export interface IrConditionSpec {
  fieldPath: string;
  operator: IrConditionOperator;
  value?: string | number | boolean;
}

/** `node.image` (v2 §5.6): a relative path or a `data:` URI. */
export type IrImageFit = "contain" | "cover" | "fill" | (string & {});

export interface IrImageSpec {
  /** Static source: a relative path or a `data:` URI. Exactly one of
   * `source`/`path`. */
  source?: string;
  /** Data-bound source (D018 / CE3): the data path resolving to the image
   * value per row (a blob field). */
  path?: string;
  fit?: IrImageFit;
}

/** One conditional-style rule (PR5, docs/FORMAT.md §Conditional styles): where
 * `condition` evaluates truthy, `style` overlays the node's `styleHints`. */
export interface IrStyleWhenRule {
  condition: IrExpr;
  style: IrNodeStyle;
}

export type IrNode = {
  id: string;
  kind:
    | "section"
    | "text"
    | "field"
    | "repeat"
    | "conditional"
    | "image"
    | "table"
    | "checkbox"
    | "barcode"
    | "crosstab"
    | "chart"
    | "gauge"
    | "sparkline"
    | "map";
  /** Human/AI-facing display name (outline, props, semantic views). */
  label?: string;
  /** Free annotation channel (typically AI-to-AI editing guidance). */
  notes?: string;
  text?: string;
  /** Rich runs (D014 / WP9, docs/FORMAT.md §Runs) — the text node's
   * alternative content shape (exactly one of `text`/`runs`). */
  runs?: IrTextRun[];
  /** Table grid (D014 / WP9, docs/FORMAT.md §Tables) — table nodes only. */
  table?: IrTableDef;
  /** Checkbox definition (D014 / WP10, docs/FORMAT.md §Checkbox) — checkbox
   * nodes only; the boolean value resolves through `data`. */
  checkbox?: IrCheckboxDef;
  /** Barcode definition (D014 / WP10, docs/FORMAT.md §Barcode) — barcode
   * nodes only; the closed symbology + the data-resolved value. */
  barcode?: IrBarcodeDef;
  /** Crosstab definition (D014 / WP10, docs/FORMAT.md §Crosstab) — crosstab
   * nodes only; the closed pivot shape, matrix aggregated at render time. */
  crosstab?: IrCrosstabDef;
  /** Chart definition (D014 / WP10, docs/FORMAT.md §Chart) — chart nodes
   * only; the closed shape, points aggregated at render time. */
  chart?: IrChartDef;
  /** Gauge definition (D018 / CE3, docs/FORMAT.md §Gauge) — gauge nodes only. */
  gauge?: IrGaugeDef;
  /** Sparkline definition (D018 / CE3, docs/FORMAT.md §Sparkline) — sparkline
   * nodes only. */
  sparkline?: IrSparklineDef;
  /** Map definition (D018 / CE3, docs/FORMAT.md §Map) — map nodes only. */
  map?: IrMapDef;
  children?: IrNode[];
  /** Closed style struct (WP6, EXECUTIVE-PLAN §3.5) — never a free map. */
  styleHints?: IrNodeStyle;
  /** Positioned layout only: the placement box in mm (the rendering truth). */
  frame?: IrFrame;
  /** Positioned layout only: the checked grid intent (v2 §7). */
  gridRef?: IrGridRef;
  /** Section role (v2 §6): positioned sections only. */
  role?: IrRole;
  /** Positioned layout only: explicit placement behavior (v2 §8). */
  behavior?: IrBehavior;
  /** Visibility guard (v2 §5.3): absent = visible, `null` = unlowered guard
   * (hidden), `{lang, source}` = suppress-truthy evaluation. */
  hideWhen?: IrExpr | null;
  /** Conditional styles (PR5, docs/FORMAT.md §Conditional styles): ordered
   * `{condition, style}` rules; the first truthy rule overlays `styleHints`. */
  styleWhen?: IrStyleWhenRule[];
  /** The node's data source (field/checkbox/barcode). */
  data?: IrNodeData;
  /** Field only: this node displays the named total (and carries no data). */
  totalId?: string;
  repeat?: IrRepeatSpec;
  condition?: IrConditionSpec;
  image?: IrImageSpec;
};

// Loss ledger (D014, docs/LOSS-MAP.md). Only open/outOfScope entries exist — a
// closed construct is in the IR and produces no entry at all. `nodeIds` is a
// jump hint that may dangle; node deletion never touches the ledger.
export type IrLossStatus = "open" | "outOfScope";

export interface IrLossEntry {
  catalogId: string;
  status: IrLossStatus;
  sourceRef: string;
  occurrenceId: string;
  message?: string;
  payload?: string;
  nodeIds: string[];
}

export interface IrLossDecision {
  occurrenceId: string;
  catalogId: string;
  sourceRef: string;
  patch: unknown;
}

// Totals (D014 / WP4, docs/FORMAT.md §Totals): computed aggregates displayed on
// field nodes via their own `totalId` (v2 §5.1 — the v1 `nodeIds` registry is
// gone). The kind list is fixed; unknown kinds are tolerated as additive enum
// values (documented fallback, never a hard failure).
export type IrTotalKind =
  | "sum"
  | "count"
  | "countDistinct"
  | "avg"
  | "min"
  | "max"
  | "stDev"
  | "stDevP"
  | "var"
  | "varP"
  | "runningValue"
  | "rowNumber"
  | (string & {});

export type IrTotalScope = "report" | "group" | "page" | (string & {});

export interface IrTotal {
  id: string;
  kind: IrTotalKind;
  fieldPath: string;
  scope: IrTotalScope;
  /** group scope only: the key path whose change resets the bucket. */
  resetOn?: string;
}

export interface ProjectIR {
  /** Informational schema URL (v2 §4); producers always write it. */
  "$schema"?: string;
  schemaVersion: "2";
  /** Explicit placement model (v2 §3 decouples it from the version). */
  layout: IrLayout;
  meta: {
    name: string;
    description?: string;
    version?: string;
    author?: string;
    /** The importer that produced the file (D014 / WP12) — the loss panel's
     * importer filter reads it; absent for hand-written files. */
    importer?: string;
  };
  pageSetup: IrPageSetup;
  /** Declarative, inert data contract (v2 §9): documentation only. */
  dataSources: IrDataSource[];
  fields: IrField[];
  document: IrNode;
  totals: IrTotal[];
  /** First-class variables (D018 / CE3, docs/FORMAT.md §Variables). */
  variables?: IrVariable[];
  losses: IrLossEntry[];
  decisions: IrLossDecision[];
}

/** One first-class variable (D018 / CE3): a named, executable value with an
 * explicit instance scope. Every declaration executes, used or not. */
export type IrVariableScope = "report" | "group" | "row";

export interface IrVariable {
  id: string;
  name: string;
  expr: IrExpr;
  scope: IrVariableScope;
  initial?: unknown;
  /** group: a groups[].keyPath; row: a repeat alias or collection head. */
  resetOn?: string;
}

export const SCHEMA_VERSION = "2";
/** Canonical schema URL written by producers (rpts-v2 §4, informational). */
export const SCHEMA_URL =
  "https://raw.githubusercontent.com/fatterdev/rpt-studio/main/docs/formats/ir-schema-v2.json";

export const ROOT_NODE_ID = "root";
// Format identity: workspace project files are `.rpts` (docs/FORMAT.md). The
// pre-rename name stays readable for old workspaces (see irStore.loadIr).
export const IR_FILENAME = "report.rpts";
export const LEGACY_IR_FILENAME = "report.rptstudio.json";

/** The D015 §13 create-report defaults: A4, 20 mm margins, 12-column grid. */
export function defaultPageSetup(): IrPageSetup {
  return {
    size: "A4",
    margins: { top: 20, right: 20, bottom: 20, left: 20 },
    grid: { columns: 12 },
  };
}

export function blankIr(): ProjectIR {
  const frame: IrFrame = { x: 0, y: 0, width: 170, height: 257 };
  return {
    "$schema": SCHEMA_URL,
    schemaVersion: SCHEMA_VERSION,
    layout: "positioned",
    meta: { name: "Untitled report" },
    pageSetup: defaultPageSetup(),
    dataSources: [],
    fields: [],
    document: {
      id: ROOT_NODE_ID,
      kind: "section",
      frame: { ...frame },
      children: [{ id: "section-1", kind: "section", frame: { ...frame }, children: [] }],
    },
    totals: [],
    losses: [],
    decisions: [],
  };
}

/** Every node the document owns, in document order: the tree, table-cell
 * subtrees and repeat group bands (the same walk `Node::for_each_node` does). */
export function walkNodes(ir: ProjectIR, visit: (node: IrNode) => void): void {
  const walk = (node: IrNode): void => {
    visit(node);
    for (const child of node.children ?? []) {
      walk(child);
    }
    if (node.table) {
      for (const row of node.table.rows) {
        for (const cell of row.cells) {
          for (const child of cell.children) {
            walk(child);
          }
        }
      }
    }
    for (const group of node.repeat?.groups ?? []) {
      for (const band of [group.header, group.footer]) {
        if (band) {
          walk(band);
        }
      }
    }
  };
  walk(ir.document);
}

/** The inline field path of a value-bearing leaf (v2 §5.1). */
export function nodeFieldPath(node: IrNode): string | undefined {
  return node.data?.fieldPath;
}

/** The inline lowered script of a value-bearing leaf (v2 §5.1). */
export function nodeExpr(node: IrNode): IrExpr | undefined {
  return node.data?.expr;
}

/** Visibility state (v2 §5.3): absent = visible, `null` = unlowered guard
 * (hidden), an expression = evaluated suppress-truthy. */
export function nodeHasGuard(node: IrNode): "none" | "hidden" | "guard" {
  if (node.hideWhen === undefined) {
    return "none";
  }
  return node.hideWhen === null ? "hidden" : "guard";
}

// ── grid helpers (v2 §7) ─────────────────────────────────────────────────────
// Exact mirrors of `rpt-core::units` + `rpt-core::v2::grid`: integer
// micrometres all the way, then millimetres at 3 decimals. The core owns the
// authoritative derivation (validation); this mirror only feeds interactive
// ops, so the formula must stay identical.

export function mmToUm(mm: number): number {
  return Math.round(mm * 1000);
}

export function umToMm(um: number): number {
  return um / 1000;
}

/** `round(parentWidthUm × index / columns)` in integer arithmetic (half away
 * from zero, exactly like `rpt_core::v2::grid::derive_grid_um`). */
export function deriveGridUm(parentWidthUm: number, index: number, columns: number): number {
  const numerator = parentWidthUm * index;
  const denominator = columns;
  const rounded =
    numerator >= 0
      ? Math.trunc((numerator + Math.floor(denominator / 2)) / denominator)
      : Math.trunc((numerator - Math.floor(denominator / 2)) / denominator);
  return rounded;
}

/** The expected `frame.x`/`frame.width` (mm) of a grid ref. */
export function gridFrameFromRef(
  parentWidthUm: number,
  gridRef: IrGridRef,
  columns: number
): { x: number; width: number } {
  return {
    x: umToMm(deriveGridUm(parentWidthUm, gridRef.col, columns)),
    width: umToMm(deriveGridUm(parentWidthUm, gridRef.span, columns)),
  };
}

const PAGE_SIZE_MM: Record<string, [number, number]> = {
  A4: [210, 297],
  A5: [148, 210],
  Letter: [215.9, 279.4],
  Legal: [215.9, 355.6],
};

/** The page content box in millimetres (page size − margins), at the 3-decimal
 * quantum. Positioned documents use it as the root document frame. */
export function pageContentSizeMm(setup: IrPageSetup): { width: number; height: number } {
  const [pageWidth, pageHeight] =
    typeof setup.size === "string"
      ? PAGE_SIZE_MM[setup.size] ?? PAGE_SIZE_MM.A4
      : [setup.size.width, setup.size.height];
  return {
    width: umToMm(
      mmToUm(pageWidth) - mmToUm(setup.margins.left) - mmToUm(setup.margins.right)
    ),
    height: umToMm(
      mmToUm(pageHeight) - mmToUm(setup.margins.top) - mmToUm(setup.margins.bottom)
    ),
  };
}

/** The page content box width in micrometres (page width − left/right margins). */
export function pageContentWidthUm(setup: IrPageSetup): number {
  return mmToUm(pageContentSizeMm(setup).width);
}

/**
 * Keeps the positioned root frame coherent with the page box when the page
 * size/margins change (rpts-v2 §2.1/§7: the root frame is the content box).
 * A full-page child section that matched the previous box follows it — the
 * blank document's section — while custom author geometry is left untouched.
 */
export function syncRootFrameToPage(
  ir: ProjectIR,
  previous: { width: number; height: number }
): void {
  if (ir.layout !== "positioned" || !ir.document.frame) {
    return;
  }
  const next = pageContentSizeMm(ir.pageSetup);
  if (previous.width === next.width && previous.height === next.height) {
    return;
  }
  ir.document.frame = { x: 0, y: 0, width: next.width, height: next.height };
  for (const child of ir.document.children ?? []) {
    const frame = child.frame;
    if (
      frame &&
      frame.x === 0 &&
      frame.y === 0 &&
      frame.width === previous.width &&
      frame.height === previous.height
    ) {
      child.frame = { ...frame, x: 0, y: 0, width: next.width, height: next.height };
    }
  }
}

/** A node's content box width in micrometres: `frame.width` minus horizontal
 * padding (v2 §7). `undefined` for a flow node (no frame). */
export function nodeContentWidthUm(node: IrNode): number | undefined {
  if (!node.frame) {
    return undefined;
  }
  const padding = node.styleHints?.padding;
  return (
    mmToUm(node.frame.width) -
    mmToUm(padding?.left ?? 0) -
    mmToUm(padding?.right ?? 0)
  );
}

/** A node's content box width in millimetres (see `nodeContentWidthUm`). */
export function nodeContentWidthMm(node: IrNode): number | undefined {
  const um = nodeContentWidthUm(node);
  return um === undefined ? undefined : umToMm(um);
}

/** The parent content-box width a node's `gridRef` derives from (v2 §7):
 * the page content box for the document root, `parent.frame.width` minus
 * padding for nested nodes, and the exact cell content width (columns minus
 * cell padding) for table-cell children. `undefined` when the parent has no
 * frame/valid cell placement - grid edits then fail validation. */
export function parentContentWidthUm(ir: ProjectIR, nodeId: string): number | undefined {
  const walk = (node: IrNode, parentWidthUm: number | undefined): number | undefined => {
    if (node.id === nodeId) {
      return parentWidthUm;
    }
    const contentWidth = nodeContentWidthUm(node);
    for (const child of node.children ?? []) {
      const found = walk(child, contentWidth);
      if (found !== undefined) {
        return found;
      }
    }
    if (node.table) {
      const cellWidths = tableCellContentWidthsUm(node.table);
      for (let rowIndex = 0; rowIndex < node.table.rows.length; rowIndex += 1) {
        const row = node.table.rows[rowIndex];
        for (let cellIndex = 0; cellIndex < row.cells.length; cellIndex += 1) {
          const width = cellWidths[rowIndex]?.[cellIndex];
          for (const child of row.cells[cellIndex].children) {
            const found = walk(child, width);
            if (found !== undefined) {
              return found;
            }
          }
        }
      }
    }
    for (const group of node.repeat?.groups ?? []) {
      for (const band of [group.header, group.footer]) {
        if (band) {
          const found = walk(band, contentWidth);
          if (found !== undefined) {
            return found;
          }
        }
      }
    }
    return undefined;
  };
  return walk(ir.document, pageContentWidthUm(ir.pageSetup));
}

/** Cell content widths in document order (`undefined` when the placement is
 * invalid — collision/overflow), mirroring `Validator::check_table`. */
function tableCellContentWidthsUm(
  table: IrTableDef
): (number | undefined)[][] {
  const occupied = new Set<string>();
  const widths: (number | undefined)[][] = [];
  const columnCount = table.columns.length;
  table.rows.forEach((row, rowIndex) => {
    let column = 0;
    const rowWidths: (number | undefined)[] = [];
    for (const cell of row.cells) {
      while (occupied.has(`${rowIndex},${column}`)) {
        column += 1;
      }
      const colSpan = cell.colSpan ?? 1;
      const rowSpan = cell.rowSpan ?? 1;
      const fits = colSpan >= 1 && column + colSpan <= columnCount;
      if (!fits) {
        rowWidths.push(undefined);
        continue;
      }
      const cellWidth = table.columns
        .slice(column, column + colSpan)
        .reduce((sum, mm) => sum + mmToUm(mm), 0);
      const padding = cell.styleHints?.padding;
      const contentWidth =
        cellWidth - mmToUm(padding?.left ?? 0) - mmToUm(padding?.right ?? 0);
      rowWidths.push(contentWidth);
      const rowLimit = Math.min(rowSpan, table.rows.length - rowIndex);
      for (let deltaRow = 0; deltaRow < rowLimit; deltaRow += 1) {
        for (let deltaCol = 0; deltaCol < colSpan; deltaCol += 1) {
          occupied.add(`${rowIndex + deltaRow},${column + deltaCol}`);
        }
      }
      column += colSpan;
    }
    widths.push(rowWidths);
  });
  return widths;
}

// Coerce the designer's text input into the declared field's type so equals/notEquals
// emit correctly typed literals in the exporters (Razor `10m`, not `"10"`). Undeclared
// paths stay strings — declare the field in `fields[]` for typed values.
export function coerceConditionValue(
  raw: unknown,
  fieldPath: string,
  fields?: IrField[]
): string | number | boolean {
  if (typeof raw === "number" || typeof raw === "boolean") {
    return raw;
  }
  const text = typeof raw === "string" ? raw : "";
  const declared = fields?.find((f) => f.path === fieldPath);
  if (declared?.type === "number") {
    const parsed = Number(text.trim());
    if (Number.isFinite(parsed)) {
      return parsed;
    }
  }
  if (declared?.type === "boolean" && (text === "true" || text === "false")) {
    return text === "true";
  }
  return text;
}

// Page-template tokens (FORMAT.md): `{page}` / `{pages}` inside running
// header/footer templates become `counter(page)` / `counter(pages)` in the
// @page margin boxes. Anything else stays literal text.
function marginBoxContent(template: string): string {
  const parts = template.split(/(\{page\}|\{pages\})/g);
  const rendered = parts
    .filter((p) => p !== "")
    .map((p) => (p === "{page}" ? "counter(page)" : p === "{pages}" ? "counter(pages)" : JSON.stringify(p)))
    .join(" ");
  return rendered || '""';
}

// pageSetup → @page CSS consumed by the Paged.js preview (and later by exporters).
export function pageSetupCss(setup: IrPageSetup): string {
  const size = typeof setup.size === "string" ? setup.size : `${setup.size.width}mm ${setup.size.height}mm`;
  const m = setup.margins;
  let css = `@page {\n  size: ${size};\n  margin: ${m.top}mm ${m.right}mm ${m.bottom}mm ${m.left}mm;\n`;
  if (setup.runningHeader) {
    css += `  @top-center { content: ${marginBoxContent(setup.runningHeader)}; font-size: 9pt; color: #444; }\n`;
  }
  if (setup.runningFooter) {
    css += `  @bottom-center { content: ${marginBoxContent(setup.runningFooter)}; font-size: 9pt; color: #444; }\n`;
  }
  if (setup.showPageNumbers) {
    css += `  @bottom-right { content: counter(page) " / " counter(pages); font-size: 9pt; color: #444; }\n`;
  }
  css += `}`;
  return css;
}
