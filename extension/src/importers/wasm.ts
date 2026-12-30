import { createRequire } from "node:module";
import * as path from "node:path";
import type * as vscode from "vscode";

// The wasm facade is not bundled: it lives under <extension>/vendor/rpt-import
// and is required at runtime (the nodejs glue resolves the adjacent .wasm via
// __dirname). All importers (Crystal, RDL, JRXML, BIRT, FRX, MRT, REPX) share
// this single module.
export interface RptImportWasm {
  probe(bytes: Uint8Array): string;
  /** Compile-only Rhai gate (D014 / WP12): throws on an invalid script. */
  compile_expr(source: string): void;
  import_report(bytes: Uint8Array, sourceName: string): string;
  probe_rdl(bytes: Uint8Array): string;
  import_rdl(bytes: Uint8Array, sourceName: string): string;
  probe_jrxml(bytes: Uint8Array): string;
  import_jrxml(bytes: Uint8Array, sourceName: string): string;
  probe_birt(bytes: Uint8Array): string;
  import_birt(bytes: Uint8Array, sourceName: string): string;
  probe_frx(bytes: Uint8Array): string;
  import_frx(bytes: Uint8Array, sourceName: string): string;
  probe_mrt(bytes: Uint8Array): string;
  import_mrt(bytes: Uint8Array, sourceName: string): string;
  probe_repx(bytes: Uint8Array): string;
  import_repx(bytes: Uint8Array, sourceName: string): string;
  /** AI-assisted import: decoded source facts (formula bodies, object
   * geometry, subreport inventory) for Crystal reports. Optional so older
   * vendored wasm builds keep loading in tests. */
  source_context?(bytes: Uint8Array): string;
  /** D019 / DM2: neutral data-model import (json-schema|json-sample|xsd|xml|csv|tsv|dataset). */
  import_data_model(format: string, bytes: Uint8Array): string;
  /** D019 / DM2: the deterministic sample of the models a v2 document declares. */
  model_sample_data(irJson: string): string;
}

let cached: RptImportWasm | undefined;

/**
 * Loads the vendored node wasm once from an extension root (the folder
 * containing `vendor/rpt-import/`). vscode-free so the MCP server can call it
 * with its own bundle root; the extension passes `context.extensionUri.fsPath`.
 */
export function initImportWasm(baseDir: string): void {
  cached =
    cached ??
    (createRequire(
      path.join(baseDir, "vendor", "rpt-import", "package.json")
    )(".") as RptImportWasm);
}

/** The loaded facade; throws when `initImportWasm` has not run. */
export function importWasm(): RptImportWasm {
  if (!cached) {
    throw new Error("the import wasm is not loaded (initImportWasm runs on activation)");
  }
  return cached;
}

export function loadImportWasm(extensionUri: vscode.Uri): RptImportWasm {
  initImportWasm(extensionUri.fsPath);
  return importWasm();
}
