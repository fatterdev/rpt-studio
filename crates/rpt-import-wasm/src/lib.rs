//! wasm-bindgen facade for rpt-studio importers.
//!
//! Contract (docs/ARCHITECTURE.md, plugin contracts; WP18):
//! - `probe(bytes)` → JSON `{ isReport, reason? }` — never throws for a non-report.
//! - `import_report(bytes, sourceName)` → JSON `{ ir, report: { source } }`
//!   where `ir` is the **v2** document (`schemaVersion "2"`, inline
//!   `data`/`repeat`/`condition`/`hideWhen`/`totalId`, self-contained image
//!   sources, inert `dataSources[]`), with the loss ledger in `ir.losses`;
//!   rejects with an error message for undecodable input. No v0/v1 registry is
//!   ever serialized.

use rpt_import_core::{
    BirtImportOptions, CrystalImportOptions, FrxImportOptions, JrxmlImportOptions,
    MrtImportOptions, RdlImportOptions, RepxImportOptions,
};
use wasm_bindgen::prelude::*;

/// Compile-only expression gate (D014 / WP12): a resolve patch that writes a
/// script must compile on the same sandboxed engine the importers use before
/// the ledger row leaves `losses[]`.
#[wasm_bindgen]
pub fn compile_expr(source: &str) -> Result<(), JsValue> {
    rpt_expr::compile(source)
        .map(|_| ())
        .map_err(|err| JsValue::from_str(&err))
}

#[wasm_bindgen]
pub fn probe(bytes: &[u8]) -> String {
    match rpt_reader::Rpt::read(bytes) {
        Ok(_) => serde_json::json!({ "isReport": true }).to_string(),
        Err(err) => serde_json::json!({
            "isReport": false,
            "reason": format!("{err}"),
        })
        .to_string(),
    }
}

#[wasm_bindgen]
pub fn import_report(bytes: &[u8], source_name: &str) -> Result<String, JsValue> {
    // D018 / CE4: the decode boundary is typed too — a reader failure is the
    // same `import.invalid-source` code the native harness asserts, never a
    // bare reader message.
    let rpt = rpt_reader::Rpt::read(bytes).map_err(|err| {
        JsValue::from_str(&format!(
            "{} (source): {err}",
            rpt_import_core::ImportError::INVALID_SOURCE
        ))
    })?;
    let decode_notes = decode_notes(rpt.decode_coverage());
    let imported = rpt_import_core::import_crystal(
        rpt.report(),
        &CrystalImportOptions {
            source_name: source_name.to_string(),
            decode_notes,
        },
    )
    .map_err(|err| JsValue::from_str(&err.to_string()))?;
    serde_json::to_string(&imported).map_err(|err| JsValue::from_str(&format!("{err}")))
}

#[wasm_bindgen]
pub fn probe_rdl(bytes: &[u8]) -> String {
    match rpt_import_core::probe_rdl(bytes) {
        Ok(()) => serde_json::json!({ "isReport": true }).to_string(),
        Err(reason) => serde_json::json!({
            "isReport": false,
            "reason": reason,
        })
        .to_string(),
    }
}

#[wasm_bindgen]
pub fn import_rdl(bytes: &[u8], source_name: &str) -> Result<String, JsValue> {
    let imported = rpt_import_core::import_rdl(
        bytes,
        &RdlImportOptions {
            source_name: source_name.to_string(),
        },
    )
    .map_err(|err| JsValue::from_str(&err.to_string()))?;
    serde_json::to_string(&imported).map_err(|err| JsValue::from_str(&format!("{err}")))
}

#[wasm_bindgen]
pub fn probe_jrxml(bytes: &[u8]) -> String {
    match rpt_import_core::probe_jrxml(bytes) {
        Ok(()) => serde_json::json!({ "isReport": true }).to_string(),
        Err(reason) => serde_json::json!({
            "isReport": false,
            "reason": reason,
        })
        .to_string(),
    }
}

#[wasm_bindgen]
pub fn import_jrxml(bytes: &[u8], source_name: &str) -> Result<String, JsValue> {
    let imported = rpt_import_core::import_jrxml(
        bytes,
        &JrxmlImportOptions {
            source_name: source_name.to_string(),
        },
    )
    .map_err(|err| JsValue::from_str(&err.to_string()))?;
    serde_json::to_string(&imported).map_err(|err| JsValue::from_str(&format!("{err}")))
}

