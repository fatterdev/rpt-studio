//! wasm-bindgen facade for the rpt-studio client runtime.
//!
//! Contract (docs/RUNTIME.md):
//! - `supported_format_versions()` → JSON `["0","1","2"]` (host-side gating per FORMAT.md;
//!   `"0"`/`"1"` migrate in memory, `"2"` executes directly).
//! - `render_to_html(irJson, dataJson, optionsJson)` → JSON `{ html, warnings }`,
//!   or rejects with an error message (invalid IR / unsupported schemaVersion).
//! - `render_to_pdf(irJson, dataJson, optionsJson)` → `{ bytes: Uint8Array,
//!   warnings: string }` (v2 byte-direct PDF, base-14 font strategy).
//! - `sample_data(irJson)` → JSON object — the deterministic sample data shared
//!   with the exporters, so bundled `index.html` samples render out of the box.

use std::collections::BTreeMap;

use rpt_core::container;
#[cfg(any(feature = "host", test))]
use rpt_core::v2::{Finding, Severity, ValidationReport};
use rpt_runtime_core::{RenderOptions, RuntimeTemplate};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

// ---------------------------------------------------------------------------
// Canonical v2 document surface (D015 / WP20)
// ---------------------------------------------------------------------------
//
// The extension host is the last v1 consumer: these three entry points are the
// single migration / validation / write implementation it uses (no TS mirror).
// They follow `rpt_core::v2` exactly:
//
// - `migrate_report` reads `"0"`/`"1"`/`"2"` through `from_json_str` (legacy
//   documents migrate in memory, v2 documents pass validation, future versions
//   are refused loudly) and returns `{ ir, warnings, migrated }`.
// - `validate_report` always answers with structured findings — even for a v2
//   document with hard errors (which `from_json_str` rejects).
// - `write_report` is the canonical save form: the v2 model re-serialized with
//   serde declaration key order, `"2"` only, a trailing newline, and the
//   always-present top-level registries (rpts-v2 §4).

#[cfg(any(feature = "host", test))]
fn error_finding(code: &str, message: impl Into<String>) -> Finding {
    Finding {
        severity: Severity::Error,
        code: code.to_string(),
        message: message.into(),
        path: None,
        node_id: None,
        expected: None,
        actual: None,
        hint: None,
    }
}

#[cfg(any(feature = "host", test))]
fn findings_json(report: &ValidationReport) -> String {
    serde_json::to_string(report).unwrap_or_else(|_| "{\"errors\":[],\"warnings\":[]}".to_string())
}

#[cfg(any(feature = "host", test))]
fn error_report(code: &str, message: impl Into<String>) -> ValidationReport {
    ValidationReport {
        errors: vec![error_finding(code, message)],
        warnings: Vec::new(),
    }
}

#[cfg(any(feature = "host", test))]
fn migrate_report_json(ir_json: &str) -> Result<String, String> {
    let loaded = rpt_core::v2::from_json_str(ir_json).map_err(|err| err.to_string())?;
    // The v0/v1 migration moves the legacy `assets[]` bytes out of the IR and
    // keys them by their new `image.source` path. The host must persist those
    // bytes (container promotion / `.rptz` pack) or the image is lost.
    let assets: BTreeMap<String, String> = loaded
        .assets
        .iter()
        .map(|(path, bytes)| (path.clone(), rpt_core::b64::encode(bytes)))
        .collect();
    serde_json::to_string(&serde_json::json!({
        "ir": loaded.ir,
        "warnings": loaded.warnings,
        "migrated": loaded.migrated,
        "assets": assets,
    }))
    .map_err(|err| err.to_string())
}

/// Structured validation that also works for a v2 document with hard errors
/// (it parses the model directly instead of going through `from_json_str`,
/// which rejects invalid documents). Never panics.
#[cfg(any(feature = "host", test))]
fn validate_report_json(ir_json: &str) -> String {
    let value: Value = match serde_json::from_str(ir_json) {
        Ok(value) => value,
        Err(err) => {
            return findings_json(&error_report(
                "read.invalid",
                format!("invalid JSON: {err}"),
            ));
        }
    };
    let version = match value.get("schemaVersion") {
        Some(Value::String(version)) => version.clone(),
        Some(other) => {
            return findings_json(&error_report(
                "schemaVersion.unsupported",
                format!("schemaVersion {other} is not a supported string"),
            ));
        }
        None => {
            return findings_json(&error_report(
                "schemaVersion.unsupported",
                "the document has no string schemaVersion",
            ));
        }
    };
    match version.as_str() {
        rpt_core::v2::SCHEMA_VERSION => {
            match serde_json::from_value::<rpt_core::v2::ProjectIr>(value) {
                Ok(ir) => findings_json(&ir.validate_report()),
                Err(err) => findings_json(&error_report(
                    "read.invalid",
                    format!("invalid v2 document: {err}"),
                )),
            }
        }
        "0" | "1" => {
            let legacy: rpt_core::ProjectIr = match serde_json::from_value(value) {
                Ok(legacy) => legacy,
                Err(err) => {
                    return findings_json(&error_report(
                        "read.invalid",
                        format!("invalid v{version} document: {err}"),
                    ));
                }
            };
            match rpt_core::v2::migrate(&legacy) {
                Ok(migrated) => findings_json(&migrated.ir.validate_report()),
                Err(err) => findings_json(&error_report(
                    "read.invalid",
                    format!("legacy migration failed: {err}"),
                )),
            }
        }
        other => findings_json(&error_report(
            "schemaVersion.unsupported",
            format!(
                "unsupported schemaVersion {other:?}; this reader accepts \"0\", \"1\" and \"2\""
            ),
        )),
    }
}

/// Canonical save form: read through the v2 reader (migrating legacy, validating
/// v2, refusing future versions), then serialize `"2"` only. A validation
/// failure rejects with the first findings joined into the message.
///
/// Legacy `assets[]` bytes ride `Loaded.assets`; this facade has no filesystem
/// context (the host keeps the legacy file untouched and WP21 materializes the
/// reportset companions), so the canonical text carries the `image.source`
/// paths and the ledger lists them as external references.
#[cfg(any(feature = "host", test))]
fn write_report_json(ir_json: &str) -> Result<String, String> {
    match rpt_core::v2::from_json_str(ir_json) {
        Ok(loaded) => {
            let mut text = loaded
                .ir
                .to_json_string(true)
                .map_err(|err| err.to_string())?;
            text.push('\n');
            Ok(text)
        }
        Err(rpt_core::v2::ReadError::Invalid(errors)) => {
            let details = errors
                .iter()
                .take(5)
                .map(|finding| {
                    let path = finding
                        .path
                        .as_deref()
                        .map(|path| format!(" at {path}"))
                        .unwrap_or_default();
                    format!("{}: {}{}", finding.code, finding.message, path)
                })
                .collect::<Vec<_>>()
                .join("; ");
            Err(format!(
                "the document fails v2 validation ({} error(s)): {details}",
                errors.len()
            ))
        }
        Err(err) => Err(err.to_string()),
    }
}

/// Migrate/read a `.rpts` document: returns JSON
/// `{ "ir": <v2 document>, "warnings": [...], "migrated": bool }`.
/// Rejects with the loud read/migration error text.
#[cfg(any(feature = "host", test))]
#[wasm_bindgen]
pub fn migrate_report(ir_json: &str) -> Result<String, JsValue> {
    migrate_report_json(ir_json).map_err(|err| JsValue::from_str(&err))
}

