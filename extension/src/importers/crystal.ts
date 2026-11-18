import type * as vscode from "vscode";
import type { Importer } from "./types";
import { loadImportWasm } from "./wasm";

export function createCrystalImporter(extensionUri: vscode.Uri): Importer {
  const load = () => loadImportWasm(extensionUri);
  return {
    id: "crystal",
    name: "Crystal Reports (.rpt)",
    async probe(bytes) {
      return JSON.parse(load().probe(bytes));
    },
    async import(bytes, sourceName) {
      return JSON.parse(load().import_report(bytes, sourceName));
    },
  };
}