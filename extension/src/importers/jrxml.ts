import type * as vscode from "vscode";
import type { Importer } from "./types";
import { loadImportWasm } from "./wasm";

export function createJrxmlImporter(extensionUri: vscode.Uri): Importer {
  const load = () => loadImportWasm(extensionUri);
  return {
    id: "jrxml",
    name: "JasperReports (.jrxml)",
    async probe(bytes) {
      return JSON.parse(load().probe_jrxml(bytes));
    },
    async import(bytes, sourceName) {
      return JSON.parse(load().import_jrxml(bytes, sourceName));
    },
  };
}