/// Structured v2 validation: returns JSON `{ "errors": [...], "warnings": [...] }`
/// (`rpt_core::v2::validate::Finding` shape). Works on invalid drafts too.
#[cfg(any(feature = "host", test))]
#[wasm_bindgen]
pub fn validate_report(ir_json: &str) -> String {
    validate_report_json(ir_json)
}

/// Canonical save form (`schemaVersion "2"`, stable key order, trailing newline).
/// Rejects when the document does not validate.
#[cfg(any(feature = "host", test))]
#[wasm_bindgen]
pub fn write_report(ir_json: &str) -> Result<String, JsValue> {
    write_report_json(ir_json).map_err(|err| JsValue::from_str(&err))
}

// ---------------------------------------------------------------------------
// MCP projection surface (D015 / WP22)
// ---------------------------------------------------------------------------
//
// The semantic view and the grid recompute are computed by the Rust core and
// never stored: the MCP server only orchestrates filesystem + JSON. Both are
// `host`-only — the web runtime stays lean.

#[cfg(any(feature = "host", test))]
fn findings_error_text(errors: &[rpt_core::v2::Finding]) -> String {
    let details = errors
        .iter()
        .take(5)
        .map(|finding| {
            let path = finding
                .path
                .as_deref()
                .map(|path| format!(" at {path}"))
                .unwrap_or_default();
            format!("{}: {}{}", finding.code, finding.message, path)
        })
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "the document fails v2 validation ({} error(s)): {details}",
        errors.len()
    )
}

/// The live semantic view (rpts-v2 §13): JSON text of the projection. Reads
/// through the v2 reader (legacy documents migrate in memory, hard errors are
/// loud) and never serializes base64 image bytes.
#[cfg(any(feature = "host", test))]
fn semantic_view_json(
    ir_json: &str,
    report_id: &str,
    form: &str,
    depth: u32,
) -> Result<String, String> {
    let loaded = rpt_core::v2::from_json_str(ir_json).map_err(|err| err.to_string())?;
    serde_json::to_string(&rpt_core::v2::semantic_view(
        &loaded.ir, report_id, form, depth,
    ))
    .map_err(|err| err.to_string())
}

/// The semantic view of a reportset (`reports://{id}/semantic-view`).
#[cfg(any(feature = "host", test))]
#[wasm_bindgen]
pub fn semantic_view(
    ir_json: &str,
    report_id: &str,
    form: &str,
    depth: u32,
) -> Result<String, JsValue> {
    semantic_view_json(ir_json, report_id, form, depth).map_err(|err| JsValue::from_str(&err))
}

/// Reads a document for the grid recompute. Unlike [`rpt_core::v2::from_json_str`]
/// this deliberately skips the coherence validation on **input**: the whole
/// point of the operation is that `gridRef` wins over a stale `frame`, so the
/// stale document must be readable. Shape/version errors are still loud, and
/// the result is validated after the recompute.
#[cfg(any(feature = "host", test))]
fn read_for_recompute(ir_json: &str) -> Result<rpt_core::v2::ProjectIr, String> {
    let value: Value =
        serde_json::from_str(ir_json).map_err(|err| format!("invalid JSON: {err}"))?;
    let version = match value.get("schemaVersion") {
        Some(Value::String(version)) => version.clone(),
        Some(other) => {
            return Err(format!("schemaVersion {other} is not a supported string"));
        }
        None => return Err("the document has no string schemaVersion".to_string()),
    };
    match version.as_str() {
        rpt_core::v2::SCHEMA_VERSION => {
            serde_json::from_value(value).map_err(|err| format!("invalid v2 document: {err}"))
        }
        "0" | "1" => {
            let legacy: rpt_core::ProjectIr = serde_json::from_value(value)
                .map_err(|err| format!("invalid v{version} document: {err}"))?;
            rpt_core::v2::migrate(&legacy)
                .map(|migrated| migrated.ir)
                .map_err(|err| format!("legacy migration failed: {err}"))
        }
        other => Err(format!(
            "unsupported schemaVersion {other:?}; this reader accepts \"0\", \"1\" and \"2\""
        )),
    }
}

/// Recomputes `frame.x`/`frame.width` from every `gridRef` (rpts-v2 §7
/// precedence) and validates the result: JSON `{ "ir": <document>, "changed": N }`.
#[cfg(any(feature = "host", test))]
fn recompute_grid_json(ir_json: &str) -> Result<String, String> {
    let mut ir = read_for_recompute(ir_json)?;
    let changed = rpt_core::v2::recompute_grid_frames(&mut ir);
    if let Err(errors) = ir.validate() {
        return Err(findings_error_text(&errors));
    }
    serde_json::to_string(&json!({ "ir": ir, "changed": changed })).map_err(|err| err.to_string())
}

#[cfg(any(feature = "host", test))]
#[wasm_bindgen]
pub fn recompute_grid(ir_json: &str) -> Result<String, JsValue> {
    recompute_grid_json(ir_json).map_err(|err| JsValue::from_str(&err))
}

// ---------------------------------------------------------------------------
// Sealed reportset `.rptz` (D016 / WP21)
// ---------------------------------------------------------------------------
//
// The codec lives in `rpt_core::container`; these facades only bridge the JSON
// boundary the extension host and the runtime package speak. The host build
// gets the admin surface (`pack_reportset`, `unpack_container`, the image
// normalizers); the web build keeps `load_bytes`/`probe_container` only, so the
// browser runtime stays lean and still renders straight from sealed bytes.

/// `(sample data bytes, assets by path)` for [`pack_reportset`].
#[cfg(any(feature = "host", test))]
type CompanionFiles = (Option<Vec<u8>>, BTreeMap<String, Vec<u8>>);

/// The companion files map of [`pack_reportset`]: a JSON object of
/// `{ "sample-data.json"?: "<base64>", "assets/…": "<base64>" }`.
#[cfg(any(feature = "host", test))]
fn parse_files_json(files_json: &str) -> Result<CompanionFiles, String> {
    let value: Value = serde_json::from_str(files_json)
        .map_err(|err| format!("invalid companion files JSON: {err}"))?;
    let map = value
        .as_object()
        .ok_or_else(|| "companion files must be a JSON object".to_string())?;
    let mut sample_data = None;
    let mut assets = BTreeMap::new();
    for (name, value) in map {
        let encoded = value
            .as_str()
            .ok_or_else(|| format!("companion file {name:?} must be a base64 string"))?;
        let bytes = rpt_core::b64::decode(encoded)
            .ok_or_else(|| format!("companion file {name:?} is not valid base64"))?;
        if name == container::SAMPLE_DATA_ENTRY {
            sample_data = Some(bytes);
        } else {
            assets.insert(name.clone(), bytes);
        }
    }
    Ok((sample_data, assets))
}

/// Packs a reportset: the exact manifest text (byte-for-byte) plus the
/// referenced assets and optional `sample-data.json` (rptz §3/§8). The manifest
/// is read through the v2 reader for validation and referenced-path collection,
/// but never re-serialized.
#[cfg(any(feature = "host", test))]
fn pack_reportset_bytes(manifest_json: &str, files_json: &str) -> Result<Vec<u8>, String> {
    let loaded = rpt_core::v2::from_json_str(manifest_json).map_err(|err| err.to_string())?;
    let (sample_data, assets) = parse_files_json(files_json)?;
    if let Some(sample) = &sample_data {
        serde_json::from_slice::<Value>(sample)
            .map_err(|err| format!("sample-data.json is not valid JSON: {err}"))?;
    }
    let referenced = rpt_core::v2::assets::collect_referenced_paths(&loaded.ir);
    let entries = container::reportset_entries(
        manifest_json.as_bytes(),
        sample_data.as_deref(),
        &referenced,
        &assets,
    )
    .map_err(|err| err.to_string())?;
    container::encode(&entries).map_err(|err| err.to_string())
}

