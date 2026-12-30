// Loss ledger (D014 / WP12): the designer panel's model, the resolve patches
// (each one lands with the capability that makes it true — chart, crosstab,
// filter, visibility, binding, format, style, parameter, group key, barcode),
// the re-import decision replay, and the deterministic `loss-ledger.md`
// projection. Pure module: no vscode, no node:crypto — the host injects the
// sha256 of an asset's decoded bytes.
import { redactSecrets } from "./redaction";
import {
  IrBarcodeSymbology,
  IrChartDef,
  IrCrosstabAgg,
  IrCrosstabDef,
  IrExpr,
  IrFieldFormat,
  IrLossDecision,
  IrLossEntry,
  IrNode,
  IrNodeStyle,
  IrSortDir,
  ProjectIR,
  ROOT_NODE_ID,
  walkNodes,
} from "./ir";

export const LOSS_LEDGER_FILENAME = "loss-ledger.md";

export type LossFilterStatus = "all" | "open" | "outOfScope";

export interface LossFilters {
  status: LossFilterStatus;
  catalogId: string;
  importer: string;
}

/** One RFC 6901 JSON-pointer edit (the `edit` patch kind below). */
export type LossEditOp =
  | { op: "set"; path: string; value: unknown }
  | { op: "add"; path: string; value: unknown }
  | { op: "remove"; path: string };

/** One resolve patch: the closed set of capability-backed fixes (WP12) plus
 * the audited `edit` patch the AI-assisted import flow uses for losses whose
 * resolution is a concrete document change rather than a single capability
 * (the edits are recorded verbatim in `decisions[]` and replayed on re-import). */
export type LossPatch =
  | { kind: "binding"; nodeId: string; expr: IrExpr }
  | { kind: "filter"; nodeId: string; filter: IrExpr }
  | { kind: "visibility"; nodeId: string; expr: IrExpr }
  | { kind: "chart"; nodeId: string; chart: IrChartDef }
  | { kind: "crosstab"; nodeId: string; crosstab: IrCrosstabDef }
  | { kind: "format"; fieldPath: string; format: IrFieldFormat }
  | { kind: "style"; nodeId: string; styleHints: IrNodeStyle }
  | {
      kind: "param";
      fieldPath: string;
      prompt?: string;
      default?: string | number | boolean;
      multi?: boolean;
    }
  | { kind: "groupKey"; nodeId: string; groupId: string; keyPath: string; sortDir?: IrSortDir }
  | { kind: "barcode"; nodeId: string; symbology: IrBarcodeSymbology }
  | { kind: "edit"; summary: string; ops: LossEditOp[] };

const FINAL_AGGS: IrCrosstabAgg[] = [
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
];

const CHART_KINDS = new Set(["bar", "line", "pie"]);
const BARCODE_SYMBOLOGIES = new Set(["code128", "code39", "ean13", "qr"]);
const FORMAT_KINDS = new Set(["number", "date", "boolean"]);
const STYLE_KEYS = new Set([
  "fontFamily",
  "fontSize",
  "bold",
  "italic",
  "underline",
  "strike",
  "color",
  "background",
  "borderTop",
  "borderRight",
  "borderBottom",
  "borderLeft",
  "padding",
  "hAlign",
  "vAlign",
  "letterSpacing",
  "lineHeight",
  "breakBefore",
  "breakAfter",
  "keepWithNext",
  "canGrow",
  "textRotation",
  "dropShadow",
  "cornerRadius",
]);

// The catalog  patch-kind map is the type guard: a resolve only lands for
// a row whose capability exists, and the patch kind must match the row.
const CATALOG_PATCH_KIND: Record<string, LossPatch["kind"]> = {
  "loss.formula.compound": "binding",
  "loss.formula.fieldless": "binding",
  "loss.formula.print-state": "binding",
  "loss.formula.text-first-field": "binding",
  "loss.filter.expression": "filter",
  "loss.cond.suppress": "visibility",
  "loss.kind.chart": "chart",
  "loss.kind.crosstab": "crosstab",
  "loss.kind.checkbox": "binding",
  "loss.kind.barcode": "barcode",
  "loss.format.patterns": "format",
  "loss.style.map": "style",
  "loss.param.defaults": "param",
  "loss.group.key": "groupKey",
};

export function patchKindForCatalog(catalogId: string): LossPatch["kind"] | undefined {
  return CATALOG_PATCH_KIND[catalogId];
}

/** The importer that produced the file: the declared `meta.importer`, else the
 * source-name extension (hand-written files stay unknown). */
export function lossImporter(ir: ProjectIR): string | undefined {
  const declared = typeof ir.meta?.importer === "string" ? ir.meta.importer.trim() : "";
  if (declared) {
    return declared;
  }
  const name = ir.meta?.name ?? "";
  const ext = name.toLowerCase().split(".").pop() ?? "";
  switch (ext) {
    case "rpt":
      return "crystal";
    case "rdl":
      return "rdl";
    case "jrxml":
      return "jrxml";
    case "rptdesign":
      return "birt";
    case "frx":
      return "frx";
    case "mrt":
      return "mrt";
    case "repx":
      return "repx";
    default:
      return undefined;
  }
}

export function filterLossEntries(
  entries: IrLossEntry[],
  filters: LossFilters,
  fileImporter: string | undefined
): IrLossEntry[] {
  return entries.filter((entry) => {
    if (filters.status !== "all" && entry.status !== filters.status) {
      return false;
    }
    if (filters.catalogId !== "all" && entry.catalogId !== filters.catalogId) {
      return false;
    }
    if (filters.importer !== "all" && filters.importer !== fileImporter) {
      return false;
    }
    return true;
  });
}

export function catalogOptions(entries: IrLossEntry[]): string[] {
  return [...new Set(entries.map((entry) => entry.catalogId))].sort();
}

/** Every node the document owns: the tree, table-cell subtrees and the repeat
 * group bands (the jump hint and the resolve patches reach them all). */
export function findNodeAnywhere(ir: ProjectIR, id: string): IrNode | undefined {
  let found: IrNode | undefined;
  walkNodes(ir, (node) => {
    if (!found && node.id === id) {
      found = node;
    }
  });
  return found;
}