#[wasm_bindgen]
pub fn probe_birt(bytes: &[u8]) -> String {
    match rpt_import_core::probe_birt(bytes) {
        Ok(()) => serde_json::json!({ "isReport": true }).to_string(),
        Err(reason) => serde_json::json!({
            "isReport": false,
            "reason": reason,
        })
        .to_string(),
    }
}

#[wasm_bindgen]
pub fn import_birt(bytes: &[u8], source_name: &str) -> Result<String, JsValue> {
    let imported = rpt_import_core::import_birt(
        bytes,
        &BirtImportOptions {
            source_name: source_name.to_string(),
        },
    )
    .map_err(|err| JsValue::from_str(&err.to_string()))?;
    serde_json::to_string(&imported).map_err(|err| JsValue::from_str(&format!("{err}")))
}

#[wasm_bindgen]
pub fn probe_frx(bytes: &[u8]) -> String {
    match rpt_import_core::probe_frx(bytes) {
        Ok(()) => serde_json::json!({ "isReport": true }).to_string(),
        Err(reason) => serde_json::json!({
            "isReport": false,
            "reason": reason,
        })
        .to_string(),
    }
}

#[wasm_bindgen]
pub fn import_frx(bytes: &[u8], source_name: &str) -> Result<String, JsValue> {
    let imported = rpt_import_core::import_frx(
        bytes,
        &FrxImportOptions {
            source_name: source_name.to_string(),
        },
    )
    .map_err(|err| JsValue::from_str(&err.to_string()))?;
    serde_json::to_string(&imported).map_err(|err| JsValue::from_str(&format!("{err}")))
}

#[wasm_bindgen]
pub fn probe_mrt(bytes: &[u8]) -> String {
    match rpt_import_core::probe_mrt(bytes) {
        Ok(()) => serde_json::json!({ "isReport": true }).to_string(),
        Err(reason) => serde_json::json!({
            "isReport": false,
            "reason": reason,
        })
        .to_string(),
    }
}

#[wasm_bindgen]
pub fn import_mrt(bytes: &[u8], source_name: &str) -> Result<String, JsValue> {
    let imported = rpt_import_core::import_mrt(
        bytes,
        &MrtImportOptions {
            source_name: source_name.to_string(),
        },
    )
    .map_err(|err| JsValue::from_str(&err.to_string()))?;
    serde_json::to_string(&imported).map_err(|err| JsValue::from_str(&format!("{err}")))
}

#[wasm_bindgen]
pub fn probe_repx(bytes: &[u8]) -> String {
    match rpt_import_core::probe_repx(bytes) {
        Ok(()) => serde_json::json!({ "isReport": true }).to_string(),
        Err(reason) => serde_json::json!({
            "isReport": false,
            "reason": reason,
        })
        .to_string(),
    }
}

#[wasm_bindgen]
pub fn import_repx(bytes: &[u8], source_name: &str) -> Result<String, JsValue> {
    let imported = rpt_import_core::import_repx(
        bytes,
        &RepxImportOptions {
            source_name: source_name.to_string(),
        },
    )
    .map_err(|err| JsValue::from_str(&err.to_string()))?;
    serde_json::to_string(&imported).map_err(|err| JsValue::from_str(&format!("{err}")))
}

/// Neutral data-model import (D019 / DM2): `format` is one of
/// `json-schema|json-sample|xsd|xml|csv|tsv|dataset` (documented aliases
/// accepted); `bytes` is the UTF-8 source. Returns the `DataModel` JSON
/// (`docs/formats/rpts-v2.md` §9.1) or rejects with `code at path: message`.
#[wasm_bindgen]
pub fn import_data_model(format: &str, bytes: &[u8]) -> Result<String, JsValue> {
    import_data_model_impl(format, bytes).map_err(|err| JsValue::from_str(&err))
}

/// Native-testable body of [`import_data_model`] (no wasm-bindgen values).
fn import_data_model_impl(format: &str, bytes: &[u8]) -> Result<String, String> {
    let parsed = rpt_model_core::ModelFormat::from_id(format).ok_or_else(|| {
        let ids: Vec<&str> = rpt_model_core::ModelFormat::ALL
            .iter()
            .map(|format| format.id())
            .collect();
        format!(
            "model.format at /: unknown format {format:?}; expected {}",
            ids.join("|")
        )
    })?;
    let model = rpt_model_core::parse_model(parsed, bytes).map_err(|err| err.to_string())?;
    serde_json::to_string(&model).map_err(|err| format!("model.serialize at /: {err}"))
}

