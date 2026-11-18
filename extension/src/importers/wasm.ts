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
}

let cached: RptImportWasm | undefined;

export function loadImportWasm(extensionUri: vscode.Uri): RptImportWasm {
  const mod: RptImportWasm =
    cached ??
    createRequire(
      path.join(extensionUri.fsPath, "vendor", "rpt-import", "package.json")
    )(".");
  cached = mod;
  return mod;
}