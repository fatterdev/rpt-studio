import type { ProjectIR } from "../ir";

export interface ImporterProbe {
  isReport: boolean;
  reason?: string;
}

export interface ImportResult {
  ir: ProjectIR;
  report: { source: string };
}

export interface Importer {
  id: string;
  name: string;
  probe(bytes: Uint8Array): Promise<ImporterProbe>;
  import(bytes: Uint8Array, sourceName: string): Promise<ImportResult>;
}