//! DM2 — sample generation is deterministic and row-aware.
//!
//! The golden below is the exact `sample-data.json` bytes for
//! `samples/models/orders.schema.json`; changing it is a format change
//! (`docs/formats/data-model.md` §Sample rules).

use rpt_core::v2::{DataModel, ModelKind, ProjectIr};
use rpt_model_core::{
    ModelFormat, ir_sample_data, ir_sample_data_json, model_sample_data, model_sample_data_json,
    parse_model,
};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/../../samples/models/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|err| panic!("reading {path}: {err}"))
}

fn parse(name: &str, format: ModelFormat) -> DataModel {
    parse_model(format, &fixture(name)).unwrap_or_else(|err| panic!("{name} should parse: {err}"))
}

const SCHEMA_SAMPLE: &str = r#"{
  "data": {
    "id": 1,
    "created": "2026-01-31",
    "paid": true,
    "note": "Note",
    "customer": {
      "name": "Customer name",
      "email": "email"
    },
    "lines": [
      {
        "sku": "sku",
        "qty": 1,
        "price": 1
      },
      {
        "sku": "sku",
        "qty": 2,
        "price": 2
      }
    ]
  }
}
"#;

#[test]
fn the_schema_sample_is_byte_exact_and_stable() {
    let model = parse("orders.schema.json", ModelFormat::JsonSchema);
    assert_eq!(model_sample_data_json(&model), SCHEMA_SAMPLE);
    // Same model, same bytes — no randomness, no map ordering drift.
    assert_eq!(
        model_sample_data_json(&model),
        model_sample_data_json(&model)
    );
}

#[test]
fn every_array_carries_two_rows_including_nested_ones() {
    for (name, format) in [
        ("orders.schema.json", ModelFormat::JsonSchema),
        ("orders.sample.json", ModelFormat::JsonSample),
        ("order.xsd", ModelFormat::Xsd),
        ("order.xml", ModelFormat::XmlSample),
        ("orders.csv", ModelFormat::Csv),
        ("orders.dataset.json", ModelFormat::Dataset),
    ] {
        let model = parse(name, format);
        let value = model_sample_data(&model);
        assert_two_rows(&value, name);
    }
}

fn assert_two_rows(value: &serde_json::Value, label: &str) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map {
                if let serde_json::Value::Array(rows) = child {
                    assert_eq!(rows.len(), 2, "{label}: array {key} has two rows");
                    for row in rows {
                        assert_two_rows(row, label);
                    }
                } else {
                    assert_two_rows(child, label);
                }
            }
        }
        serde_json::Value::Array(rows) => {
            for row in rows {
                assert_two_rows(row, label);
            }
        }
        _ => {}
    }
}

#[test]
fn sample_values_follow_the_kind_rules() {
    let model = parse("orders.dataset.json", ModelFormat::Dataset);
    let value = model_sample_data(&model);
    let orders = &value["data"]["orders"];
    assert_eq!(orders[0]["id"], 1);
    assert_eq!(orders[1]["id"], 2);
    assert_eq!(orders[0]["created"], "2026-01-31");
    assert_eq!(orders[0]["customer"], "customer");
    assert_eq!(orders[0]["paid"], true);
    assert_eq!(orders[1]["paid"], false);
    assert_eq!(orders[0]["created"], orders[1]["created"]);
}

#[test]
fn the_ir_sample_merges_every_source_model() {
    let model = parse("order.xsd", ModelFormat::Xsd);
    let value = serde_json::json!({
        "$schema": rpt_core::v2::SCHEMA_URL,
        "schemaVersion": "2",
        "layout": "flow",
        "meta": { "name": "Model" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "dataSources": [{ "id": "orders", "kind": "xsd", "model": model }],
        "fields": [],
        "document": { "id": "root", "kind": "section" },
        "totals": [],
        "losses": [],
        "decisions": []
    });
    let ir: ProjectIr = serde_json::from_value(value).expect("v2 document shape");
    let sample = ir_sample_data(&ir).expect("the document carries a model");
    assert_eq!(sample["order"]["id"], 1);
    assert_eq!(
        sample["order"]["line"].as_array().expect("two rows").len(),
        2
    );
    assert!(ir_sample_data_json(&ir).expect("json").ends_with('\n'));
}

#[test]
fn a_document_without_a_model_and_colliding_roots_fail() {
    let empty = serde_json::json!({
        "$schema": rpt_core::v2::SCHEMA_URL,
        "schemaVersion": "2",
        "layout": "flow",
        "meta": { "name": "No model" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "dataSources": [],
        "fields": [],
        "document": { "id": "root", "kind": "section" },
        "totals": [],
        "losses": [],
        "decisions": []
    });
    let ir: ProjectIr = serde_json::from_value(empty).expect("v2 document shape");
    let error = ir_sample_data(&ir).expect_err("no model");
    assert_eq!(error.code, "model.sample-no-model");

    let model = parse("orders.csv", ModelFormat::Csv);
    let colliding = serde_json::json!({
        "$schema": rpt_core::v2::SCHEMA_URL,
        "schemaVersion": "2",
        "layout": "flow",
        "meta": { "name": "Two models" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "dataSources": [
            { "id": "first", "kind": "csv", "model": model },
            { "id": "second", "kind": "csv", "model": model }
        ],
        "fields": [],
        "document": { "id": "root", "kind": "section" },
        "totals": [],
        "losses": [],
        "decisions": []
    });
    let ir: ProjectIr = serde_json::from_value(colliding).expect("v2 document shape");
    let error = ir_sample_data(&ir).expect_err("colliding roots");
    assert_eq!(error.code, "model.sample-collision");
    assert_eq!(error.path, "/dataSources/1");
}

#[test]
fn mixed_leaves_generate_strings() {
    let model = DataModel {
        version: 1,
        root: rpt_core::v2::ModelNode {
            name: "data".to_string(),
            kind: ModelKind::Object,
            label: None,
            description: None,
            nullable: None,
            source_path: None,
            children: Some(vec![rpt_core::v2::ModelNode {
                name: "value".to_string(),
                kind: ModelKind::Mixed,
                label: Some("Value".to_string()),
                description: None,
                nullable: Some(true),
                source_path: None,
                children: None,
                item: None,
            }]),
            item: None,
        },
    };
    let value = model_sample_data(&model);
    assert_eq!(value["data"]["value"], "Value");
}