#[cfg(any(feature = "host", test))]
fn unpack_container_json(bytes: &[u8]) -> Result<String, String> {
    let entries = container::decode(bytes).map_err(|err| err.to_string())?;
    let files: Vec<Value> = entries
        .iter()
        .map(|entry| {
            json!({
                "name": entry.name,
                "dataBase64": rpt_core::b64::encode(&entry.bytes),
            })
        })
        .collect();
    serde_json::to_string(&files).map_err(|err| err.to_string())
}

/// Unpacks a `.rptz` into its entries (table order): JSON
/// `[{ "name": "...", "dataBase64": "..." }]`. All §6 guards run inside the
/// codec before this shape exists.
#[cfg(any(feature = "host", test))]
#[wasm_bindgen]
pub fn unpack_container(bytes: &[u8]) -> Result<String, JsValue> {
    unpack_container_json(bytes).map_err(|err| JsValue::from_str(&err))
}

/// Packs the reportset described by `manifest_json` and `files_json` (see the
/// module comment) into `.rptz` bytes. Invalid manifests, unknown file keys
/// and missing referenced assets are loud errors.
#[cfg(any(feature = "host", test))]
#[wasm_bindgen]
pub fn pack_reportset(manifest_json: &str, files_json: &str) -> Result<Vec<u8>, JsValue> {
    pack_reportset_bytes(manifest_json, files_json).map_err(|err| JsValue::from_str(&err))
}

/// Loads a `.rptz` straight from its bytes (the web runtime path): JSON
/// `{ "manifest": "<report.rpts text>", "assets": { "assets/…": "<base64>" },
/// "sampleData": <parsed JSON or null> }`. The manifest is the exact UTF-8 text
/// of entry 0 — never re-serialized.
fn load_bytes_json(bytes: &[u8]) -> Result<String, String> {
    let entries = container::decode(bytes).map_err(|err| err.to_string())?;
    let manifest_entry = entries
        .iter()
        .find(|entry| entry.name == container::MANIFEST_ENTRY)
        .ok_or_else(|| format!("the container has no {} entry", container::MANIFEST_ENTRY))?;
    let manifest = std::str::from_utf8(&manifest_entry.bytes)
        .map_err(|_| "the report.rpts entry is not valid UTF-8".to_string())?;
    let mut assets = serde_json::Map::new();
    let mut sample_data = Value::Null;
    for entry in &entries {
        if entry.name == container::SAMPLE_DATA_ENTRY {
            sample_data = serde_json::from_slice(&entry.bytes)
                .map_err(|err| format!("invalid sample-data.json in the container: {err}"))?;
        } else if entry.name.starts_with(container::ASSETS_PREFIX) {
            assets.insert(
                entry.name.clone(),
                Value::String(rpt_core::b64::encode(&entry.bytes)),
            );
        }
    }
    serde_json::to_string(&json!({
        "manifest": manifest,
        "assets": assets,
        "sampleData": sample_data,
    }))
    .map_err(|err| err.to_string())
}

/// Decodes a `.rptz` into the runtime shape (see [`load_bytes_json`]).
#[wasm_bindgen]
pub fn load_bytes(bytes: &[u8]) -> Result<String, JsValue> {
    load_bytes_json(bytes).map_err(|err| JsValue::from_str(&err))
}

/// The importer `probe` contract for `.rptz` (rptz §7): magic + supported
/// `containerVersion`.
#[wasm_bindgen]
pub fn probe_container(bytes: &[u8]) -> bool {
    container::probe(bytes)
}

/// Externalizes embedded `data:` images into `assets/` files (the
/// `normalizeToFiles` core, rpts-v2 §5.6): JSON `{ "ir": <document>,
/// "files": { "assets/…": "<base64>" } }`.
#[cfg(any(feature = "host", test))]
fn externalize_images_json(ir_json: &str) -> Result<String, String> {
    let mut loaded = rpt_core::v2::from_json_str(ir_json).map_err(|err| err.to_string())?;
    let files = rpt_core::v2::assets::externalize_embedded_images(&mut loaded.ir)
        .map_err(|err| err.to_string())?;
    let files: BTreeMap<String, String> = files
        .into_iter()
        .map(|(path, bytes)| (path, rpt_core::b64::encode(&bytes)))
        .collect();
    serde_json::to_string(&json!({ "ir": loaded.ir, "files": files }))
        .map_err(|err| err.to_string())
}

#[cfg(any(feature = "host", test))]
#[wasm_bindgen]
pub fn externalize_images(ir_json: &str) -> Result<String, JsValue> {
    externalize_images_json(ir_json).map_err(|err| JsValue::from_str(&err))
}

/// Embeds path-referenced images into `data:` URIs (the `normalizeToEmbedded`
/// core): JSON `{ "ir": <document>, "embedded": n, "missing": [paths],
/// "unsupported": [paths] }`. Missing and unsupported files are reported, never
/// guessed.
#[cfg(any(feature = "host", test))]
fn embed_images_json(ir_json: &str, files_json: &str) -> Result<String, String> {
    let mut loaded = rpt_core::v2::from_json_str(ir_json).map_err(|err| err.to_string())?;
    let (_, assets) = parse_files_json(files_json)?;
    let report = rpt_core::v2::assets::embed_images(&mut loaded.ir, &assets);
    serde_json::to_string(&json!({
        "ir": loaded.ir,
        "embedded": report.embedded,
        "missing": report.missing,
        "unsupported": report.unsupported,
    }))
    .map_err(|err| err.to_string())
}

#[cfg(any(feature = "host", test))]
#[wasm_bindgen]
pub fn embed_images(ir_json: &str, files_json: &str) -> Result<String, JsValue> {
    embed_images_json(ir_json, files_json).map_err(|err| JsValue::from_str(&err))
}

/// Parses the optional options JSON (`""` = defaults).
fn parse_options(options_json: &str) -> Result<Value, JsValue> {
    if options_json.trim().is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_str(options_json)
            .map_err(|err| JsValue::from_str(&format!("invalid options: {err}")))
    }
}

/// The `assets` option: a `path -> base64 bytes` map for external
/// `image.source` files (rpts-v2 §5.6). Embedded `data:` URIs need no entry;
/// a missing path is a render-time `missingAsset` degradation, never a load
/// error.
fn parse_assets(options: &Value) -> Result<BTreeMap<String, Vec<u8>>, JsValue> {
    let Some(assets) = options.get("assets") else {
        return Ok(BTreeMap::new());
    };
    if assets.is_null() {
        return Ok(BTreeMap::new());
    }
    let Some(map) = assets.as_object() else {
        return Err(JsValue::from_str(
            "invalid options: `assets` must be an object of path -> base64 bytes",
        ));
    };
    let mut out = BTreeMap::new();
    for (path, value) in map {
        let Some(encoded) = value.as_str() else {
            return Err(JsValue::from_str(&format!(
                "invalid options: asset {path:?} must be a base64 string"
            )));
        };
        let bytes = rpt_core::b64::decode(encoded).ok_or_else(|| {
            JsValue::from_str(&format!(
                "invalid options: asset {path:?} is not valid base64"
            ))
        })?;
        out.insert(path.clone(), bytes);
    }
    Ok(out)
}

