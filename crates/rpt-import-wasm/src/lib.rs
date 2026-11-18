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
    let rpt = rpt_reader::Rpt::read(bytes).map_err(|err| JsValue::from_str(&format!("{err}")))?;
    let decode_notes = decode_notes(rpt.decode_coverage());
    let imported = rpt_import_core::import_crystal(
        rpt.report(),
        &CrystalImportOptions {
            source_name: source_name.to_string(),
            decode_notes,
        },
    );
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
    .map_err(|err| JsValue::from_str(&err))?;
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
    .map_err(|err| JsValue::from_str(&err))?;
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
    .map_err(|err| JsValue::from_str(&err))?;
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
    .map_err(|err| JsValue::from_str(&err))?;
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
    .map_err(|err| JsValue::from_str(&err))?;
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
    .map_err(|err| JsValue::from_str(&err))?;
    serde_json::to_string(&imported).map_err(|err| JsValue::from_str(&format!("{err}")))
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
