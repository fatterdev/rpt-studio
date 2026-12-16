import type { ProjectIR } from "../ir";

export interface ImporterProbe {
  isReport: boolean;
  reason?: string;
}

export interface ImportResult {
  ir: ProjectIR;
  report: { source: string };
  /** Typed decode diagnostics (D018 / CE4) — never coverage rows. */
  diagnostics?: ImportDiagnostic[];
}

/** Mirrors `rpt_import_core::ImportDiagnostic` (docs/IMPORTS.md §Decode diagnostics). */
export interface ImportDiagnostic {
  code: string;
  severity: "warning" | "error";
  sourceRef: string;
  message: string;
}

export interface Importer {
  id: string;
  name: string;
  probe(bytes: Uint8Array): Promise<ImporterProbe>;
  import(bytes: Uint8Array, sourceName: string): Promise<ImportResult>;
}