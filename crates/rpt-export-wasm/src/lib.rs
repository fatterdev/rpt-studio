//! wasm-bindgen facade for rpt-studio exporters.
//!
//! Contract (docs/ARCHITECTURE.md, plugin contracts):
//! - `exporters()` → JSON `[{ id, name }]`.
//! - `export_report(irJson, exporterId, optionsJson)` → JSON `[{ path, content }]`,
//!   or rejects with an error message (invalid IR / unknown exporter id).
//!
//! The input reader is the v2 reader (D015 / WP19): `schemaVersion "2"` is read
//! directly, `"0"`/`"1"` migrate in memory, and any other version is refused
//! loudly. The four exporters then emit the same templates for both paths.

use rpt_export_core::ExportOptions;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn exporters() -> String {
    let list: Vec<serde_json::Value> = rpt_export_core::list()
        .into_iter()
        .map(|(id, name)| serde_json::json!({ "id": id, "name": name }))
        .collect();
    serde_json::to_string(&list).expect("serializable")
}

/// The native implementation behind [`export_report`] — testable off wasm.
///
/// Returns the structured `{ ok, files, warnings, errors }` JSON (D018 / CE5):
/// an unsupported construct is an `errors` entry and `files` is empty, so a
/// host never writes a partial export. Invalid input (unreadable IR, malformed
/// options) still rejects loudly.
pub fn export_report_json(
    ir_json: &str,
    exporter_id: &str,
    options_json: &str,
) -> Result<String, String> {
    let loaded =
        rpt_core::v2::from_json_str(ir_json).map_err(|err| format!("invalid IR: {err}"))?;
    let options: serde_json::Value = if options_json.trim().is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_str(options_json).map_err(|err| format!("invalid options: {err}"))?
    };
    let razor_namespace = options
        .get("razorNamespace")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let parsed = ExportOptions { razor_namespace };
    let result = match rpt_export_core::export_loaded(&loaded, exporter_id, &parsed) {
        Ok(result) => result,
        Err(err) => rpt_export_core::ExportResult {
            ok: false,
            files: Vec::new(),
            warnings: Vec::new(),
            errors: vec![err.diagnostic()],
        },
    };
    serde_json::to_string(&result).map_err(|err| format!("{err}"))
}

#[wasm_bindgen]
pub fn export_report(
    ir_json: &str,
    exporter_id: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    export_report_json(ir_json, exporter_id, options_json).map_err(|err| JsValue::from_str(&err))
}

#[cfg(test)]
mod tests {
    use super::export_report_json;

    const V1_SAMPLE: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/blank/report.rpts"
    ));

    fn migrated_v2_json() -> String {
        let legacy: rpt_core::ProjectIr =
            serde_json::from_str(V1_SAMPLE).expect("the sample parses as v0");
        let migrated = rpt_core::v2::migrate(&legacy).expect("the sample migrates to v2");
        serde_json::to_string(&migrated.ir).expect("the v2 document serializes")
    }

    #[test]
    fn facade_accepts_v1_and_v2_and_emits_the_same_templates() {
        let v1 = export_report_json(V1_SAMPLE, "handlebars", "{}").expect("v1 exports");
        let v2 = export_report_json(&migrated_v2_json(), "handlebars", "{}").expect("v2 exports");
        assert_eq!(v1, v2, "v1 and migrated v2 must export identical files");
        let value: serde_json::Value = serde_json::from_str(&v1).expect("result is JSON");
        assert_eq!(value["ok"], true);
        assert!(
            value["files"]
                .as_array()
                .is_some_and(|files| !files.is_empty())
        );
        assert_eq!(value["errors"], serde_json::json!([]));
    }

    #[test]
    fn facade_accepts_every_exporter_for_v2() {
        let v2 = migrated_v2_json();
        for exporter in ["handlebars", "razor", "liquid", "vue"] {
            let result = export_report_json(&v2, exporter, "{}")
                .unwrap_or_else(|err| panic!("{exporter}: {err}"));
            let value: serde_json::Value = serde_json::from_str(&result).expect("result is JSON");
            assert_eq!(value["ok"], true, "{exporter}: {result}");
            assert!(
                value["files"]
                    .as_array()
                    .is_some_and(|files| !files.is_empty()),
                "{exporter}: {result}"
            );
        }
    }

    #[test]
    fn facade_reports_an_unknown_exporter_as_a_structured_error() {
        let result = export_report_json(&migrated_v2_json(), "nope", "{}")
            .expect("the request is well-formed");
        let value: serde_json::Value = serde_json::from_str(&result).expect("result is JSON");
        assert_eq!(value["ok"], false);
        assert_eq!(value["files"], serde_json::json!([]));
        assert_eq!(value["errors"][0]["code"], "export.unknown");
    }

    #[test]
    fn facade_refuses_an_unsupported_schema_version() {
        let json = r#"{"schemaVersion":"3","meta":{"name":"x"},"pageSetup":{"size":"A4","margins":{"top":0,"right":0,"bottom":0,"left":0}},"fields":[],"document":{"id":"root","kind":"section"}}"#;
        let error = export_report_json(json, "handlebars", "{}").expect_err("must be refused");
        assert!(
            error.contains("unsupported schemaVersion"),
            "unexpected error: {error}"
        );
    }
}
