import type * as vscode from "vscode";
import type { Importer } from "./types";
import { loadImportWasm } from "./wasm";

export function createMrtImporter(extensionUri: vscode.Uri): Importer {
  const load = () => loadImportWasm(extensionUri);
  return {
    id: "mrt",
    name: "Stimulsoft (.mrt, XML)",
    async probe(bytes) {
      return JSON.parse(load().probe_mrt(bytes));
    },
    async import(bytes, sourceName) {
      return JSON.parse(load().import_mrt(bytes, sourceName));
    },
  };
}