/// Deterministic sample data for the models a v2 document declares
/// (`dataSources[].model`): the merged `{root: value}` object as pretty JSON
/// with a trailing newline (the `sample-data.json` shape).
#[wasm_bindgen]
pub fn model_sample_data(ir_json: &str) -> Result<String, JsValue> {
    model_sample_data_impl(ir_json).map_err(|err| JsValue::from_str(&err))
}

/// Native-testable body of [`model_sample_data`].
fn model_sample_data_impl(ir_json: &str) -> Result<String, String> {
    let value: serde_json::Value =
        serde_json::from_str(ir_json).map_err(|err| format!("ir.syntax at /: {err}"))?;
    let loaded =
        rpt_core::v2::from_json_value(value).map_err(|err| format!("ir.read at /: {err}"))?;
    rpt_model_core::ir_sample_data_json(&loaded.ir).map_err(|err| err.to_string())
}

fn decode_notes(coverage: rpt_reader::DecodeCoverage) -> Vec<String> {
    let mut notes = Vec::new();
    for stream in &coverage.streams {
        let has_issues = stream.unknown_records > 0
            || stream.uncovered_bytes > 0
            || stream.decode_error.is_some();
        if !has_issues {
            continue;
        }
        let types = if stream.unknown_types.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = stream
                .unknown_types
                .iter()
                .map(|t| format!("{t:#06x}"))
                .collect();
            format!(" types {list:?},")
        };
        let err = stream
            .decode_error
            .as_ref()
            .map(|e| format!("; decode error: {e}"))
            .unwrap_or_default();
        notes.push(format!(
            "decode: stream '{}': {} unrecognized records,{types} {}/{} bytes outside records{err}",
            stream.stream, stream.unknown_records, stream.uncovered_bytes, stream.logical_bytes
        ));
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facade_returns_the_v2_document() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../samples/rdl/order-summary.rdl"
        );
        let bytes = std::fs::read(path).expect("rdl corpus sample");
        let json = import_rdl(&bytes, "order-summary.rdl").expect("the sample imports");
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let ir = value.get("ir").expect("the facade envelope carries ir");
        assert_eq!(ir["schemaVersion"], "2");
        assert_eq!(ir["layout"], "positioned");
        assert!(ir["dataSources"].as_array().is_some_and(|s| !s.is_empty()));
        for legacy_key in [
            "bindings",
            "repeats",
            "conditions",
            "visibilities",
            "assets",
            "assetId",
        ] {
            assert!(
                !json.contains(&format!("\"{legacy_key}\"")),
                "legacy key {legacy_key} leaked"
            );
        }
    }

    #[test]
    fn data_model_facade_imports_and_samples() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../samples/models/orders.schema.json"
        );
        let bytes = std::fs::read(path).expect("model fixture");
        let model_json = import_data_model("json-schema", &bytes).expect("the model imports");
        let model: serde_json::Value = serde_json::from_str(&model_json).unwrap();
        assert_eq!(model["version"], 1);
        assert_eq!(model["root"]["name"], "data");
        assert_eq!(model["root"]["children"][4]["name"], "customer");

        let ir = serde_json::json!({
            "$schema": rpt_core::v2::SCHEMA_URL,
            "schemaVersion": "2",
            "layout": "flow",
            "meta": { "name": "Model" },
            "pageSetup": {
                "size": "A4",
                "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
            },
            "dataSources": [{ "id": "orders", "kind": "json", "model": model }],
            "fields": [],
            "document": { "id": "root", "kind": "section" },
            "totals": [],
            "losses": [],
            "decisions": []
        });
        let sample = model_sample_data(&ir.to_string()).expect("the sample generates");
        let sample: serde_json::Value = serde_json::from_str(&sample).unwrap();
        assert_eq!(sample["data"]["id"], 1);
        assert_eq!(sample["data"]["lines"].as_array().expect("lines").len(), 2);

        let unknown = import_data_model_impl("yaml", b"x").expect_err("unknown format");
        assert!(unknown.contains("model.format"));

        let width = import_data_model_impl("csv", b"a,b\n1,2,3\n").expect_err("row width");
        assert!(width.contains("csv.rowWidth at /line/2"));
    }
}