fn render_options(options: &Value) -> RenderOptions {
    RenderOptions {
        locale: options
            .get("locale")
            .and_then(|v| v.as_str())
            .map(str::to_string),
    }
}

fn load_template(
    ir_json: &str,
    assets: &BTreeMap<String, Vec<u8>>,
) -> Result<RuntimeTemplate, JsValue> {
    RuntimeTemplate::from_json_str(ir_json, assets)
        .map_err(|err| JsValue::from_str(&err.to_string()))
}

#[wasm_bindgen]
pub fn supported_format_versions() -> String {
    serde_json::to_string(rpt_runtime_core::supported_format_versions()).expect("serializable")
}

/// Compile-only gate for a lowered Rhai script on the same sandboxed engine the
/// runtime evaluates with (D014 / WP12): the designer's loss resolve and the
/// MCP `modify_report_layout` resolveLoss op must not write a script that the
/// engine cannot compile. The script is not evaluated (no data at edit time).
fn compile_expr_impl(source: &str) -> Result<(), String> {
    rpt_expr::compile(source).map(|_| ())
}

#[wasm_bindgen]
pub fn compile_expr(source: &str) -> Result<(), JsValue> {
    compile_expr_impl(source).map_err(|err| JsValue::from_str(&err))
}

#[wasm_bindgen]
pub fn render_to_html(
    ir_json: &str,
    data_json: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    let options = parse_options(options_json)?;
    let assets = parse_assets(&options)?;
    let template = load_template(ir_json, &assets)?;
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let parsed = render_options(&options);
    let result = rpt_runtime_core::render_template_to_html(&template, &data, &parsed)
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    serde_json::to_string(&result).map_err(|err| JsValue::from_str(&format!("{err}")))
}

/// Lays a document out into the backend-neutral layout snapshot
/// (`rpt_runtime_core::LayoutSnapshot`): page geometry and draw operations in
/// page-absolute millimetres plus structured diagnostics. This is the same
/// layout pipeline the HTML and PDF renders consume; the layout-parity harness
/// and the AI-assisted import flow call it through this facade.
#[wasm_bindgen]
pub fn render_layout(
    ir_json: &str,
    data_json: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    let options = parse_options(options_json)?;
    let assets = parse_assets(&options)?;
    let template = load_template(ir_json, &assets)?;
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let parsed = render_options(&options);
    let snapshot = rpt_runtime_core::render_template_to_layout(&template, &data, &parsed)
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    serde_json::to_string(&snapshot).map_err(|err| JsValue::from_str(&format!("{err}")))
}

/// Byte-direct PDF result: `bytes` is the PDF file (Uint8Array in JS), `ok`
/// says whether the render completed, and `warnings`/`errors` are the
/// JSON-encoded diagnostic lists (D018 / CE5).
#[wasm_bindgen]
pub struct PdfRender {
    ok: bool,
    bytes: Vec<u8>,
    warnings_json: String,
    errors_json: String,
}

#[wasm_bindgen]
impl PdfRender {
    #[wasm_bindgen(getter)]
    pub fn ok(&self) -> bool {
        self.ok
    }