/** Every repeat-bearing node in document order (v2: `node.repeat`). */
function repeatNodes(ir: ProjectIR): IrNode[] {
  const repeats: IrNode[] = [];
  walkNodes(ir, (node) => {
    if (node.repeat) {
      repeats.push(node);
    }
  });
  return repeats;
}

export function lossResolvable(entry: IrLossEntry): boolean {
  return patchKindForCatalog(entry.catalogId) !== undefined;
}

function firstNode(
  ir: ProjectIR,
  hintIds: string[] | undefined,
  predicate: (node: IrNode) => boolean
): IrNode | undefined {
  for (const id of hintIds ?? []) {
    const node = findNodeAnywhere(ir, id);
    if (node && predicate(node)) {
      return node;
    }
  }
  let found: IrNode | undefined;
  walkNodes(ir, (node) => {
    if (!found && predicate(node)) {
      found = node;
    }
  });
  return found;
}

function fieldPathForNode(ir: ProjectIR, nodeId: string | undefined): string | undefined {
  if (!nodeId) {
    return undefined;
  }
  return findNodeAnywhere(ir, nodeId)?.data?.fieldPath || undefined;
}

function fieldPathForEntry(ir: ProjectIR, entry: IrLossEntry): string | undefined {
  for (const id of entry.nodeIds ?? []) {
    const path = fieldPathForNode(ir, id);
    if (path) {
      return path;
    }
  }
  const needle = entry.sourceRef.trim().toLowerCase();
  const match = ir.fields.find(
    (field) => field.path.toLowerCase() === needle || field.label?.toLowerCase() === needle
  );
  return match?.path ?? ir.fields[0]?.path;
}

/** The prefilled patch the panel offers for a row: a template with the target
 * resolved from the node hint (dangling hints fall back to the first capable
 * node), so the author only fills the capability values. */
export function defaultLossPatch(ir: ProjectIR, entry: IrLossEntry): LossPatch | undefined {
  const kind = patchKindForCatalog(entry.catalogId);
  if (!kind) {
    return undefined;
  }
  const hints = entry.nodeIds ?? [];
  switch (kind) {
    case "binding": {
      const node = firstNode(
        ir,
        hints,
        (n) =>
          (n.kind === "field" || n.kind === "checkbox" || n.kind === "barcode") &&
          n.totalId === undefined
      );
      return node ? { kind, nodeId: node.id, expr: { lang: "rhai", source: "" } } : undefined;
    }
    case "filter": {
      const repeats = repeatNodes(ir);
      const repeat =
        hints.map((id) => findNodeAnywhere(ir, id)).find((node) => node?.repeat) ?? repeats[0];
      return repeat
        ? { kind, nodeId: repeat.id, filter: { lang: "rhai", source: "" } }
        : undefined;
    }
    case "visibility": {
      const node = firstNode(ir, hints, (n) => n.id !== ROOT_NODE_ID);
      return node ? { kind, nodeId: node.id, expr: { lang: "rhai", source: "" } } : undefined;
    }
    case "chart": {
      const node = firstNode(ir, hints, (n) => n.kind === "chart");
      return node
        ? {
            kind,
            nodeId: node.id,
            chart: { kind: "bar", categoryPath: "", series: [{ path: "", agg: "sum" }] },
          }
        : undefined;
    }
    case "crosstab": {
      const node = firstNode(ir, hints, (n) => n.kind === "crosstab");
      return node
        ? {
            kind,
            nodeId: node.id,
            crosstab: { rowKeyPath: "", colKeyPath: "", measurePath: "", agg: "sum" },
          }
        : undefined;
    }
    case "barcode": {
      const node = firstNode(ir, hints, (n) => n.kind === "barcode");
      return node ? { kind, nodeId: node.id, symbology: "code128" } : undefined;
    }
    case "format": {
      const fieldPath = fieldPathForEntry(ir, entry);
      return fieldPath
        ? { kind, fieldPath, format: { kind: "number", pattern: "0.00" } }
        : undefined;
    }
    case "param": {
      const fieldPath = fieldPathForEntry(ir, entry);
      return fieldPath ? { kind, fieldPath, prompt: entry.sourceRef } : undefined;
    }
    case "style": {
      const node = firstNode(ir, hints, (n) => n.id !== ROOT_NODE_ID);
      return node ? { kind, nodeId: node.id, styleHints: {} } : undefined;
    }
    case "groupKey": {
      if (ir.layout !== "positioned") {
        return undefined;
      }
      const repeats = repeatNodes(ir);
      const repeat =
        hints.map((id) => findNodeAnywhere(ir, id)).find((node) => node?.repeat) ?? repeats[0];
      return repeat
        ? { kind, nodeId: repeat.id, groupId: "group1", keyPath: "", sortDir: "asc" }
        : undefined;
    }
  }
}

function isExpr(value: unknown): value is IrExpr {
  return (
    !!value &&
    typeof value === "object" &&
    (value as IrExpr).lang === "rhai" &&
    typeof (value as IrExpr).source === "string" &&
    (value as IrExpr).source.trim().length > 0
  );
}

function fail(error: string): { ok: false; error: string } {
  return { ok: false, error };
}

function quotedCore(pattern: string): string | undefined {
  let core = pattern;
  if (core.startsWith("'")) {
    const end = core.indexOf("'", 1);
    if (end < 0) {
      return undefined;
    }
    core = core.slice(end + 1);
  }
  if (core.endsWith("'")) {
    const start = core.lastIndexOf("'", core.length - 2);
    if (start < 0) {
      return undefined;
    }
    core = core.slice(0, start);
  }
  return core;
}

/** The self-describing separator split of a number core (mirror of
 * `rpt_core::split_number_core`): the later of `.`/`,` is decimal when both
 * appear; a lone separator followed only by `0`s is decimal. */
