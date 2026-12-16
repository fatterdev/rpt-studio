import type { ProjectIR } from "../ir";

export interface ExportOptions {
  razorNamespace?: string;
}

export interface ExportedFile {
  path: string;
  content: string;
}

/**
 * The shared structured diagnostic (D018 / CE5): a stable `code`, the severity,
 * the node/IR path it points at and a message. Mirrors the Rust
 * `rpt_core::Diagnostic` shape.
 */
export interface ExportDiagnostic {
  code: string;
  severity: "error" | "warning";
  nodeId?: string;
  path?: string;
  fieldPath?: string;
  message: string;
}

/**
 * The structured export result: `ok: false` means the document carries an
 * unsupported construct — `errors` says why and `files` is empty, so a caller
 * never writes a partial export.
 */
export interface ExportResult {
  ok: boolean;
  files: ExportedFile[];
  warnings: ExportDiagnostic[];
  errors: ExportDiagnostic[];
}

export interface Exporter {
  id: string;
  name: string;
  export(ir: ProjectIR, options?: ExportOptions): ExportResult;
}
