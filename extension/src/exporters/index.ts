export type { Exporter, ExportOptions, ExportedFile } from "./types";

import type * as vscode from "vscode";
import { createWasmExporters } from "./wasm";
import type { Exporter } from "./types";

export function listExporters(extensionUri: vscode.Uri): Exporter[] {
  return createWasmExporters(extensionUri);
}

export function getExporter(
  extensionUri: vscode.Uri,
  id: string
): Exporter | undefined {
  return listExporters(extensionUri).find((exporter) => exporter.id === id);
}