function splitNumberCore(
  core: string,
): { intPart: string; decimals: string; groupingSep?: string } | undefined {
  const dot = core.lastIndexOf(".");
  const comma = core.lastIndexOf(",");
  if (dot >= 0 && comma >= 0) {
    return dot > comma
      ? { intPart: core.slice(0, dot), decimals: core.slice(dot + 1), groupingSep: "," }
      : { intPart: core.slice(0, comma), decimals: core.slice(comma + 1), groupingSep: "." };
  }
  if (dot >= 0) {
    const tail = core.slice(dot + 1);
    if (tail.length > 0 && /^0+$/.test(tail)) {
      return { intPart: core.slice(0, dot), decimals: tail };
    }
    return { intPart: core, decimals: "", groupingSep: "." };
  }
  if (comma >= 0) {
    const tail = core.slice(comma + 1);
    if (tail.length > 0 && /^0+$/.test(tail)) {
      return { intPart: core.slice(0, comma), decimals: tail };
    }
    return { intPart: core, decimals: "", groupingSep: "," };
  }
  return { intPart: core, decimals: "" };
}

function checkNumberSection(section: string): boolean {
  const core = quotedCore(section);
  if (core === undefined || core.length === 0 || core.includes("'")) {
    return false;
  }
  const digits = core.endsWith("%") ? core.slice(0, -1) : core;
  const split = splitNumberCore(digits);
  if (!split) {
    return false;
  }
  if (split.decimals && !/^0+$/.test(split.decimals)) {
    return false;
  }
  const groups = split.groupingSep ? split.intPart.split(split.groupingSep) : [split.intPart];
  const last = groups[groups.length - 1] ?? "";
  const head = groups.slice(0, -1);
  if (!last.endsWith("0") || !/^#*$/.test(last.slice(0, -1))) {
    return false;
  }
  return head.every((g) => g.length >= 1 && g.length <= 3 && /^#+$/.test(g));
}

/** Splits a number pattern at the first `;` outside single-quoted literals. */
function splitNumberSections(pattern: string): [string, string?] {
  let inQuote = false;
  for (let i = 0; i < pattern.length; i++) {
    const ch = pattern[i];
    if (ch === "'") {
      inQuote = !inQuote;
    } else if (ch === ";" && !inQuote) {
      return [pattern.slice(0, i), pattern.slice(i + 1)];
    }
  }
  return [pattern];
}

/** A negative section `(…)` wraps the rendered magnitude (PR4). */
function checkNegativeSection(section: string): boolean {
  if (section.startsWith("(") && section.endsWith(")") && section.length >= 2) {
    return checkNumberSection(section.slice(1, -1));
  }
  return checkNumberSection(section);
}

/** The closed format grammar (docs/FORMAT.md §Formatting) mirrored in TS so a
 * resolve patch never writes a pattern the producer contract rejects. */
export function checkFormatPattern(kind: string, pattern: string): boolean {
  if (kind === "boolean") {
    return ["trueFalse", "yesNo", "onOff", "oneZero", "tF", "yN"].includes(pattern);
  }
  if (kind === "number") {
    const [positive, negative] = splitNumberSections(pattern);
    if (!checkNumberSection(positive)) {
      return false;
    }
    if (negative !== undefined) {
      return negative.length > 0 && checkNegativeSection(negative);
    }
    return true;
  }
  if (kind === "date") {
    const elements = [
      "yyyy",
      "yy",
      "MMMM",
      "MMM",
      "MM",
      "M",
      "dddd",
      "ddd",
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
    let i = 0;
    let dateElements = 0;
    while (i < pattern.length) {
      const rest = pattern.slice(i);
      const element = elements.find((e) => rest.startsWith(e));
      if (!element) {
        return false;
      }
      if (
        ["yyyy", "yy", "MMMM", "MMM", "MM", "M", "dddd", "ddd", "dd", "d"].includes(element)
      ) {
        dateElements += 1;
      }
      i += element.length;
      while (i < pattern.length && !elements.some((e) => pattern.slice(i).startsWith(e))) {
        if (/[A-Za-z]/.test(pattern[i])) {
          return false;
        }
        i += 1;
      }
    }
    return dateElements > 0;
  }
  return false;
}

function validateChart(chart: IrChartDef): string | undefined {
  if (!CHART_KINDS.has(chart.kind)) {
    return `chart kind ${String(chart.kind)} is outside bar|line|pie`;
  }
  if (!chart.categoryPath?.trim()) {
    return "chart categoryPath is empty";
  }
  if (!Array.isArray(chart.series) || chart.series.length === 0) {
    return "chart carries no series";
  }
  if (chart.kind === "pie" && chart.series.length !== 1) {
    return "a pie chart carries exactly one series";
  }
  for (const series of chart.series) {
    if (!series.path?.trim()) {
      return "chart series path is empty";
    }
    if (!FINAL_AGGS.includes(series.agg)) {
      return `chart series aggregation ${String(series.agg)} never finalizes a point`;
    }
  }
  return undefined;
}

function validateCrosstab(crosstab: IrCrosstabDef): string | undefined {
  if (!crosstab.rowKeyPath?.trim() || !crosstab.colKeyPath?.trim()) {
    return "crosstab rowKeyPath/colKeyPath must be non-empty";
  }
  if (!FINAL_AGGS.includes(crosstab.agg)) {
    return `crosstab aggregation ${String(crosstab.agg)} never finalizes a cell`;
  }
  if (!crosstab.measurePath?.trim() && crosstab.agg !== "count" && crosstab.agg !== "countDistinct") {
    return "crosstab measurePath is required for a value aggregation";
  }
  return undefined;
}

function validateStyleHints(style: IrNodeStyle): string | undefined {
  const isString = (value: unknown) => typeof value === "string";
  const isBool = (value: unknown) => typeof value === "boolean";
  const isNumber = (value: unknown) => typeof value === "number" && Number.isFinite(value);
  for (const [key, value] of Object.entries(style)) {
    if (!STYLE_KEYS.has(key)) {
      return `styleHints key ${JSON.stringify(key)} is outside the closed struct`;
    }
    switch (key) {
      case "fontFamily":
      case "color":
      case "background":
        if (!isString(value)) {
          return `styleHints.${key} must be a string`;
        }
        break;
      case "fontSize":
      case "letterSpacing":
      case "lineHeight":
        if (!isNumber(value)) {
          return `styleHints.${key} must be a number`;
        }
        break;
      case "bold":
      case "italic":
      case "underline":
      case "strike":
      case "keepWithNext":
      case "canGrow":
      case "dropShadow":
        if (!isBool(value)) {
          return `styleHints.${key} must be a boolean`;
        }
        break;
      case "textRotation":
        if (![0, 90, 180, 270].includes(value as number)) {
          return "styleHints.textRotation is outside 0|90|180|270";
        }
        break;
      case "cornerRadius":
        if (!isNumber(value) || (value as number) < 0) {
          return "styleHints.cornerRadius must be a non-negative number (mm)";
        }
        break;
      case "hAlign":
        if (!["left", "center", "right", "justify"].includes(value as string)) {
          return "styleHints.hAlign is outside left|center|right|justify";
        }
        break;
      case "vAlign":
        if (!["top", "middle", "bottom"].includes(value as string)) {
          return "styleHints.vAlign is outside top|middle|bottom";
        }
        break;
      case "breakBefore":
      case "breakAfter":
        if (value !== "page" && value !== "avoid") {
          return `styleHints.${key} is outside page|avoid`;
        }
        break;
      case "borderTop":
      case "borderRight":
      case "borderBottom":
      case "borderLeft":
        if (!value || typeof value !== "object") {
          return `styleHints.${key} must be a border object`;
        }
        if (
          (value as { width?: unknown }).width !== undefined &&
          !isNumber((value as { width?: unknown }).width)
        ) {
          return `styleHints.${key}.width must be a number`;
        }
        if (
          (value as { style?: unknown }).style !== undefined &&
          !["solid", "dashed", "dotted", "double"].includes(
            (value as { style?: string }).style as string
          )
        ) {
          return `styleHints.${key}.style is outside solid|dashed|dotted|double`;
        }
        if (
          (value as { color?: unknown }).color !== undefined &&
          !isString((value as { color?: unknown }).color)
        ) {
          return `styleHints.${key}.color must be a string`;
        }
        break;
      case "padding":
        if (!value || typeof value !== "object") {
          return "styleHints.padding must be an object";
        }
        for (const side of ["top", "right", "bottom", "left"]) {
          const sideValue = (value as Record<string, unknown>)[side];
          if (sideValue !== undefined && !isNumber(sideValue)) {
            return `styleHints.padding.${side} must be a number`;
          }
        }
        break;
    }
  }
  return undefined;
}

/** Applies one capability-backed patch to the IR in place. The caller owns the
 * clone; a rejected patch leaves the IR untouched. */
function pointerTokens(path: string): string[] | undefined {
  if (!path.startsWith("/")) {
    return undefined;
  }
  return path
    .slice(1)
    .split("/")
    .map((token) => token.replace(/~1/g, "/").replace(/~0/g, "~"));
}

function pointerParent(
  root: unknown,
  tokens: string[]
): { parent: unknown; key: string } | undefined {
  let current: unknown = root;
  for (const token of tokens.slice(0, -1)) {
    if (Array.isArray(current)) {
      const index = Number(token);
      if (!Number.isInteger(index) || index < 0 || index >= current.length) {
        return undefined;
      }
      current = current[index];
    } else if (current && typeof current === "object") {
      if (!Object.prototype.hasOwnProperty.call(current, token)) {
        return undefined;
      }
      current = (current as Record<string, unknown>)[token];
    } else {
      return undefined;
    }
  }
  return { parent: current, key: tokens[tokens.length - 1] };
}

/** Resolves one RFC 6901 JSON pointer against a document. */
export function getJsonPointer(root: unknown, path: string): { found: boolean; value?: unknown } {
  const tokens = pointerTokens(path);
  if (!tokens || tokens.length === 0) {
    return { found: false };
  }
  let current: unknown = root;
  for (const token of tokens) {
    if (Array.isArray(current)) {
      const index = Number(token);
      if (!Number.isInteger(index) || index < 0 || index >= current.length) {
        return { found: false };
      }
      current = current[index];
    } else if (current && typeof current === "object") {
      if (!Object.prototype.hasOwnProperty.call(current, token)) {
        return { found: false };
      }
      current = (current as Record<string, unknown>)[token];
    } else {
      return { found: false };
    }
  }
  return { found: true, value: current };
}

/** Applies the `edit` patch operations to a cloned document. */
export function applyJsonPointerOps(
  root: unknown,
  ops: LossEditOp[]
): { ok: true; value: unknown } | { ok: false; error: string } {
  if (!Array.isArray(ops) || ops.length === 0) {
    return fail("edit patch needs at least one operation");
  }
  const next = structuredClone(root);
  for (const [index, op] of ops.entries()) {
    if (!op || typeof op !== "object" || typeof op.path !== "string") {
      return fail(`edit op ${index} is malformed`);
    }
    const tokens = pointerTokens(op.path);
    if (!tokens || tokens.length === 0) {
      return fail(`edit op ${index} has an invalid JSON pointer ${JSON.stringify(op.path)}`);
    }
    const location = pointerParent(next, tokens);
    if (!location) {
      return fail(`edit op ${index} path ${op.path} does not resolve`);
    }
    const { parent, key } = location;
    if (Array.isArray(parent)) {
      if (op.op === "add") {
        const at = key === "-" ? parent.length : Number(key);
        if (!Number.isInteger(at) || at < 0 || at > parent.length) {
          return fail(`edit op ${index} array index ${key} is out of range`);
        }
        parent.splice(at, 0, structuredClone(op.value));
      } else {
        const at = Number(key);
        if (!Number.isInteger(at) || at < 0 || at >= parent.length) {
          return fail(`edit op ${index} array index ${key} is out of range`);
        }
        if (op.op === "remove") {
          parent.splice(at, 1);
        } else {
          parent[at] = structuredClone(op.value);
        }
      }
    } else if (parent && typeof parent === "object") {
      const record = parent as Record<string, unknown>;
      if (op.op === "remove") {
        if (!Object.prototype.hasOwnProperty.call(record, key)) {
          return fail(`edit op ${index} cannot remove missing path ${op.path}`);
        }
        delete record[key];
      } else {
        record[key] = structuredClone(op.value);
      }
    } else {
      return fail(`edit op ${index} parent of ${op.path} is not a container`);
    }
  }
  return { ok: true, value: next };
}

export function applyLossPatch(
  ir: ProjectIR,
  patch: LossPatch
): { ok: true } | { ok: false; error: string } {
  switch (patch.kind) {
    case "edit": {
      if (typeof patch.summary !== "string" || patch.summary.trim().length === 0) {
        return fail("edit patch needs a non-empty summary");
      }
      const applied = applyJsonPointerOps(ir, patch.ops);
      if (!applied.ok) {
        return applied;
      }
      if (!applied.value || typeof applied.value !== "object") {
        return fail("edit patch produced a non-object document");
      }
      // Replace the caller's object in place so callers keep their reference.
      for (const key of Object.keys(ir)) {
        delete (ir as unknown as Record<string, unknown>)[key];
      }
      Object.assign(ir, applied.value as Record<string, unknown>);
      return { ok: true };
    }
    case "binding": {
      const node = findNodeAnywhere(ir, patch.nodeId);
      if (!node) {
        return fail(`unknown node ${patch.nodeId}`);
      }
      if (node.kind !== "field" && node.kind !== "checkbox" && node.kind !== "barcode") {
        return fail(`node ${patch.nodeId} is a ${node.kind}, not a binding target`);
      }
      if (node.totalId !== undefined) {
        return fail(`node ${patch.nodeId} displays a total and carries no data`);
      }
      if (!isExpr(patch.expr)) {
        return fail("binding expr must be a non-empty rhai script");
      }
      // v2 §5.1: the script is the node's single data source (fieldPath xor expr).
      node.data = { expr: { lang: patch.expr.lang, source: patch.expr.source } };
      return { ok: true };
    }
    case "filter": {
      const node = findNodeAnywhere(ir, patch.nodeId);
      if (!node?.repeat) {
        return fail(`node ${patch.nodeId} has no repeat spec`);
      }
      if (!isExpr(patch.filter)) {
        return fail("filter must be a non-empty rhai script");
      }
      node.repeat.filter = { lang: patch.filter.lang, source: patch.filter.source };
      return { ok: true };
    }
    case "visibility": {
      const node = findNodeAnywhere(ir, patch.nodeId);
      if (!node) {
        return fail(`unknown node ${patch.nodeId}`);
      }
      if (!isExpr(patch.expr)) {
        return fail("visibility guard must be a non-empty rhai script");
      }
      // v2 §5.3: inline suppress-truthy guard.
      node.hideWhen = { lang: patch.expr.lang, source: patch.expr.source };
      return { ok: true };
    }
    case "chart": {
      const node = findNodeAnywhere(ir, patch.nodeId);
      if (!node || node.kind !== "chart") {
        return fail(`node ${patch.nodeId} is not a chart`);
      }
      if (!patch.chart || typeof patch.chart !== "object") {
        return fail("chart patch carries no chart definition");
      }
      const error = validateChart(patch.chart);
      if (error) {
        return fail(error);
      }
      node.chart = {
        kind: patch.chart.kind,
        categoryPath: patch.chart.categoryPath,
        series: patch.chart.series.map((series) => ({ path: series.path, agg: series.agg })),
      };
      return { ok: true };
    }
    case "crosstab": {
      const node = findNodeAnywhere(ir, patch.nodeId);
      if (!node || node.kind !== "crosstab") {
        return fail(`node ${patch.nodeId} is not a crosstab`);
      }
      if (!patch.crosstab || typeof patch.crosstab !== "object") {
        return fail("crosstab patch carries no crosstab definition");
      }
      const error = validateCrosstab(patch.crosstab);
      if (error) {
        return fail(error);
      }
      const def: IrCrosstabDef = {
        rowKeyPath: patch.crosstab.rowKeyPath,
        colKeyPath: patch.crosstab.colKeyPath,
        measurePath: patch.crosstab.measurePath,
        agg: patch.crosstab.agg,
      };
      if (patch.crosstab.totals) {
        def.totals = {
          ...(patch.crosstab.totals.perRow !== undefined
            ? { perRow: patch.crosstab.totals.perRow }
            : {}),
          ...(patch.crosstab.totals.perColumn !== undefined
            ? { perColumn: patch.crosstab.totals.perColumn }
            : {}),
        };
      }
      if (patch.crosstab.grid !== undefined) {
        def.grid = patch.crosstab.grid;
      }
      if (patch.crosstab.suppressEmptyRows !== undefined) {
        def.suppressEmptyRows = patch.crosstab.suppressEmptyRows;
      }
      if (patch.crosstab.suppressEmptyColumns !== undefined) {
        def.suppressEmptyColumns = patch.crosstab.suppressEmptyColumns;
      }
      node.crosstab = def;
      return { ok: true };
    }
    case "barcode": {
      const node = findNodeAnywhere(ir, patch.nodeId);
      if (!node || node.kind !== "barcode") {
        return fail(`node ${patch.nodeId} is not a barcode`);
      }
      if (!BARCODE_SYMBOLOGIES.has(patch.symbology)) {
        return fail(`symbology ${String(patch.symbology)} is outside the closed set`);
      }
      node.barcode = { symbology: patch.symbology };
      return { ok: true };
    }
    case "format": {
      const field = ir.fields.find((f) => f.path === patch.fieldPath);
      if (!field) {
        return fail(`unknown field ${patch.fieldPath}`);
      }
      if (!FORMAT_KINDS.has(patch.format?.kind)) {
        return fail(`format kind ${String(patch.format?.kind)} is outside number|date|boolean`);
      }
      if (typeof patch.format.pattern !== "string") {
        return fail("format pattern must be a string");
      }
      if (!checkFormatPattern(patch.format.kind, patch.format.pattern)) {
        return fail(`format pattern ${JSON.stringify(patch.format.pattern)} is outside the closed grammar`);
      }
      if (
        (patch.format.suppressIfZero !== undefined &&
          typeof patch.format.suppressIfZero !== "boolean") ||
        (patch.format.reverseSign !== undefined && typeof patch.format.reverseSign !== "boolean")
      ) {
        return fail("format presentation flags must be booleans");
      }
      field.format = {
        kind: patch.format.kind,
        pattern: patch.format.pattern,
        ...(patch.format.suppressIfZero ? { suppressIfZero: true } : {}),
        ...(patch.format.reverseSign ? { reverseSign: true } : {}),
      };
      return { ok: true };
    }
    case "style": {
      const node = findNodeAnywhere(ir, patch.nodeId);
      if (!node) {
        return fail(`unknown node ${patch.nodeId}`);
      }
      if (!patch.styleHints || typeof patch.styleHints !== "object") {
        return fail("styleHints must be an object");
      }
      if (Object.keys(patch.styleHints).length === 0) {
        return fail("styleHints must carry at least one attribute");
      }
      const styleError = validateStyleHints(patch.styleHints);
      if (styleError) {
        return fail(styleError);
      }
      node.styleHints = { ...(node.styleHints ?? {}), ...structuredClone(patch.styleHints) };
      return { ok: true };
    }
    case "param": {
      const field = ir.fields.find((f) => f.path === patch.fieldPath);
      if (!field) {
        return fail(`unknown field ${patch.fieldPath}`);
      }
      if (
        patch.prompt !== undefined &&
        (typeof patch.prompt !== "string" || !patch.prompt.trim())
      ) {
        return fail("parameter prompt must be a non-empty string");
      }
      if (
        patch.default !== undefined &&
        !["string", "number", "boolean"].includes(typeof patch.default)
      ) {
        return fail("parameter default must be a scalar");
      }
      if (patch.multi !== undefined && typeof patch.multi !== "boolean") {
        return fail("parameter multi must be a boolean");
      }
      if (patch.prompt !== undefined) {
        field.prompt = patch.prompt;
      } else {
        delete field.prompt;
      }
      if (patch.default !== undefined) {
        field.default = patch.default;
      } else {
        delete field.default;
      }
      if (patch.multi !== undefined) {
        field.multi = patch.multi;
      } else {
        delete field.multi;
      }
      return { ok: true };
    }
    case "groupKey": {
      if (
        typeof patch.nodeId !== "string" ||
        typeof patch.groupId !== "string" ||
        typeof patch.keyPath !== "string"
      ) {
        return fail("groupKey patch needs nodeId, groupId and keyPath strings");
      }
      if (ir.layout !== "positioned") {
        return fail("repeat groups are positioned-only (docs/FORMAT.md §Groups)");
      }
      const repeatNode = findNodeAnywhere(ir, patch.nodeId);
      if (!repeatNode?.repeat) {
        return fail(`node ${patch.nodeId} has no repeat spec`);
      }
      if (!/^[A-Za-z0-9_-]+$/.test(patch.groupId)) {
        return fail(`group id ${JSON.stringify(patch.groupId)} is outside the node-id pattern`);
      }
      if (!patch.keyPath?.trim()) {
        return fail("group keyPath is empty");
      }
      repeatNode.repeat.groups = repeatNode.repeat.groups ?? [];
      const existing = repeatNode.repeat.groups.find((g) => g.id === patch.groupId);
      if (existing) {
        existing.keyPath = patch.keyPath;
        existing.sortDir = patch.sortDir ?? "asc";
      } else {
        repeatNode.repeat.groups.push({
          id: patch.groupId,
          keyPath: patch.keyPath,
          sortDir: patch.sortDir ?? "asc",
        });
      }
      return { ok: true };
    }
    default:
      return fail(`unknown patch kind ${String((patch as { kind?: unknown }).kind)}`);
  }
}

function canonical(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map(canonical);
  }
  if (value && typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const key of Object.keys(value as Record<string, unknown>).sort()) {
      out[key] = canonical((value as Record<string, unknown>)[key]);
    }
    return out;
  }
  return value;
}

