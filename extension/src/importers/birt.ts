import type * as vscode from "vscode";
import type { Importer } from "./types";
import { loadImportWasm } from "./wasm";

export function createBirtImporter(extensionUri: vscode.Uri): Importer {
  const load = () => loadImportWasm(extensionUri);
  return {
    id: "birt",
    name: "Eclipse BIRT (.rptdesign)",
    async probe(bytes) {
      return JSON.parse(load().probe_birt(bytes));
    },
    async import(bytes, sourceName) {
      return JSON.parse(load().import_birt(bytes, sourceName));
    },
  };
}