    #[wasm_bindgen(getter)]
    pub fn bytes(&self) -> Vec<u8> {
        self.bytes.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn warnings(&self) -> String {
        self.warnings_json.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn errors(&self) -> String {
        self.errors_json.clone()
    }
}

#[wasm_bindgen]
pub fn render_to_pdf(
    ir_json: &str,
    data_json: &str,
    options_json: &str,
) -> Result<PdfRender, JsValue> {
    let options = parse_options(options_json)?;
    let assets = parse_assets(&options)?;
    let template = load_template(ir_json, &assets)?;
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let parsed = render_options(&options);
    let result = rpt_runtime_core::render_template_to_pdf(&template, &data, &parsed)
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    let warnings_json = serde_json::to_string(&result.warnings)
        .map_err(|err| JsValue::from_str(&format!("{err}")))?;
    let errors_json = serde_json::to_string(&result.errors)
        .map_err(|err| JsValue::from_str(&format!("{err}")))?;
    Ok(PdfRender {
        ok: result.ok,
        bytes: result.bytes,
        warnings_json,
        errors_json,
    })
}

#[wasm_bindgen]
pub fn sample_data(ir_json: &str) -> Result<String, JsValue> {
    let template = load_template(ir_json, &BTreeMap::new())?;
    Ok(rpt_export_core::sample_data::sample_data_json(
        template.ir(),
    ))
}

/// Encode one value to the barcode SVG (docs/FORMAT.md §Barcode) — the
/// designer preview and the engine-call hosts call the same encoder the
/// runtime renders with.
///
/// - `value`: the plain text to encode (strings and numbers are text; the
///   encoder rejects everything it cannot encode explicitly).
/// - `symbology`: `code128 | code39 | ean13 | qr` (closed set).
/// - `frame_json`: empty for the natural-size SVG, or
///   `{"width": mm, "height": mm}` for the frame-sized one.
///
/// Rejects with the encoder's error (the caller renders the empty box).
#[wasm_bindgen]
pub fn barcode_svg(value: &str, symbology: &str, frame_json: &str) -> Result<String, JsValue> {
    let sym = rpt_runtime_core::symbology_from_str(symbology)
        .ok_or_else(|| JsValue::from_str(&format!("unsupported symbology {symbology:?}")))?;
    let matrix =
        rpt_runtime_core::barcode_modules(sym, value).map_err(|e| JsValue::from_str(&e))?;
    if frame_json.trim().is_empty() {
        Ok(rpt_runtime_core::barcode_svg_natural("", "", "", &matrix))
    } else {
        let frame: serde_json::Value = serde_json::from_str(frame_json)
            .map_err(|err| JsValue::from_str(&format!("invalid frame: {err}")))?;
        let width = frame
            .get("width")
            .and_then(|v| v.as_f64())
            .filter(|w| *w > 0.0)
            .ok_or_else(|| JsValue::from_str("invalid frame: width missing"))?;
        let height = frame
            .get("height")
            .and_then(|v| v.as_f64())
            .filter(|h| *h > 0.0)
            .ok_or_else(|| JsValue::from_str("invalid frame: height missing"))?;
        Ok(rpt_runtime_core::barcode_svg_frame(&matrix, width, height))
    }
}

/// Resolve one `barcode` node to its SVG (the engine-call host map,
/// docs/FORMAT.md §Barcode): the node's symbology comes from the IR, the
/// value from its binding (expr → engine, path → data with the active loop
/// scopes) — the same resolution the runtime renders with. Rejects with the
/// typed message when the node is not a barcode or the value cannot be
/// encoded.
#[wasm_bindgen]
pub fn barcode_svg_by_node(
    ir_json: &str,
    data_json: &str,
    node_id: &str,
    scopes_json: &str,
    print_json: &str,
) -> Result<String, JsValue> {
    use rpt_runtime_core::eval::resolve_path;
    let template = load_template(ir_json, &BTreeMap::new())?;
    let ir = template.ir();
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let scopes: Vec<serde_json::Value> = serde_json::from_str(scopes_json)
        .map_err(|err| JsValue::from_str(&format!("invalid scopes: {err}")))?;
    let print: Option<serde_json::Value> = if print_json.trim().is_empty() {
        None
    } else {
        Some(
            serde_json::from_str(print_json)
                .map_err(|err| JsValue::from_str(&format!("invalid print state: {err}")))?,
        )
    };
    let node = ir
        .find_node_anywhere(node_id)
        .filter(|n| n.kind == rpt_core::NodeKind::Barcode)
        .ok_or_else(|| JsValue::from_str(&format!("barcode node {node_id:?} does not exist")))?;
    let symbology = node
        .barcode
        .as_ref()
        .expect("validate requires the def")
        .symbology;
    let binding = ir.bindings.iter().find(|b| b.node_id.as_str() == node_id);
    let scope_refs: Vec<rpt_runtime_core::eval::Scope> = scopes
        .iter()
        .map(|s| {
            (
                s.get("alias")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                s.get("row").unwrap_or(&serde_json::Value::Null),
            )
        })
        .collect();
    let value = match binding {
        Some(b) if b.expr.is_some() => rpt_runtime_core::eval_expr_with_variables(
            ir,
            &data,
            b.expr.as_ref().expect("checked above").source.as_str(),
            &scopes,
            print.as_ref(),
            template.variables(),
        )?,
        Some(b) if !b.field_path.trim().is_empty() => {
            resolve_path(b.field_path.as_str(), &scope_refs, &data)
                .cloned()
                .ok_or_else(|| {
                    JsValue::from_str(&format!(
                        "barcode {node_id:?} is bound to {:?} but the data has no value there",
                        b.field_path
                    ))
                })?
        }
        _ => {
            return Err(JsValue::from_str(&format!(
                "barcode {node_id:?} has no bindings entry (no fieldPath)"
            )));
        }
    };
    let text = rpt_runtime_core::barcode_value_string(&value).ok_or_else(|| {
        JsValue::from_str(&format!("barcode {node_id:?} resolved to a non-text value"))
    })?;
    let matrix =
        rpt_runtime_core::barcode_modules(symbology, &text).map_err(|e| JsValue::from_str(&e))?;
    match &node.frame {
        Some(frame) => Ok(rpt_runtime_core::barcode_svg_frame(
            &matrix,
            frame.width.as_f64(),
            frame.height.as_f64(),
        )),
        None => Ok(rpt_runtime_core::barcode_svg_natural("", "", "", &matrix)),
    }
}

/// Resolve one `crosstab` node to its rendered table (the engine-call host
/// map, docs/FORMAT.md §Crosstab): the def rides the IR, the matrix
/// aggregates over the row source against the data — the same walk the
/// runtime renders with. Rejects when the node is not a crosstab; a failed
/// walk renders the empty table (the warning stays with the caller
/// surface, like every engine-call map).
#[wasm_bindgen]
pub fn crosstab_html_by_node(
    ir_json: &str,
    data_json: &str,
    node_id: &str,
) -> Result<String, JsValue> {
    let template = load_template(ir_json, &BTreeMap::new())?;
    let ir = template.ir();
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let node = ir
        .find_node_anywhere(node_id)
        .filter(|n| n.kind == rpt_core::NodeKind::Crosstab)
        .ok_or_else(|| JsValue::from_str(&format!("crosstab node {node_id:?} does not exist")))?;
    let def = node.crosstab.as_ref().expect("validate requires the def");
    let mut diagnostics = Vec::new();
    let matrix = rpt_runtime_core::crosstab_matrix(ir, &data, def, node_id, &mut diagnostics);
    if let Some(error) = diagnostics.iter().find(|d| d.is_error()) {
        return Err(JsValue::from_str(&format!(
            "{}: {}",
            error.code, error.message
        )));
    }
    let render = rpt_runtime_core::crosstab_render(
        &matrix,
        rpt_core::field_format_for(&ir.fields, &def.measure_path),
    );
    // Even widths over the flow content box (a positioned placement fills its
    // frame through the runtime's own render — the facade serves flow).
    let (pw, _) = rpt_runtime_core::page_size_mm(ir);
    let m = &ir.page_setup.margins;
    let width = (pw - m.left.as_f64() - m.right.as_f64()).max(1.0);
    Ok(rpt_runtime_core::crosstab_table_html(
        node_id,
        "",
        &render,
        Some(width),
        def.grid,
    ))
}

/// Resolve one `chart` node to its rendered SVG (the engine-call host map,
/// docs/FORMAT.md §Chart): the def rides the IR, the points aggregate over
/// the row source against the data — the same walk the runtime renders with.
/// Rejects when the node is not a chart; a failed walk renders the empty
/// empty chart (the warning stays with the caller surface, like every
/// engine-call map).
#[wasm_bindgen]
pub fn chart_svg_by_node(ir_json: &str, data_json: &str, node_id: &str) -> Result<String, JsValue> {
    let template = load_template(ir_json, &BTreeMap::new())?;
    let ir = template.ir();
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let node = ir
        .find_node_anywhere(node_id)
        .filter(|n| n.kind == rpt_core::NodeKind::Chart)
        .ok_or_else(|| JsValue::from_str(&format!("chart node {node_id:?} does not exist")))?;
    let def = node.chart.as_ref().expect("validate requires the def");
    let mut diagnostics = Vec::new();
    let points = rpt_runtime_core::chart_points(ir, &data, def, node_id, &mut diagnostics);
    if let Some(error) = diagnostics.iter().find(|d| d.is_error()) {
        return Err(JsValue::from_str(&format!(
            "{}: {}",
            error.code, error.message
        )));
    }
    // The pinned layout over the flow content box at the pinned flow height
    // (a positioned placement fills its frame through the runtime's own
    // render — the facade serves flow).
    let (pw, _) = rpt_runtime_core::page_size_mm(ir);
    let m = &ir.page_setup.margins;
    let width = (pw - m.left.as_f64() - m.right.as_f64()).max(1.0);
    let shapes =
        rpt_runtime_core::chart_shapes(&points, width, rpt_runtime_core::CHART_FLOW_HEIGHT_MM);
    Ok(rpt_runtime_core::chart_svg(
        node_id,
        "",
        &shapes,
        Some(width),
    ))
}

/// The gauge SVG of one node (D018 / CE3, docs/FORMAT.md §Gauge) — the
/// designer preview's single source of truth.
#[wasm_bindgen]
pub fn gauge_svg_by_node(ir_json: &str, data_json: &str, node_id: &str) -> Result<String, JsValue> {
    let template = load_template(ir_json, &BTreeMap::new())?;
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let node = template
        .special_kinds()
        .get(node_id)
        .filter(|node| node.kind == rpt_core::NodeKind::Gauge)
        .ok_or_else(|| JsValue::from_str(&format!("gauge node {node_id:?} does not exist")))?;
    let def = node.gauge.as_ref().expect("validate requires the def");
    let (pw, _) = rpt_runtime_core::page_size_mm(template.ir());
    let m = &template.ir().page_setup.margins;
    let width = (pw - m.left.as_f64() - m.right.as_f64()).max(1.0);
    let value = rpt_runtime_core::eval_expr(
        template.ir(),
        &data,
        &format!("field(\"{}\")", def.value_path.replace('"', "\\\"")),
        &[],
        None,
    )
    .ok();
    let value = rpt_runtime_core::gauge_value(def, value.as_ref());
    if value.is_none() {
        return Err(JsValue::from_str(&format!(
            "gauge.failed: gauge {node_id:?} has no numeric value at {:?}",
            def.value_path
        )));
    }
    Ok(rpt_runtime_core::gauge_svg(
        node_id,
        "",
        def,
        value,
        width,
        rpt_runtime_core::GAUGE_FLOW_HEIGHT_MM,
    ))
}

/// The sparkline SVG of one node (D018 / CE3, docs/FORMAT.md §Sparkline).
#[wasm_bindgen]
pub fn sparkline_svg_by_node(
    ir_json: &str,
    data_json: &str,
    node_id: &str,
) -> Result<String, JsValue> {
    let template = load_template(ir_json, &BTreeMap::new())?;
    let ir = template.ir();
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let node = template
        .special_kinds()
        .get(node_id)
        .filter(|node| node.kind == rpt_core::NodeKind::Sparkline)
        .ok_or_else(|| JsValue::from_str(&format!("sparkline node {node_id:?} does not exist")))?;
    let def = node.sparkline.as_ref().expect("validate requires the def");
    let chart = rpt_runtime_core::sparkline::chart_def_for(def);
    let mut diagnostics = Vec::new();
    let points = rpt_runtime_core::chart_points(ir, &data, &chart, node_id, &mut diagnostics);
    if let Some(error) = diagnostics.iter().find(|d| d.is_error()) {
        return Err(JsValue::from_str(&format!(
            "{}: {}",
            error.code, error.message
        )));
    }
    let (pw, _) = rpt_runtime_core::page_size_mm(ir);
    let m = &ir.page_setup.margins;
    let width = (pw - m.left.as_f64() - m.right.as_f64()).max(1.0);
    Ok(rpt_runtime_core::sparkline_svg(
        node_id,
        "",
        def,
        &points,
        width,
        rpt_runtime_core::SPARKLINE_FLOW_HEIGHT_MM,
    ))
}

/// The map SVG of one node (D018 / CE3, docs/FORMAT.md §Map).
#[wasm_bindgen]
pub fn map_svg_by_node(ir_json: &str, data_json: &str, node_id: &str) -> Result<String, JsValue> {
    let template = load_template(ir_json, &BTreeMap::new())?;
    let ir = template.ir();
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let node = template
        .special_kinds()
        .get(node_id)
        .filter(|node| node.kind == rpt_core::NodeKind::Map)
        .ok_or_else(|| JsValue::from_str(&format!("map node {node_id:?} does not exist")))?;
    let def = node.map.as_ref().expect("validate requires the def");
    let mut diagnostics = Vec::new();
    let regions = rpt_runtime_core::map_regions(ir, &data, def, node_id, &mut diagnostics);
    if let Some(error) = diagnostics.iter().find(|d| d.is_error()) {
        return Err(JsValue::from_str(&format!(
            "{}: {}",
            error.code, error.message
        )));
    }
    let (pw, _) = rpt_runtime_core::page_size_mm(ir);
    let m = &ir.page_setup.margins;
    let width = (pw - m.left.as_f64() - m.right.as_f64()).max(1.0);
    Ok(rpt_runtime_core::map_svg(
        node_id,
        "",
        def,
        &regions,
        width,
        rpt_runtime_core::MAP_FLOW_HEIGHT_MM,
    ))
}

/// Evaluate one `bindings[].expr` script (docs/FORMAT.md §Expressions) on the
/// same engine the runtime renders with — the designer preview's single source
/// of truth (no TS mirror).
///
/// - `ir_json` / `data_json`: the `.rpts` document and the render data.
/// - `source`: the lowered Rhai script.
/// - `scopes_json`: the active loop scopes as `[{"alias": …, "row": …}]`
///   (rows are plain JSON values; the canvas collects them while walking).
/// - `print_json`: optional host print state (docs/RUNTIME.md) — page/record
///   counters and document properties.
///
/// Returns the JSON-encoded value, or rejects with the engine's error (the
/// caller reports the empty value).
#[wasm_bindgen]
pub fn eval_expr(
    ir_json: &str,
    data_json: &str,
    source: &str,
    scopes_json: &str,
    print_json: &str,
) -> Result<String, JsValue> {
    let template = load_template(ir_json, &BTreeMap::new())?;
    let ir = template.ir();
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let scopes: Vec<serde_json::Value> = serde_json::from_str(scopes_json)
        .map_err(|err| JsValue::from_str(&format!("invalid scopes: {err}")))?;
    let print: Option<serde_json::Value> = if print_json.trim().is_empty() {
        None
    } else {
        Some(
            serde_json::from_str(print_json)
                .map_err(|err| JsValue::from_str(&format!("invalid print state: {err}")))?,
        )
    };
    rpt_runtime_core::eval_expr_with_variables(
        ir,
        &data,
        source,
        &scopes,
        print.as_ref(),
        template.variables(),
    )
    .map(|value| serde_json::to_string(&value).unwrap_or_else(|_| "null".to_string()))
    .map_err(|err| JsValue::from_str(&err))
}

/// Report-scope totals keyed by total id (JSON `{ values, warnings }`) — the
/// exporter engine calls resolve against this map. Page-scope buckets need
/// pagination (the positioned renderer computes them; never this entry
/// point), group scope needs the repeat groups: both report
/// `UnresolvedTotal` warnings instead of guessed values.
#[wasm_bindgen]
pub fn compute_totals(ir_json: &str, data_json: &str) -> Result<String, JsValue> {
    let template = load_template(ir_json, &BTreeMap::new())?;
    let data: serde_json::Value = serde_json::from_str(data_json)
        .map_err(|err| JsValue::from_str(&format!("invalid data: {err}")))?;
    let result = rpt_runtime_core::compute_template_totals(&template, &data);
    serde_json::to_string(&result).map_err(|err| JsValue::from_str(&format!("{err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY_V1: &str = r#"{
        "schemaVersion": "1",
        "layout": "positioned",
        "meta": { "name": "Legacy" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "fields": [],
        "document": {
            "id": "root",
            "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
            "children": [
                {
                    "id": "f1",
                    "kind": "field",
                    "frame": { "x": 0, "y": 0, "width": 40, "height": 10 }
                }
            ]
        },
        "bindings": [ { "nodeId": "f1", "fieldPath": "a.b" } ],
        "repeats": [],
        "conditions": [],
        "visibilities": [],
        "losses": [],
        "decisions": [],
        "totals": [],
        "assets": []
    }"#;

    const INVALID_V2: &str = r#"{
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "Bad" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "fields": [],
        "dataSources": [],
        "document": {
            "id": "root",
            "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
            "children": [
                {
                    "id": "f1",
                    "kind": "field",
                    "frame": { "x": 0, "y": 0, "width": 40, "height": 10 },
                    "data": { "fieldPath": "" }
                }
            ]
        },
        "totals": [],
        "losses": [],
        "decisions": []
    }"#;

    #[test]
    fn migrate_report_migrates_v1_and_inlines_registries() {
        let result = migrate_report_json(LEGACY_V1).expect("v1 migrates");
        let value: Value = serde_json::from_str(&result).expect("migration result is JSON");
        assert_eq!(value["migrated"], true);
        assert_eq!(value["ir"]["schemaVersion"], "2");
        assert_eq!(value["ir"]["layout"], "positioned");
        assert_eq!(
            value["ir"]["document"]["children"][0]["data"]["fieldPath"],
            "a.b"
        );
        assert!(value["ir"].get("bindings").is_none());
        assert!(value["ir"].get("repeats").is_none());
        assert!(value["ir"].get("visibilities").is_none());
        assert!(value["ir"].get("assets").is_none());
        assert_eq!(value["warnings"], serde_json::json!([]));
    }

    #[test]
    fn migrate_report_returns_legacy_asset_bytes() {
        let png = [137u8, 80, 78, 71, 13, 10, 26, 10];
        let encoded = rpt_core::b64::encode(&png);
        let v1 = format!(
            r#"{{
                "schemaVersion": "1",
                "layout": "positioned",
                "meta": {{ "name": "Legacy image" }},
                "pageSetup": {{
                    "size": "A4",
                    "margins": {{ "top": 10, "right": 10, "bottom": 10, "left": 10 }}
                }},
                "fields": [],
                "document": {{
                    "id": "root",
                    "kind": "section",
                    "frame": {{ "x": 0, "y": 0, "width": 190, "height": 277 }},
                    "children": [
                        {{
                            "id": "logo",
                            "kind": "image",
                            "assetId": "logo",
                            "frame": {{ "x": 0, "y": 0, "width": 40, "height": 20 }}
                        }}
                    ]
                }},
                "bindings": [],
                "repeats": [],
                "conditions": [],
                "visibilities": [],
                "losses": [],
                "decisions": [],
                "totals": [],
                "assets": [
                    {{ "id": "logo", "mediaType": "image/png", "dataBase64": "{encoded}" }}
                ]
            }}"#
        );
        let result = migrate_report_json(&v1).expect("v1 with assets migrates");
        let value: Value = serde_json::from_str(&result).expect("migration result is JSON");
        assert_eq!(value["migrated"], true);
        assert_eq!(
            value["ir"]["document"]["children"][0]["image"]["source"],
            "assets/logo.png"
        );
        assert_eq!(value["assets"]["assets/logo.png"], encoded);
        assert_eq!(
            rpt_core::b64::decode(value["assets"]["assets/logo.png"].as_str().unwrap()).unwrap(),
            png
        );
    }

    #[test]
    fn validate_report_returns_errors_for_an_invalid_v2_report() {
        let report: Value =
            serde_json::from_str(&validate_report_json(INVALID_V2)).expect("report is JSON");
        let errors = report["errors"].as_array().expect("errors array");
        assert!(
            errors
                .iter()
                .any(|finding| finding["code"] == "node.data-field-path")
        );
        // `ValidationReport` skips empty lists: absent means no warnings.
        assert!(report.get("warnings").is_none());
    }

    #[test]
    fn validate_report_refuses_unsupported_versions_and_bad_json() {
        let unsupported: Value = serde_json::from_str(&validate_report_json(
            r#"{"schemaVersion":"9","meta":{"name":"future"}}"#,
        ))
        .expect("report is JSON");
        assert_eq!(
            unsupported["errors"][0]["code"],
            "schemaVersion.unsupported"
        );

        let invalid: Value =
            serde_json::from_str(&validate_report_json("{")).expect("report is JSON");
        assert_eq!(invalid["errors"][0]["code"], "read.invalid");
    }

    #[test]
    fn write_report_is_canonical_v2_and_round_trips() {
        let migrated = migrate_report_json(LEGACY_V1).expect("v1 migrates");
        let migrated: Value = serde_json::from_str(&migrated).expect("migration result is JSON");
        let ir_json = serde_json::to_string(&migrated["ir"]).expect("IR serializes");

        let text = write_report_json(&ir_json).expect("valid IR writes");
        assert!(text.starts_with("{\n  \"$schema\""));
        assert!(text.ends_with('\n'));
        let written: Value = serde_json::from_str(&text).expect("canonical text is JSON");
        assert_eq!(written["schemaVersion"], "2");
        assert_eq!(written["layout"], "positioned");
        assert_eq!(written["dataSources"], serde_json::json!([]));
        assert_eq!(written["totals"], serde_json::json!([]));
        assert_eq!(written["losses"], serde_json::json!([]));
        assert_eq!(written["decisions"], serde_json::json!([]));

        let again = write_report_json(&text).expect("canonical text re-reads");
        assert_eq!(text, again);
    }

    #[test]
    fn write_report_rejects_invalid_documents() {
        let error = write_report_json(INVALID_V2).expect_err("invalid v2 is refused");
        assert!(error.contains("node.data-field-path"), "{error}");
        let future =
            write_report_json(r#"{"schemaVersion":"9"}"#).expect_err("future versions are refused");
        assert!(future.contains("unsupported schemaVersion"), "{future}");
    }

    // --- MCP projection facades (D015 / WP22) ------------------------------

    const GRID_V2: &str = r#"{
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "Grid" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 20, "right": 20, "bottom": 20, "left": 20 },
            "grid": { "columns": 12 }
        },
        "fields": [],
        "dataSources": [],
        "document": {
            "id": "root",
            "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 170, "height": 257 },
            "children": [
                {
                    "id": "box",
                    "kind": "text",
                    "label": "Box",
                    "text": "x",
                    "frame": { "x": 42.5, "y": 0, "width": 85, "height": 10 },
                    "gridRef": { "col": 3, "span": 6 }
                }
            ]
        },
        "totals": [],
        "losses": [],
        "decisions": []
    }"#;

    #[test]
    fn semantic_view_facade_returns_the_projection() {
        let view: Value = serde_json::from_str(
            &semantic_view_json(GRID_V2, "grid", "file", 4).expect("view computes"),
        )
        .expect("view is JSON");
        assert_eq!(view["id"], "grid");
        assert_eq!(view["form"], "file");
        assert_eq!(view["schemaVersion"], "2");
        assert_eq!(view["layout"], "positioned");
        assert_eq!(view["page"]["grid"]["columns"], 12);
        assert_eq!(view["outline"][0]["id"], "box");
        assert_eq!(view["outline"][0]["label"], "Box");
        assert_eq!(view["outline"][0]["hideWhen"], "none");
        assert_eq!(view["ledger"]["losses"], 0);
    }

    #[test]
    fn semantic_view_facade_migrates_legacy_documents() {
        let view: Value = serde_json::from_str(
            &semantic_view_json(LEGACY_V1, "legacy", "legacy", 0).expect("legacy view computes"),
        )
        .expect("view is JSON");
        assert_eq!(view["schemaVersion"], "2");
        assert_eq!(view["layout"], "positioned");
        assert_eq!(view["outline"][0]["id"], "f1");
        assert_eq!(view["outline"][0]["data"]["fieldPath"], "a.b");
    }

    #[test]
    fn semantic_view_facade_refuses_invalid_documents() {
        let error = semantic_view_json(INVALID_V2, "bad", "file", 4)
            .expect_err("invalid documents are loud");
        assert!(error.contains("data.fieldPath"), "{error}");
    }

    #[test]
    fn recompute_grid_facade_applies_grid_precedence() {
        let mut stale: Value = serde_json::from_str(GRID_V2).expect("fixture is JSON");
        stale["document"]["children"][0]["frame"]["x"] = json!(1.0);
        stale["document"]["children"][0]["frame"]["width"] = json!(2.0);
        let result: Value = serde_json::from_str(
            &recompute_grid_json(&stale.to_string()).expect("grid recomputes"),
        )
        .expect("result is JSON");
        assert_eq!(result["changed"], 1);
        let frame = &result["ir"]["document"]["children"][0]["frame"];
        assert_eq!(frame["x"], 42.5);
        assert_eq!(frame["width"], 85.0);

        let again = serde_json::from_str::<Value>(
            &recompute_grid_json(&result["ir"].to_string()).expect("idempotent"),
        )
        .expect("result is JSON");
        assert_eq!(again["changed"], 0);
        assert_eq!(again["ir"], result["ir"]);
    }

    #[test]
    fn recompute_grid_facade_refuses_invalid_documents() {
        let error =
            recompute_grid_json(INVALID_V2).expect_err("invalid documents are refused loudly");
        assert!(error.contains("data.fieldPath"), "{error}");
    }

    #[test]
    fn compile_expr_accepts_a_valid_script_and_rejects_an_invalid_one() {
        compile_expr_impl("1 + 2 * 3").expect("a valid Rhai expression compiles");
        compile_expr_impl("let total = 0; for qty in [1, 2] { total += qty; } total")
            .expect("a valid Rhai script compiles");
        assert!(compile_expr_impl("if (").is_err());
    }

    #[test]
    fn options_parse_the_asset_map_and_locale() {
        let options = parse_options(r#"{"locale":"it","assets":{"assets/logo.png":"AQID"}}"#)
            .expect("valid options");
        let assets = parse_assets(&options).expect("valid asset map");
        assert_eq!(assets.get("assets/logo.png"), Some(&vec![1, 2, 3]));
        assert_eq!(render_options(&options).locale.as_deref(), Some("it"));
        assert!(
            parse_assets(&Value::Null)
                .expect("absent assets")
                .is_empty()
        );
    }

    // --- `.rptz` facades (D016 / WP21) -------------------------------------

    const SEALED_V2: &str = r#"{
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "Sealed" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "fields": [],
        "dataSources": [],
        "document": {
            "id": "root",
            "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
            "children": [
                {
                    "id": "logo",
                    "kind": "image",
                    "image": { "source": "assets/logo.png" },
                    "frame": { "x": 0, "y": 0, "width": 40, "height": 20 }
                }
            ]
        },
        "totals": [],
        "losses": [],
        "decisions": []
    }"#;

    fn companion_files(include_asset: bool) -> String {
        let mut files = serde_json::Map::new();
        files.insert(
            container::SAMPLE_DATA_ENTRY.to_string(),
            Value::String(rpt_core::b64::encode(br#"{"customer":{"name":"Ada"}}"#)),
        );
        if include_asset {
            files.insert(
                "assets/logo.png".to_string(),
                Value::String(rpt_core::b64::encode(&[137, 80, 78, 71, 13, 10, 26, 10])),
            );
        }
        // The ledger is a generated projection: never part of the entry set.
        files.insert(
            "loss-ledger.md".to_string(),
            Value::String(rpt_core::b64::encode(b"never packed")),
        );
        Value::Object(files).to_string()
    }

    #[test]
    fn pack_unpack_round_trip_preserves_manifest_and_order() {
        let bytes = pack_reportset_bytes(SEALED_V2, &companion_files(true)).expect("pack succeeds");
        assert!(probe_container(&bytes));

        let entries = container::decode(&bytes).expect("decode succeeds");
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["report.rpts", "sample-data.json", "assets/logo.png"]
        );
        assert_eq!(entries[0].bytes, SEALED_V2.as_bytes());
        assert!(!names.contains(&"loss-ledger.md"));

        let unpacked: Value =
            serde_json::from_str(&unpack_container_json(&bytes).unwrap()).unwrap();
        let unpacked = unpacked.as_array().unwrap();
        assert_eq!(unpacked[0]["name"], "report.rpts");
        assert_eq!(
            rpt_core::b64::decode(unpacked[0]["dataBase64"].as_str().unwrap()).unwrap(),
            SEALED_V2.as_bytes()
        );
        assert_eq!(unpacked[2]["name"], "assets/logo.png");
    }

    #[test]
    fn load_bytes_returns_manifest_assets_and_sample_data() {
        let bytes = pack_reportset_bytes(SEALED_V2, &companion_files(true)).expect("pack succeeds");
        let loaded: Value = serde_json::from_str(&load_bytes_json(&bytes).unwrap()).unwrap();
        assert_eq!(loaded["manifest"], SEALED_V2);
        assert_eq!(
            loaded["assets"]["assets/logo.png"],
            rpt_core::b64::encode(&[137, 80, 78, 71, 13, 10, 26, 10])
        );
        assert_eq!(loaded["sampleData"]["customer"]["name"], "Ada");
        assert!(loaded.get("loss-ledger.md").is_none());
    }

    #[test]
    fn pack_fails_loudly_on_missing_assets() {
        let error = pack_reportset_bytes(SEALED_V2, &companion_files(false))
            .expect_err("missing asset is loud");
        assert!(error.contains("assets/logo.png"), "{error}");
    }

    #[test]
    fn pack_rejects_invalid_sample_data() {
        let files = json!({
            "sample-data.json": rpt_core::b64::encode(b"{"),
            "assets/logo.png": rpt_core::b64::encode(&[137, 80, 78, 71, 13, 10, 26, 10]),
        })
        .to_string();
        let error =
            pack_reportset_bytes(SEALED_V2, &files).expect_err("invalid sample data is loud");
        assert!(error.contains("sample-data.json"), "{error}");
    }

    #[test]
    fn corrupt_and_future_containers_are_rejected() {
        let mut bytes =
            pack_reportset_bytes(SEALED_V2, &companion_files(true)).expect("pack succeeds");
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        assert!(container::decode(&bytes).is_err());
        assert!(load_bytes_json(&bytes).is_err());

        let mut future =
            pack_reportset_bytes(SEALED_V2, &companion_files(true)).expect("pack succeeds");
        future[4..6].copy_from_slice(&2u16.to_le_bytes());
        let error = load_bytes_json(&future).expect_err("future version is refused");
        assert!(error.contains("containerVersion"), "{error}");
        assert!(!probe_container(&future));
    }

    #[test]
    fn externalize_and_embed_images_round_trip() {
        let png = rpt_core::b64::encode(&[137, 80, 78, 71, 13, 10, 26, 10]);
        let manifest = format!(
            r#"{{
                "schemaVersion": "2",
                "layout": "positioned",
                "meta": {{ "name": "Images" }},
                "pageSetup": {{
                    "size": "A4",
                    "margins": {{ "top": 10, "right": 10, "bottom": 10, "left": 10 }}
                }},
                "fields": [],
                "dataSources": [],
                "document": {{
                    "id": "root",
                    "kind": "section",
                    "frame": {{ "x": 0, "y": 0, "width": 190, "height": 277 }},
                    "children": [
                        {{
                            "id": "logo",
                            "kind": "image",
                            "label": "Company Logo.PNG",
                            "image": {{ "source": "data:image/png;base64,{png}" }},
                            "frame": {{ "x": 0, "y": 0, "width": 40, "height": 20 }}
                        }}
                    ]
                }},
                "totals": [],
                "losses": [],
                "decisions": []
            }}"#
        );
        let externalized: Value =
            serde_json::from_str(&externalize_images_json(&manifest).unwrap()).unwrap();
        assert_eq!(
            externalized["ir"]["document"]["children"][0]["image"]["source"],
            "assets/company-logo.png"
        );
        assert_eq!(
            externalized["files"]["assets/company-logo.png"].as_str(),
            Some(png.as_str())
        );

        let files = json!({ "assets/company-logo.png": png }).to_string();
        let embedded: Value = serde_json::from_str(
            &embed_images_json(&externalized["ir"].to_string(), &files).unwrap(),
        )
        .unwrap();
        assert_eq!(embedded["embedded"], 1);
        assert!(
            embedded["ir"]["document"]["children"][0]["image"]["source"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );

        let missing: Value = serde_json::from_str(
            &embed_images_json(&externalized["ir"].to_string(), "{}").unwrap(),
        )
        .unwrap();
        assert_eq!(missing["missing"][0], "assets/company-logo.png");
    }
}
