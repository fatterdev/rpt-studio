// The native Problems mapping for `rpt-studio.toml` (D020 / WP36). Pure: the
// host service publishes these items through `vscode.languages`. The line and
// column are clamped to the document so a stale position never throws.
import type { ConfigIssue } from "./parse";

export interface ConfigDiagnosticItem {
  startLine: number;
  startCharacter: number;
  endLine: number;
  endCharacter: number;
  severity: "error" | "warning";
  message: string;
  code: string;
}

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value));
}

/** Converts the parser issues into zero-based diagnostic ranges. */
export function configDiagnostics(
  issues: ConfigIssue[],
  text: string
): ConfigDiagnosticItem[] {
  const lines = text.split(/\r?\n/);
  return issues.map((issue) => {
    const line = clamp(issue.line - 1, 0, Math.max(0, lines.length - 1));
    const lineText = lines[line] ?? "";
    const start = clamp(issue.column - 1, 0, lineText.length);
    return {
      startLine: line,
      startCharacter: start,
      endLine: line,
      endCharacter: Math.min(lineText.length, start + 1),
      severity: issue.severity,
      message: issue.message,
      code: issue.code,
    };
  });
}
