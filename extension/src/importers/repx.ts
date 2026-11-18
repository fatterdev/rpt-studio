import type * as vscode from "vscode";
import type { Importer } from "./types";
import { loadImportWasm } from "./wasm";

export function createRepxImporter(extensionUri: vscode.Uri): Importer {
  const load = () => loadImportWasm(extensionUri);
  return {
    id: "repx",
    name: "DevExpress XtraReports (.repx)",
    async probe(bytes) {
      return JSON.parse(load().probe_repx(bytes));
    },
    async import(bytes, sourceName) {
      return JSON.parse(load().import_repx(bytes, sourceName));
    },
  };
}