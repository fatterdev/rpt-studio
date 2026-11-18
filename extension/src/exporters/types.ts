import type { ProjectIR } from "../ir";

export interface ExportOptions {
  razorNamespace?: string;
}

export interface ExportedFile {
  path: string;
  content: string;
}

export interface Exporter {
  id: string;
  name: string;
  export(ir: ProjectIR, options?: ExportOptions): ExportedFile[];
}