// Validation findings as a human surface (D017 / WP30, parity row
// `validate_report`). Pure and vscode-free: the host validates through the v2
// core and feeds the report here; the Problems tree and the canvas inline
// markers both read the same normalized items.
import type { CoreFinding, CoreValidationReport } from "./coreWasm";
import type { ProjectIR } from "./ir";
import { walkNodes } from "./ir";
import {
  MAX_ASSET_BYTES,
  formatBytes,
  isPdfSafeFormat,
  missingAssetPaths,
  sniffImage,
} from "./assets";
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

/** One schema/model binding finding (the shared `BindingDiagnostic` shape,
 * structurally typed so this module stays independent of the model helpers). */
export interface BindingProblem {
  code: string;
  severity: ProblemSeverity;
  message: string;
  path?: string;
  nodeId?: string;
}

/**
 * Model binding findings (D019 / DM3) as Problems items. A schema-invalid
 * binding is an error: it is never downgraded to a silent warning.
 */
export function problemsFromBindings(
  diagnostics: BindingProblem[]
): ProblemItem[] {
  return diagnostics.map((entry, index) => ({
    id: `${entry.severity}:${entry.code}:${entry.path ?? entry.nodeId ?? index}`,
    severity: entry.severity,
    code: entry.code,
    message: entry.message,
    path: entry.path,
    nodeId: entry.nodeId,
    detail: [
      `Code: ${entry.code}`,
      entry.path ? `Path: ${entry.path}` : undefined,
      entry.nodeId ? `Block: ${entry.nodeId}` : undefined,
    ]
      .filter(Boolean)
      .join("\n"),
  }));
}

/**
 * Image asset findings (D020 / WP33). The asset map is the reportset's truth:
 * a referenced path with no bytes is `asset.missing` (error, D018), a format
 * the PDF writer cannot embed is `asset.encoding` (warning: HTML renders it),
 * and an oversized companion is `asset.tooLarge` (warning). Every item carries
 * the image node so the Problems view and the canvas markers can jump to it.
 */
export function problemsFromAssets(
  ir: ProjectIR,
  assets: Record<string, string>
): ProblemItem[] {
  const items: ProblemItem[] = [];
  const missing = new Set(missingAssetPaths(ir, assets));
  walkNodes(ir, (node) => {
    if (node.kind !== "image") {
      return;
    }
    const source = node.image?.source;
    if (!source || source.startsWith("data:")) {
      return;
    }
    const detail = (code: string, extra: string[]): string =>
      [`Code: ${code}`, `Image: ${source}`, `Block: ${node.id}`, ...extra]
        .filter(Boolean)
        .join("\n");
    if (missing.has(source)) {
      items.push({
        id: `error:asset.missing:${node.id}`,
        severity: "error",
        code: "asset.missing",
        message: `image "${source}" is not in the reportset`,
        path: source,
        nodeId: node.id,
        hint: "Choose image…",
        detail: detail("asset.missing", ["Hint: Choose the image again or restore the file."]),
      });
      return;
    }
    const encoded = assets[source] ?? "";
    const bytes = Buffer.from(encoded, "base64");
    if (bytes.length > MAX_ASSET_BYTES) {
      items.push({
        id: `warning:asset.tooLarge:${node.id}`,
        severity: "warning",
        code: "asset.tooLarge",
        message: `image "${source}" is ${formatBytes(bytes.length)} (limit ${formatBytes(MAX_ASSET_BYTES)})`,
        path: source,
        nodeId: node.id,
        detail: detail("asset.tooLarge", [
          `Size: ${formatBytes(bytes.length)}`,
          `Limit: ${formatBytes(MAX_ASSET_BYTES)}`,
        ]),
      });
    }
    const sniffed = sniffImage(bytes);
    if (sniffed && !isPdfSafeFormat(sniffed.format)) {
      items.push({
        id: `warning:asset.encoding:${node.id}`,
        severity: "warning",
        code: "asset.encoding",
        message: `${sniffed.format.toUpperCase()} images render in HTML but not in PDF`,
        path: source,
        nodeId: node.id,
        hint: "Use PNG, JPEG or BMP for PDF output.",
        detail: detail("asset.encoding", [
          `Format: ${sniffed.format}`,
          "Hint: use PNG, JPEG or BMP for PDF output.",
        ]),
      });
    }
  });
  return items;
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
