// Validation findings as a human surface (D017 / WP30, parity row
// `validate_report`). Pure and vscode-free: the host validates through the v2
// core and feeds the report here; the Problems tree and the canvas inline
// markers both read the same normalized items.
import type { CoreFinding, CoreValidationReport } from "./coreWasm";
import { translator } from "./i18n";
import type { Catalog, Locale } from "./i18n";

// D017 / WP31 (U5): the Problems tree labels are localized here, next to the
// normalization they describe. `en` stays the default so pure tests and the
// canvas markers keep the original copy; the host passes the sidebar locale.
const PROBLEM_COPY = {
  groupErrors: { en: "Errors", it: "Errori" },
  groupWarnings: { en: "Warnings", it: "Avvisi" },
  summaryNone: {
    en: "No validation problems.",
    it: "Nessun problema di convalida.",
  },
  errorOne: { en: "{count} error", it: "{count} errore" },
  errorMany: { en: "{count} errors", it: "{count} errori" },
  warningOne: { en: "{count} warning", it: "{count} avviso" },
  warningMany: { en: "{count} warnings", it: "{count} avvisi" },
} satisfies Catalog;

function tProblem(
  locale: Locale,
  key: keyof typeof PROBLEM_COPY,
  params?: Record<string, string | number>
): string {
  return translator(PROBLEM_COPY, locale)(key, params);
}

export type ProblemSeverity = "error" | "warning";

export interface ProblemItem {
  /** Stable key for the tree/badge (not persisted). */
  id: string;
  severity: ProblemSeverity;
  code: string;
  message: string;
  path?: string;
  nodeId?: string;
  hint?: string;
  expected?: string;
  actual?: string;
  /** Plain-language detail shown in the tooltip. */
  detail: string;
}

export interface ProblemGroup {
  kind: "group";
  severity: ProblemSeverity;
  label: string;
  items: ProblemItem[];
}

function item(finding: CoreFinding, index: number): ProblemItem {
  const detailLines = [
    `Code: ${finding.code}`,
    finding.path ? `Path: ${finding.path}` : undefined,
    finding.nodeId ? `Block: ${finding.nodeId}` : undefined,
    finding.expected ? `Expected: ${finding.expected}` : undefined,
    finding.actual ? `Actual: ${finding.actual}` : undefined,
    finding.hint ? `Hint: ${finding.hint}` : undefined,
  ].filter(Boolean);
  return {
    id: `${finding.severity}:${finding.code}:${finding.path ?? finding.nodeId ?? index}`,
    severity: finding.severity,
    code: finding.code,
    message: finding.message,
    path: finding.path,
    nodeId: finding.nodeId,
    hint: finding.hint,
    expected: finding.expected,
    actual: finding.actual,
    detail: detailLines.join("\n"),
  };
}

/** Errors first, then warnings, each in the core's report order. */
export function problemsFromReport(report: CoreValidationReport): ProblemItem[] {
  return [...report.errors, ...report.warnings].map(item);
}

export function groupProblems(items: ProblemItem[], locale: Locale = "en"): ProblemGroup[] {
  const groups: ProblemGroup[] = [];
  for (const severity of ["error", "warning"] as const) {
    const matching = items.filter((entry) => entry.severity === severity);
    if (matching.length > 0) {
      groups.push({
        kind: "group",
        severity,
        label:
          severity === "error"
            ? tProblem(locale, "groupErrors")
            : tProblem(locale, "groupWarnings"),
        items: matching,
      });
    }
  }
  return groups;
}

export function problemSummary(items: ProblemItem[], locale: Locale = "en"): string {
  const errors = items.filter((entry) => entry.severity === "error").length;
  const warnings = items.length - errors;
  if (errors === 0 && warnings === 0) {
    return tProblem(locale, "summaryNone");
  }
  const parts: string[] = [];
  if (errors > 0) {
    parts.push(
      errors === 1
        ? tProblem(locale, "errorOne", { count: errors })
        : tProblem(locale, "errorMany", { count: errors })
    );
  }
  if (warnings > 0) {
    parts.push(
      warnings === 1
        ? tProblem(locale, "warningOne", { count: warnings })
        : tProblem(locale, "warningMany", { count: warnings })
    );
  }
  return parts.join(", ");
}
