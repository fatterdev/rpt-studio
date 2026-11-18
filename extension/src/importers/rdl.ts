import type * as vscode from "vscode";
import type { Importer } from "./types";
import { loadImportWasm } from "./wasm";

export function createRdlImporter(extensionUri: vscode.Uri): Importer {
  const load = () => loadImportWasm(extensionUri);
  return {
    id: "rdl",
    name: "SSRS Report (.rdl)",
    async probe(bytes) {
      return JSON.parse(load().probe_rdl(bytes));
    },
    async import(bytes, sourceName) {
      return JSON.parse(load().import_rdl(bytes, sourceName));
    },
  };
}