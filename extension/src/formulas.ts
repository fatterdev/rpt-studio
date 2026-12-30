// Formula management helpers (vscode-free). Crystal formulas lower inline
// into Rhai scripts on nodes/runs (`data.expr` / `runs[].expr`), named formula
// metadata lives in `fields[]` paths starting with `@`, and a formula that did
// not lower falls back to a direct `fieldPath` starting with `@`. This module
// collects that inventory in a stable document/fields order and holds the
// small snippets/validators shared by the Formulas sidebar and edit command.
import { ProjectIR, walkNodes } from "./ir";

export interface FormulaFieldInfo {
  /** Declared field path, including the `@` prefix. */
  path: string;
  /** Display name without the `@` prefix. */
  name: string;
  type: string;
  label?: string;
  /** Nodes/runs whose `fieldPath` binds directly to this formula path. */
  usageCount: number;
}

export interface FormulaExpressionBinding {
  nodeId: string;
  kind: string;
  lang: string;
  source: string;
  /** Present when the script lives on `text.runs[runIndex].expr`. */
  runIndex?: number;
}

export interface FormulaUnresolvedBinding {
  nodeId: string;
  kind: string;
  /** The `@…` formula path that failed to lower and stayed as a field binding. */
  fieldPath: string;
  /** Present when the binding lives on `text.runs[runIndex].fieldPath`. */
  runIndex?: number;
}

export interface FormulaInventory {
  namedFormulas: FormulaFieldInfo[];
  expressionBindings: FormulaExpressionBinding[];
  unresolvedFormulas: FormulaUnresolvedBinding[];
  counts: {
    namedFormulas: number;
    expressionBindings: number;
    unresolvedFormulas: number;
  };
}

export function isFormulaFieldPath(
  path: string | undefined | null
): path is string {
  return typeof path === "string" && path.startsWith("@");
}

export function formulaDisplayName(path: string): string {
  return path.startsWith("@") ? path.slice(1) : path;
}

/** One-line preview of a Rhai script: whitespace collapsed, ellipsis on overflow. */
export function formulaSnippet(source: string, maxLen = 60): string {
  const flat = String(source ?? "").replace(/\s+/g, " ").trim();
  const limit = Math.max(0, Math.floor(maxLen));
  if (limit === 0) {
    return "";
  }
  if (flat.length <= limit) {
    return flat;
  }
  if (limit === 1) {
    return "…";
  }
  return `${flat.slice(0, limit - 1)}…`;
}

export type FormulaValidationCode = "empty" | "unsupportedLang";

export interface FormulaValidationResult {
  ok: boolean;
  code?: FormulaValidationCode;
  error?: string;
}

/** Structural validation before the compile gate: non-empty source, Rhai only. */
export function validateFormulaSource(
  source: string,
  lang: string = "rhai"
): FormulaValidationResult {
  if (typeof lang !== "string" || lang.trim().toLowerCase() !== "rhai") {
    return {
      ok: false,
      code: "unsupportedLang",
      error: `unsupported formula language "${String(lang)}": only rhai is supported`,
    };
  }
  if (typeof source !== "string" || source.trim() === "") {
    return { ok: false, code: "empty", error: "formula source is empty" };
  }
  return { ok: true };
}

/**
 * Collects the formula surface of one document:
 * - named formula fields from `fields[]` (paths starting `@`) in fields order;
 * - expression bindings (`node.data.expr`, `runs[].expr`) in document order;
 * - unresolved formula bindings (`node.data.fieldPath` / `runs[].fieldPath`
 *   starting `@`) in document order.
 */
export function collectFormulaInventory(ir: ProjectIR): FormulaInventory {
  const usage = new Map<string, number>();
  const expressionBindings: FormulaExpressionBinding[] = [];
  const unresolvedFormulas: FormulaUnresolvedBinding[] = [];

  walkNodes(ir, (node) => {
    const data = node.data;
    if (data?.expr) {
      expressionBindings.push({
        nodeId: node.id,
        kind: node.kind,
        lang: data.expr.lang || "rhai",
        source: data.expr.source,
      });
    }
    if (isFormulaFieldPath(data?.fieldPath)) {
      const fieldPath = data.fieldPath;
      usage.set(fieldPath, (usage.get(fieldPath) ?? 0) + 1);
      unresolvedFormulas.push({
        nodeId: node.id,
        kind: node.kind,
        fieldPath,
      });
    }
    const runs = node.runs;
    if (Array.isArray(runs)) {
      runs.forEach((run, runIndex) => {
        if (run.expr) {
          expressionBindings.push({
            nodeId: node.id,
            kind: node.kind,
            lang: run.expr.lang || "rhai",
            source: run.expr.source,
            runIndex,
          });
        }
        if (isFormulaFieldPath(run.fieldPath)) {
          const fieldPath = run.fieldPath;
          usage.set(fieldPath, (usage.get(fieldPath) ?? 0) + 1);
          unresolvedFormulas.push({
            nodeId: node.id,
            kind: node.kind,
            fieldPath,
            runIndex,
          });
        }
      });
    }
  });

  const namedFormulas: FormulaFieldInfo[] = [];
  for (const field of ir.fields ?? []) {
    if (!isFormulaFieldPath(field.path)) {
      continue;
    }
    namedFormulas.push({
      path: field.path,
      name: formulaDisplayName(field.path),
      type: field.type,
      ...(field.label !== undefined ? { label: field.label } : {}),
      usageCount: usage.get(field.path) ?? 0,
    });
  }

  return {
    namedFormulas,
    expressionBindings,
    unresolvedFormulas,
    counts: {
      namedFormulas: namedFormulas.length,
      expressionBindings: expressionBindings.length,
      unresolvedFormulas: unresolvedFormulas.length,
    },
  };
}
