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

/// Source context for the AI-assisted import flow: the decoded facts of a
/// Crystal report that the neutral IR intentionally does not carry (formula
/// bodies the lowering could not translate, the source geometry of objects
/// whose payload could not be embedded, the subreport inventory). The model
/// is plain JSON, inert and redacted like every other serialized surface.
///
/// Contract:
/// `{ format, title, page: { widthMm, heightMm, marginsMm }, formulas:
/// [{ name, text, syntax, subreport? }], objects: [{ name, kind, area,
/// section, boundsMm, subreport?, detail? }], subreports: [{ name,
/// objectCount, formulaCount }] }`.
#[wasm_bindgen]
pub fn source_context(bytes: &[u8]) -> Result<String, JsValue> {
    let rpt = rpt_reader::Rpt::read(bytes).map_err(|err| {
        JsValue::from_str(&format!(
            "{} (source): {err}",
            rpt_import_core::ImportError::INVALID_SOURCE
        ))
    })?;
    let context = source_context_json(rpt.report());
    serde_json::to_string(&context).map_err(|err| JsValue::from_str(&format!("{err}")))
}

fn twips_to_mm(value: rpt_model::Twips) -> f64 {
    (value.0 as f64 / 1440.0 * 25.4 * 1000.0).round() / 1000.0
}

fn source_context_json(report: &rpt_model::Report) -> serde_json::Value {
    let options = &report.print_options;
    let margins = &options.margins;
    let page = serde_json::json!({
        "widthMm": twips_to_mm(rpt_model::Twips(
            options.content_width.0 + margins.left.0 + margins.right.0
        )),
        "heightMm": twips_to_mm(rpt_model::Twips(
            options.content_height.0 + margins.top.0 + margins.bottom.0
        )),
        "marginsMm": {
            "top": twips_to_mm(margins.top),
            "right": twips_to_mm(margins.right),
            "bottom": twips_to_mm(margins.bottom),
            "left": twips_to_mm(margins.left),
        },
        "orientation": format!("{:?}", options.paper_orientation),
    });

    let mut formulas = Vec::new();
    let mut objects = Vec::new();
    let mut subreports = Vec::new();
    collect_source_context(
        report,
        None,
        0,
        &mut formulas,
        &mut objects,
        &mut subreports,
    );

    serde_json::json!({
        "format": "crystal",
        "title": report.summary_info.title,
        "hasSavedData": report.has_saved_data,
        "page": page,
        "formulas": formulas,
        "objects": objects,
        "subreports": subreports,
    })
}

fn collect_source_context(
    report: &rpt_model::Report,
    scope: Option<&str>,
    depth: usize,
    formulas: &mut Vec<serde_json::Value>,
    objects: &mut Vec<serde_json::Value>,
    subreports: &mut Vec<serde_json::Value>,
) {
    if depth > 4 {
        return;
    }
    for def in &report.data_definition.field_definitions {
        if let rpt_model::FieldKindData::Formula(formula) = &def.kind {
            let mut entry = serde_json::json!({
                "name": def.name,
                "text": formula.text.0,
                "syntax": match formula.syntax {
                    rpt_model::FormulaSyntax::Crystal => "crystal",
                    rpt_model::FormulaSyntax::Basic => "basic",
                },
            });
            if let Some(scope) = scope {
                entry["subreport"] = serde_json::Value::String(scope.to_string());
            }
            formulas.push(entry);
        }
    }
    for area in &report.report_definition.areas {
        for section in &area.sections {
            for object in &section.objects {
                let kind = object_kind_name(&object.kind);
                let mut entry = serde_json::json!({
                    "name": object.name,
                    "kind": kind,
                    "area": format!("{:?}", area.kind),
                    "section": section.name,
                    "boundsMm": {
                        "x": twips_to_mm(object.bounds.left),
                        "y": twips_to_mm(object.bounds.top),
                        "width": twips_to_mm(object.bounds.width),
                        "height": twips_to_mm(object.bounds.height),
                    },
                });
                if let Some(scope) = scope {
                    entry["subreport"] = serde_json::Value::String(scope.to_string());
                }
                match &object.kind {
                    rpt_model::ReportObjectKind::Picture(picture) => {
                        entry["detail"] = serde_json::json!({
                            "pictureType": format!("{:?}", picture.picture_type),
                            "imageFormat": format!("{:?}", picture.image_format()),
                            "payloadBytes": picture.data.len(),
                            "hasLocationFormula": picture.location_formula.is_some(),
                        });
                    }
                    rpt_model::ReportObjectKind::Subreport(subreport) => {
                        entry["detail"] = serde_json::json!({
                            "subreportName": subreport.subreport_name,
                            "onDemand": subreport.on_demand,
                        });
                    }
                    rpt_model::ReportObjectKind::Field(field) => {
                        entry["detail"] = serde_json::json!({
                            "dataSource": field.data_source,
                            "refKind": format!("{:?}", field.ref_kind),
                        });
                    }
                    rpt_model::ReportObjectKind::Text(text) => {
                        entry["detail"] = serde_json::json!({
                            "text": text.display,
                        });
                    }
                    _ => {}
                }
                objects.push(entry);
            }
        }
    }
    for subreport in &report.subreports {
        let nested = &subreport.report;
        let object_count = nested.objects().count();
        let formula_count = nested
            .data_definition
            .field_definitions
            .iter()
            .filter(|def| matches!(def.kind, rpt_model::FieldKindData::Formula(_)))
            .count();
        subreports.push(serde_json::json!({
            "name": subreport.name,
            "objectCount": object_count,
            "formulaCount": formula_count,
            "hasBody": object_count > 0,
        }));
        collect_source_context(
            nested,
            Some(&subreport.name),
            depth + 1,
            formulas,
            objects,
            subreports,
        );
    }
}

fn object_kind_name(kind: &rpt_model::ReportObjectKind) -> &'static str {
    match kind {
        rpt_model::ReportObjectKind::Field(_) => "field",
        rpt_model::ReportObjectKind::Text(_) => "text",
        rpt_model::ReportObjectKind::FieldHeading(_) => "fieldHeading",
        rpt_model::ReportObjectKind::Box(_) => "box",
        rpt_model::ReportObjectKind::Line(_) => "line",
        rpt_model::ReportObjectKind::Picture(_) => "picture",
        rpt_model::ReportObjectKind::Subreport(_) => "subreport",
        rpt_model::ReportObjectKind::BlobField(_) => "blobField",
        rpt_model::ReportObjectKind::Chart(_) => "chart",
        rpt_model::ReportObjectKind::CrossTab(_) => "crossTab",
        rpt_model::ReportObjectKind::OlapGrid => "olapGrid",
        rpt_model::ReportObjectKind::Map => "map",
        rpt_model::ReportObjectKind::Flash => "flash",
        _ => "other",
    }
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