function cmpStr(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

export function canonicalJson(value: unknown): string {
  return JSON.stringify(canonical(value), null, 2);
}

function sameValue(a: unknown, b: unknown): boolean {
  return canonicalJson(a) === canonicalJson(b);
}

/** Whether the IR currently carries the state a decision's patch asks for. */
export function decisionApplies(ir: ProjectIR, decision: IrLossDecision): boolean {
  const patch = decision.patch as LossPatch;
  if (
    !patch ||
    typeof patch !== "object" ||
    (patch.kind !== "edit" && patchKindForCatalog(decision.catalogId) !== patch.kind)
  ) {
    return false;
  }
  switch (patch.kind) {
    case "edit": {
      if (!Array.isArray(patch.ops) || patch.ops.length === 0) {
        return false;
      }
      return patch.ops.every((op) => {
        if (!op || typeof op !== "object" || typeof op.path !== "string") {
          return false;
        }
        const current = getJsonPointer(ir, op.path);
        if (op.op === "remove") {
          return !current.found;
        }
        return current.found && sameValue(current.value, op.value);
      });
    }
    case "binding": {
      if (!isExpr(patch.expr)) {
        return false;
      }
      const node = findNodeAnywhere(ir, patch.nodeId);
      return (
        !!node &&
        node.data?.fieldPath === undefined &&
        sameValue(node.data?.expr, patch.expr)
      );
    }
    case "filter": {
      if (!isExpr(patch.filter)) {
        return false;
      }
      const node = findNodeAnywhere(ir, patch.nodeId);
      return !!node?.repeat && sameValue(node.repeat.filter, patch.filter);
    }
    case "visibility": {
      if (!isExpr(patch.expr)) {
        return false;
      }
      const node = findNodeAnywhere(ir, patch.nodeId);
      return !!node && sameValue(node.hideWhen, patch.expr);
    }
    case "chart": {
      if (!patch.chart || typeof patch.chart !== "object") {
        return false;
      }
      const node = findNodeAnywhere(ir, patch.nodeId);
      return !!node && node.kind === "chart" && sameValue(node.chart, patch.chart);
    }
    case "crosstab": {
      if (!patch.crosstab || typeof patch.crosstab !== "object") {
        return false;
      }
      const node = findNodeAnywhere(ir, patch.nodeId);
      return !!node && node.kind === "crosstab" && sameValue(node.crosstab, patch.crosstab);
    }
    case "barcode": {
      if (typeof patch.symbology !== "string") {
        return false;
      }
      const node = findNodeAnywhere(ir, patch.nodeId);
      return !!node && node.kind === "barcode" && sameValue(node.barcode, {
        symbology: patch.symbology,
      });
    }
    case "format": {
      if (!patch.format || typeof patch.format !== "object") {
        return false;
      }
      const field = ir.fields.find((f) => f.path === patch.fieldPath);
      return !!field && sameValue(field.format, patch.format);
    }
    case "style": {
      if (!patch.styleHints || typeof patch.styleHints !== "object") {
        return false;
      }
      const node = findNodeAnywhere(ir, patch.nodeId);
      if (!node) {
        return false;
      }
      const style = node.styleHints ?? {};
      return Object.entries(patch.styleHints).every(
        ([key, value]) => sameValue((style as Record<string, unknown>)[key], value)
      );
    }
    case "param": {
      if (typeof patch.fieldPath !== "string") {
        return false;
      }
      const field = ir.fields.find((f) => f.path === patch.fieldPath);
      if (!field) {
        return false;
      }
      return (
        field.prompt === patch.prompt &&
        sameValue(field.default, patch.default) &&
        field.multi === patch.multi
      );
    }
    case "groupKey": {
      if (typeof patch.nodeId !== "string" || typeof patch.keyPath !== "string") {
        return false;
      }
      const node = findNodeAnywhere(ir, patch.nodeId);
      const group = node?.repeat?.groups?.find((g) => g.id === patch.groupId);
      return !!group && group.keyPath === patch.keyPath && group.sortDir === (patch.sortDir ?? "asc");
    }
  }
}

export type DecisionState = "pending" | "applied" | "orphan";

export function decisionState(ir: ProjectIR, decision: IrLossDecision): DecisionState {
  const present = (ir.losses ?? []).some((l) => l.occurrenceId === decision.occurrenceId);
  if (present) {
    return "pending";
  }
  return decisionApplies(ir, decision) ? "applied" : "orphan";
}

function upsertDecision(ir: ProjectIR, decision: IrLossDecision): void {
  const decisions = ir.decisions ?? [];
  const index = decisions.findIndex((d) => d.occurrenceId === decision.occurrenceId);
  if (index >= 0) {
    decisions[index] = decision;
  } else {
    decisions.push(decision);
  }
  // Deterministic file order: the ledger projection and the re-import replay
  // never depend on the order the user resolved the rows in.
  ir.decisions = decisions.sort((a, b) => cmpStr(a.occurrenceId, b.occurrenceId));
}

/** The resolve action: apply the capability patch, drop the occurrence from
 * `losses[]` (the construct is now in the IR) and record the decision. */
export function resolveLossEntry(
  ir: ProjectIR,
  occurrenceId: string,
  patch: LossPatch
): { ok: true } | { ok: false; error: string } {
  if (!patch || typeof patch !== "object") {
    return fail("resolve patch must be an object");
  }
  const entry = (ir.losses ?? []).find((l) => l.occurrenceId === occurrenceId);
  if (!entry) {
    return fail(`unknown loss occurrence ${occurrenceId}`);
  }
  if (patch.kind === "edit") {
    if (typeof patch.summary !== "string" || patch.summary.trim().length === 0) {
      return fail("edit patch needs a non-empty summary");
    }
    if (!Array.isArray(patch.ops) || patch.ops.length === 0) {
      return fail("edit patch needs at least one operation");
    }
  } else {
    const expected = patchKindForCatalog(entry.catalogId);
    if (!expected) {
      return fail(`${entry.catalogId} has no capability-backed resolve patch`);
    }
    if (patch.kind !== expected) {
      return fail(`${entry.catalogId} resolves with a ${expected} patch, not ${String(patch.kind)}`);
    }
  }
  const applied = applyLossPatch(ir, patch);
  if (!applied.ok) {
    return applied;
  }
  ir.losses = (ir.losses ?? []).filter((l) => l.occurrenceId !== occurrenceId);
  upsertDecision(ir, {
    occurrenceId: entry.occurrenceId,
    catalogId: entry.catalogId,
    sourceRef: entry.sourceRef,
    patch: structuredClone(patch),
  });
  return { ok: true };
}

/** Re-import replay: a decision whose occurrence returned is reapplied and the
 * row leaves `losses[]`; an orphan decision is conserved (never pruned); a
 * decision whose target does not apply leaves the row Open (pending). */
export function reapplyLossDecisions(
  ir: ProjectIR,
  previous: IrLossDecision[] | undefined
): ProjectIR {
  if (!previous?.length) {
    return ir;
  }
  const next = structuredClone(ir) as ProjectIR;
  const losses = next.losses ?? [];
  next.losses = losses;
  const byId = new Map<string, IrLossDecision>();
  for (const decision of previous) {
    byId.set(decision.occurrenceId, decision);
  }
  const kept = [...byId.values()].sort((a, b) => cmpStr(a.occurrenceId, b.occurrenceId));
  for (const decision of kept) {
    const index = losses.findIndex((l) => l.occurrenceId === decision.occurrenceId);
    if (index < 0) {
      continue; // orphan: conserved, the ledger projection names it
    }
    const entry = losses[index];
    const decisionPatch = decision.patch as LossPatch;
    if (
      decisionPatch?.kind !== "edit" &&
      patchKindForCatalog(entry.catalogId) !== decisionPatch?.kind
    ) {
      continue; // pending: the row keeps its Open entry
    }
    const applied = applyLossPatch(next, decisionPatch);
    if (!applied.ok) {
      continue;
    }
    losses.splice(index, 1);
  }
  next.decisions = kept;
  return next;
}

// The ledger projection never carries a secret: the WP11 producer-side guard
// is the first line, the shared PR8 redaction is the second.
export { redactSecrets } from "./redaction";

function mdInline(value: string): string {
  const text = redactSecrets(value).replace(/\r?\n/g, " ").trim();
  const longest = (text.match(/`+/g) ?? []).reduce((max, run) => Math.max(max, run.length), 0);
  const fence = "`".repeat(longest + 1);
  return `${fence}${text}${fence}`;
}

function fenced(value: string, lang = "text"): string {
  const text = redactSecrets(value);
  let fence = "```";
  while (text.includes(fence)) {
    fence += "`";
  }
  return `${fence}${lang}\n${text}\n${fence}`;
}

function base64ByteLength(base64: string): number {
  const clean = String(base64 ?? "").replace(/[\r\n\s]/g, "");
  if (!clean) {
    return 0;
  }
  const padding = clean.endsWith("==") ? 2 : clean.endsWith("=") ? 1 : 0;
  return Math.max(0, Math.floor((clean.length * 3) / 4) - padding);
}

function countByStatus(entries: IrLossEntry[], status: string): number {
  return entries.filter((entry) => entry.status === status).length;
}

/** The deterministic `loss-ledger.md` projection (D014 / WP12): the same IR
 * always renders the same bytes. Losses, decisions and assets are sorted by
 * their stable ids; assets appear as sha256 + media type + byte length, never
 * as base64; every string passes the secret redaction. */
export function renderLossLedger(
  ir: ProjectIR,
  sha256Base64: (base64: string) => string
): string {
  const losses = [...(ir.losses ?? [])].sort((a, b) =>
    cmpStr(a.occurrenceId, b.occurrenceId)
  );
  const decisions = [...(ir.decisions ?? [])].sort((a, b) =>
    cmpStr(a.occurrenceId, b.occurrenceId)
  );
  // v2 §5.6: assets are the document's `image.source` values — embedded data
  // URIs are hashed, relative paths are listed as external references.
  const assets = imageAssets(ir, sha256Base64);
  const importer = lossImporter(ir) ?? "unknown";
  const states = decisions.map((decision) => decisionState(ir, decision));
  const lines: string[] = [];

  lines.push(`# Loss ledger — ${redactSecrets(ir.meta?.name ?? "")}`, "");
  lines.push(`- Importer: ${mdInline(importer)}`);
  lines.push(`- Schema: ${mdInline(ir.schemaVersion)} (${mdInline(ir.layout)})`);
  lines.push(`- Open: ${countByStatus(losses, "open")}`);
  lines.push(`- OutOfScope: ${countByStatus(losses, "outOfScope")}`);
  lines.push(
    `- Decisions: ${decisions.length} (applied ${states.filter((s) => s === "applied").length}, ` +
      `pending ${states.filter((s) => s === "pending").length}, ` +
      `orphan ${states.filter((s) => s === "orphan").length})`
  );
  lines.push(`- Assets: ${assets.length}`, "");

  lines.push("## Losses", "");
  if (losses.length === 0) {
    lines.push("None.", "");
  }
  for (const entry of losses) {
    lines.push(`### ${mdInline(entry.occurrenceId)} — ${mdInline(entry.catalogId)} (${entry.status})`, "");
    lines.push(`- Source: ${mdInline(entry.sourceRef)}`);
    const nodes = (entry.nodeIds ?? []).map(mdInline);
    lines.push(`- Nodes: ${nodes.length ? nodes.join(", ") : "none (jump hint may dangle)"}`);
    if (entry.message) {
      lines.push(`- Message: ${mdInline(entry.message)}`);
    }
    if (entry.payload !== undefined) {
      lines.push("", "Payload:", "", fenced(entry.payload));
    }
    lines.push("");
  }

  lines.push("## Decisions", "");
  if (decisions.length === 0) {
    lines.push("None.", "");
  }
  decisions.forEach((decision, index) => {
    const state = states[index];
    lines.push(
      `### ${mdInline(decision.occurrenceId)} — ${mdInline(decision.catalogId)} (${state})`,
      ""
    );
    lines.push(`- Source: ${mdInline(decision.sourceRef)}`);
    lines.push("", "Patch:", "", fenced(canonicalJson(decision.patch), "json"), "");
  });

  lines.push("## Assets", "");
  if (assets.length === 0) {
    lines.push("None.", "");
  } else {
    lines.push("| Id | Media type | SHA-256 | Bytes |");
    lines.push("|---|---|---|---|");
    for (const asset of assets) {
      lines.push(
        `| ${mdInline(asset.id)} | ${mdInline(asset.mediaType)} | ${mdInline(asset.hash)} | ${mdInline(
          asset.bytes
        )} |`
      );
    }
    lines.push("");
  }

  return lines.join("\n");
}

/** The pure markdown projection (rpts-v2 §2.1): `loss-ledger.md` is a
 * generated companion, never part of the reportset's canonical file set and
 * never packed into `.rptz`. The caller injects the sha256 of asset bytes. */
export function lossLedgerMarkdown(
  ir: ProjectIR,
  sha256Base64: (base64: string) => string
): string {
  return renderLossLedger(ir, sha256Base64);
}

interface LedgerAsset {
  id: string;
  mediaType: string;
  hash: string;
  bytes: string;
}

/** Parses an embedded `data:` image URI (base64 only — the v2 grammar). */
function parseDataImage(source: string): { mediaType: string; payload: string } | undefined {
  if (!source.startsWith("data:")) {
    return undefined;
  }
  const comma = source.indexOf(",");
  if (comma < 0) {
    return undefined;
  }
  const header = source.slice(5, comma);
  const parts = header.split(";");
  const mediaType = parts[0] || "application/octet-stream";
  if (!parts.slice(1).some((part) => part.toLowerCase() === "base64")) {
    return undefined;
  }
  return { mediaType, payload: source.slice(comma + 1) };
}

/** The deterministic asset list derived from `image.source` (v2 §5.6): embedded
 * data URIs as id + media type + sha256 + byte length (never the base64);
 * relative paths listed as external references (hash/length unavailable
 * without files — never invented). */
function imageAssets(
  ir: ProjectIR,
  sha256Base64: (base64: string) => string
): LedgerAsset[] {
  const byId = new Map<string, LedgerAsset>();
  walkNodes(ir, (node) => {
    const source = node.image?.source;
    if (!source) {
      return;
    }
    const embedded = parseDataImage(source);
    if (embedded) {
      let hash: string;
      try {
        hash = sha256Base64(embedded.payload);
      } catch {
        hash = "(undecodable)";
      }
      const id = hash === "(undecodable)" ? "img-undecodable" : `img-${hash.slice(0, 12)}`;
      if (!byId.has(id)) {
        byId.set(id, {
          id,
          mediaType: embedded.mediaType,
          hash,
          bytes:
            hash === "(undecodable)" ? "—" : String(base64ByteLength(embedded.payload)),
        });
      }
      return;
    }
    if (source.startsWith("data:")) {
      return; // invalid data URI: validation rejects it; never leak the payload
    }
    if (!byId.has(source)) {
      byId.set(source, {
        id: source,
        mediaType: "external",
        hash: "(external)",
        bytes: "—",
      });
    }
  });
  return [...byId.values()].sort((a, b) => cmpStr(a.id, b.id));
}
