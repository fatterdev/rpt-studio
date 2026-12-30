// Canonical v2 document facade (D015 / WP20 / WP22): the single migration /
// validation / write / render implementation shared by the extension host and
// the MCP server. The heavy lifting lives in the Rust core
// (`crates/rpt-runtime-wasm` → `rpt_core::v2`, `rpt_runtime_core`); this
// wrapper only loads the vendored node wasm and types the JSON boundary.
//
// No `vscode` import: the MCP stdio server bundles this module under plain
// Node. The extension passes `context.extensionUri.fsPath` to
// `initCoreWasm`; the server passes its own extension root.
import { createRequire } from "node:module";
import * as path from "node:path";
import type { ProjectIR } from "./ir";

/** One structured validation finding (`rpt_core::v2::validate::Finding`). */
export interface CoreFinding {
  severity: "error" | "warning";
  code: string;
  message: string;
  path?: string;
  nodeId?: string;
  expected?: string;
  actual?: string;
  hint?: string;
}

export interface CoreValidationReport {
  errors: CoreFinding[];
  warnings: CoreFinding[];
}

export interface CoreMigrateResult {
  ir: ProjectIR;
  warnings: CoreFinding[];
  migrated: boolean;
  /** Legacy `assets[]` bytes keyed by their new `image.source` path (base64).
   * Empty for a v2 direct read. The host must persist these on promotion/pack. */
  assets: Record<string, string>;
}

/** One `.rptz` entry from `unpack_container` (table order, base64 bytes). */
export interface CoreUnpackedEntry {
  name: string;
  dataBase64: string;
}

/** The runtime-facing shape of `load_bytes` (docs/formats/rptz.md §10). */
export interface CoreLoadedReportset {
  /** The exact `report.rpts` UTF-8 text — never re-serialized. */
  manifest: string;
  /** `assets/*` entries as base64 strings, ready for `RenderOptions.assets`. */
  assets: Record<string, string>;
  /** Parsed `sample-data.json`, or null when the container has none. */
  sampleData: unknown;
}

/** `externalize_images` result (normalizeToFiles core). */
export interface CoreExternalizeResult {
  ir: ProjectIR;
  /** New `assets/*` files as base64 strings. */
  files: Record<string, string>;
}

/** `embed_images` result (normalizeToEmbedded core). */
export interface CoreEmbedResult {
  ir: ProjectIR;
  embedded: number;
  missing: string[];
  unsupported: string[];
}

/** The `recompute_grid` facade result (rpts-v2 §7 precedence). */
export interface CoreRecomputeGridResult {
  ir: ProjectIR;
  changed: number;
}

/** One structured runtime diagnostic (D018 / CE5, docs/RUNTIME.md). */
export interface CoreRuntimeDiagnostic {
  code: string;
  severity: "error" | "warning";
  message: string;
  nodeId?: string;
  path?: string;
  fieldPath?: string;
  [key: string]: unknown;
}

/** Compatibility alias: the warning list uses the same shape. */
export type CoreRuntimeWarning = CoreRuntimeDiagnostic;

/** The `render_to_html` result (docs/RUNTIME.md). */
export interface CoreHtmlRender {
  ok: boolean;
  html: string;
  warnings: CoreRuntimeDiagnostic[];
  errors: CoreRuntimeDiagnostic[];
}

interface RptCoreWasm {
  migrate_report(irJson: string): string;
  validate_report(irJson: string): string;
  write_report(irJson: string): string;
  compile_expr(source: string): void;
  semantic_view(irJson: string, reportId: string, form: string, depth: number): string;
  recompute_grid(irJson: string): string;
  pack_reportset(manifestJson: string, filesJson: string): Uint8Array;
  unpack_container(bytes: Uint8Array): string;
  load_bytes(bytes: Uint8Array): string;
  probe_container(bytes: Uint8Array): boolean;
  externalize_images(irJson: string): string;
  embed_images(irJson: string, filesJson: string): string;
  render_to_html(irJson: string, dataJson: string, optionsJson: string): string;
  render_layout(irJson: string, dataJson: string, optionsJson: string): string;
  render_to_pdf(irJson: string, dataJson: string, optionsJson: string): {
    ok: boolean;
    bytes: Uint8Array;
    warnings: string;
    errors: string;
  };
  sample_data(irJson: string): string;
}

let cached: RptCoreWasm | undefined;

/**
 * Loads the vendored node wasm once. `baseDir` is the extension root (the
 * folder containing `vendor/rpt-runtime/`): the extension host passes
 * `context.extensionUri.fsPath`, the MCP server its bundled `dist/..` root.
 */
export function initCoreWasm(baseDir: string): void {
  cached =
    cached ??
    (createRequire(
      path.join(baseDir, "vendor", "rpt-runtime", "package.json")
    )(".") as RptCoreWasm);
}

function core(): RptCoreWasm {
  if (!cached) {
    throw new Error("the v2 core wasm is not loaded (initCoreWasm runs on activation)");
  }
  return cached;
}

/** Reads a `.rpts` document: legacy `"0"`/`"1"` migrate in memory, `"2"` is
 * validated directly, future versions are refused loudly. */
export function migrateReport(text: string): CoreMigrateResult {
  const result = JSON.parse(core().migrate_report(text)) as CoreMigrateResult;
  return { ...result, assets: result.assets ?? {} };
}

/** Structured validation (errors + warnings), works on invalid drafts too. */
export function validateReport(text: string): CoreValidationReport {
  // The Rust report skips empty lists (`skip_serializing_if`): normalize so
  // callers can always read both arrays.
  const parsed = JSON.parse(core().validate_report(text)) as Partial<CoreValidationReport>;
  return { errors: parsed.errors ?? [], warnings: parsed.warnings ?? [] };
}

