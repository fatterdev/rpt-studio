import { createRequire } from "node:module";
import * as path from "node:path";
import type * as vscode from "vscode";
import type { ProjectIR } from "../ir";
import type { ExportOptions, ExportResult, Exporter } from "./types";

interface RptExportWasm {
  export_report(irJson: string, exporterId: string, optionsJson: string): string;
}

let cached: RptExportWasm | undefined;

// The wasm facade is not bundled: it lives under <extension>/vendor/rpt-export and is
// required at runtime (the nodejs glue resolves the adjacent .wasm via __dirname).
function loadModule(extensionUri: vscode.Uri): RptExportWasm {
  const mod: RptExportWasm =
    cached ??
    createRequire(
      path.join(extensionUri.fsPath, "vendor", "rpt-export", "package.json")
    )(".");
  cached = mod;
  return mod;
}

const WASM_EXPORTERS: { id: string; name: string }[] = [
  { id: "handlebars", name: "Handlebars (HTML)" },
  { id: "liquid", name: "Liquid (HTML)" },
  { id: "razor", name: "Razor (ASP.NET / RazorLight)" },
  { id: "vue", name: "Vue (SFC)" },
];

export function createWasmExporters(extensionUri: vscode.Uri): Exporter[] {
  return WASM_EXPORTERS.map((meta) => ({
    ...meta,
    export(ir: ProjectIR, options?: ExportOptions): ExportResult {
      return JSON.parse(
        loadModule(extensionUri).export_report(
          JSON.stringify(ir),
          meta.id,
          JSON.stringify(options ?? {})
        )
      ) as ExportResult;
    },
  }));
}