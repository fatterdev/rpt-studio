// The preview render log (D020 / WP39): a small, structured record of the
// preview pipeline. Pure and vscode-free: the host measures load/validate/
// resolve/pdf, the webview measures render/paginate and adds the runtime
// diagnostics, and this module merges/formats the two halves.
export type PreviewLogLevel = "info" | "warning" | "error";

export type PreviewLogStage = "load" | "validate" | "resolve" | "render" | "paginate" | "pdf";

export interface PreviewLogEntry {
  stage: PreviewLogStage | string;
  level: PreviewLogLevel;
  /** Measured milliseconds; absent when the stage is a diagnostic, not a timer. */
  ms?: number;
  code?: string;
  nodeId?: string;
  message: string;
}

/** Host entries first (pipeline order), then the webview's local stages. */
export function mergePreviewLog(
  host: PreviewLogEntry[],
  local: PreviewLogEntry[]
): PreviewLogEntry[] {
  return [...host, ...local];
}

export interface PreviewLogSummary {
  errors: number;
  warnings: number;
  /** Total measured milliseconds (sum of the `ms` values). */
  ms: number;
}

export function summarizePreviewLog(entries: PreviewLogEntry[]): PreviewLogSummary {
  let errors = 0;
  let warnings = 0;
  let ms = 0;
  for (const entry of entries) {
    if (entry.level === "error") {
      errors += 1;
    } else if (entry.level === "warning") {
      warnings += 1;
    }
    if (typeof entry.ms === "number" && Number.isFinite(entry.ms)) {
      ms += entry.ms;
    }
  }
  return { errors, warnings, ms };
}

/** The "Copy diagnostics" text: one stable, redactable line per entry. */
export function previewLogCopy(entries: PreviewLogEntry[]): string {
  return entries
    .map((entry) => {
      const parts = [`[${entry.stage}]`, entry.level];
      if (typeof entry.ms === "number") {
        parts.push(`${Math.round(entry.ms)}ms`);
      }
      if (entry.code) {
        parts.push(entry.code);
      }
      if (entry.nodeId) {
        parts.push(entry.nodeId);
      }
      parts.push(entry.message);
      return parts.join(" ");
    })
    .join("\n");
}

/** The command a "Go to block" action runs (the canvas selection route). */
export function previewLogGoToBlock(
  entry: PreviewLogEntry
): { command: string; arguments: [string] } | undefined {
  return entry.nodeId
    ? { command: "rpt-studio.selectBlock", arguments: [entry.nodeId] }
    : undefined;
}