/** Canonical save form: `schemaVersion "2"`, serde key order, trailing newline.
 * Throws the validation findings when the document does not validate. */
export function writeReport(text: string): string {
  return core().write_report(text);
}

/** Compile-only gate for a lowered Rhai script (D014 / WP12): throws on a
 * script the sandboxed engine cannot compile. The designer resolve and the
 * MCP resolveLoss op use the same engine. */
export function compileExpr(source: string): void {
  core().compile_expr(source);
}

/** The canonical text of a live document (the single save form). */
export function canonicalIrText(ir: ProjectIR): string {
  return writeReport(JSON.stringify(ir));
}

/** The live semantic view (rpts-v2 §13): a projection, never stored. */
export function semanticView(
  irJson: string,
  reportId: string,
  form: string,
  depth: number
): unknown {
  return JSON.parse(core().semantic_view(irJson, reportId, form, depth)) as unknown;
}

/** Recomputes `frame.x`/`frame.width` from every `gridRef` (rpts-v2 §7) and
 * validates the result. A stale frame is repaired, never rejected. */
export function recomputeGrid(irJson: string): CoreRecomputeGridResult {
  return JSON.parse(core().recompute_grid(irJson)) as CoreRecomputeGridResult;
}

/** Renders a document to HTML through the runtime (docs/RUNTIME.md). */
export function renderToHtml(
  irJson: string,
  dataJson: string,
  optionsJson: string
): CoreHtmlRender {
  const parsed = JSON.parse(
    core().render_to_html(irJson, dataJson, optionsJson)
  ) as Partial<CoreHtmlRender>;
  return {
    ok: parsed.ok ?? true,
    html: parsed.html ?? "",
    warnings: parsed.warnings ?? [],
    errors: parsed.errors ?? [],
  };
}

/** One draw operation of the runtime layout snapshot (page-absolute mm). */
export interface CoreLayoutOp {
  kind: "text" | "rect" | "line" | "image" | "polygon" | "path";
  [key: string]: unknown;
}

/** One laid-out page of the runtime layout snapshot. */
export interface CoreLayoutPage {
  number: number;
  widthMm: number;
  heightMm: number;
  ops: CoreLayoutOp[];
}

/** The backend-neutral layout snapshot (the same pipeline HTML/PDF consume). */
export interface CoreLayoutSnapshot {
  pageWidthMm: number;
  pageHeightMm: number;
  pages: CoreLayoutPage[];
  warnings: CoreRuntimeDiagnostic[];
  errors: CoreRuntimeDiagnostic[];
}

/** Lays a document out into the serializable layout snapshot. */
export function renderLayout(
  irJson: string,
  dataJson: string,
  optionsJson: string
): CoreLayoutSnapshot {
  return JSON.parse(core().render_layout(irJson, dataJson, optionsJson)) as CoreLayoutSnapshot;
}

/** Renders a document to PDF bytes (the byte-direct v2 writer). */
export function renderToPdf(
  irJson: string,
  dataJson: string,
  optionsJson: string
): { ok: boolean; bytes: Uint8Array; warnings: CoreRuntimeWarning[]; errors: CoreRuntimeWarning[] } {
  const render = core().render_to_pdf(irJson, dataJson, optionsJson);
  const warnings = JSON.parse(render.warnings) as CoreRuntimeWarning[];
  const errors = JSON.parse(render.errors) as CoreRuntimeWarning[];
  return { ok: render.ok, bytes: render.bytes, warnings, errors };
}

/** The deterministic sample data shared with the exporters (docs/RUNTIME.md). */
export function sampleData(irJson: string): unknown {
  return JSON.parse(core().sample_data(irJson)) as unknown;
}

// ── sealed reportset (`.rptz`, D016 / WP21) ──────────────────────────────────
// The codec is `rpt_core::container` inside the wasm; the host only reads
// files, base64s them and hands the exact manifest text over. There is no
// compression code in TypeScript.

/** Packs the exact manifest text plus companion files
 * (`{ "sample-data.json"?: base64, "assets/…": base64 }`) into `.rptz` bytes.
 * The manifest is never re-serialized; missing referenced assets are loud. */
export function packReportset(manifestJson: string, filesJson: string): Uint8Array {
  return core().pack_reportset(manifestJson, filesJson);
}

/** Unpacks `.rptz` bytes into their entries (table order, base64 payloads). */
export function unpackContainer(bytes: Uint8Array): CoreUnpackedEntry[] {
  return JSON.parse(core().unpack_container(bytes)) as CoreUnpackedEntry[];
}

/** Decodes `.rptz` bytes into the runtime shape: exact manifest text, base64
 * assets and parsed sample data. */
export function loadBytes(bytes: Uint8Array): CoreLoadedReportset {
  return JSON.parse(core().load_bytes(bytes)) as CoreLoadedReportset;
}

/** The `.rptz` probe contract (magic + supported `containerVersion`). */
export function probeContainer(bytes: Uint8Array): boolean {
  return core().probe_container(bytes);
}

/** Embedded `data:` images → `assets/` files (the explicit normalizeToFiles
 * core; the naming/dedup rule lives in Rust, never duplicated here). */
export function externalizeImages(irJson: string): CoreExternalizeResult {
  return JSON.parse(core().externalize_images(irJson)) as CoreExternalizeResult;
}

/** Path-referenced images → `data:` URIs (the explicit normalizeToEmbedded
 * core). Missing/unsupported files are reported, never guessed. */
export function embedImages(irJson: string, filesJson: string): CoreEmbedResult {
  return JSON.parse(core().embed_images(irJson, filesJson)) as CoreEmbedResult;
}
