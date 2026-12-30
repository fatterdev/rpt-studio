//! DM1 — the neutral data model contract (D019, rpts-v2 §9.1): round-trip,
//! structural invariants and the `fields[].modelPath` projection.

use rpt_core::v2;
use serde_json::{Value, json};

fn document(data_source: Value, fields: Value) -> Value {
    json!({
        "$schema": v2::SCHEMA_URL,
        "schemaVersion": "2",
        "layout": "flow",
        "meta": { "name": "Model" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "dataSources": [data_source],
        "fields": fields,
        "document": { "id": "root", "kind": "section" },
        "totals": [],
        "losses": [],
        "decisions": []
    })
}

fn source_with_model(model: Value) -> Value {
    json!({ "id": "orders", "kind": "json", "model": model })
}

fn orders_model() -> Value {
    json!({
        "version": 1,
        "root": {
            "name": "order",
            "kind": "object",
            "label": "Order",
            "children": [
                { "name": "@id", "kind": "number", "sourcePath": "/id" },
                { "name": "#text", "kind": "string", "nullable": true },
                { "name": "customer", "kind": "object", "children": [
                    { "name": "name", "kind": "string", "label": "Customer name" }
                ]},
                { "name": "lines", "kind": "array", "item": {
                    "name": "line",
                    "kind": "object",
                    "children": [
                        { "name": "sku", "kind": "string" },
                        { "name": "qty", "kind": "number" }
                    ]
                }}
            ]
        }
    })
}

fn field(path: &str, kind: &str, model_path: Option<&str>) -> Value {
    let mut field = json!({ "path": path, "type": kind, "sourceId": "orders" });
    if let Some(model_path) = model_path {
        field["modelPath"] = json!(model_path);
    }
    field
}

fn parse(value: Value) -> v2::ProjectIr {
    serde_json::from_value(value).expect("v2 shape")
}

fn codes(report: &v2::ValidationReport) -> Vec<&str> {
    report
        .errors
        .iter()
        .map(|finding| finding.code.as_str())
        .collect()
}

fn finding<'a>(report: &'a v2::ValidationReport, code: &str) -> &'a v2::Finding {
    report
        .errors
        .iter()
        .find(|finding| finding.code == code)
        .unwrap_or_else(|| panic!("missing finding {code}: {:?}", codes(report)))
}

#[test]
fn model_round_trips_through_the_v2_document() {
    let model = orders_model();
    let fields = json!([
        field("item.sku", "string", Some("order.lines.sku")),
        field("order-id", "number", Some("order.@id")),
    ]);
    let value = document(source_with_model(model.clone()), fields);
    let ir = parse(value.clone());

    let parsed = ir.data_sources[0].model.as_ref().expect("the model");
    assert_eq!(parsed.version, 1);
    assert_eq!(parsed.root.name, "order");
    assert_eq!(parsed.root.children.as_ref().unwrap().len(), 4);
    assert_eq!(
        parsed.root.children.as_ref().unwrap()[3].kind,
        v2::ModelKind::Array
    );
    assert_eq!(
        parsed.root.children.as_ref().unwrap()[3]
            .item
            .as_deref()
            .unwrap()
            .name,
        "line"
    );

    let written = serde_json::to_value(&ir).expect("serialize");
    assert_eq!(written["dataSources"][0]["model"], model);
    assert_eq!(written["fields"][0]["modelPath"], json!("order.lines.sku"));
    assert!(ir.validate_report().errors.is_empty());

    let reparsed: v2::ProjectIr = serde_json::from_value(written).expect("reparse");
    assert_eq!(reparsed, ir);
}

#[test]
fn a_document_without_a_model_is_unchanged() {
    let value = document(
        json!({ "id": "orders", "kind": "json" }),
        json!([{ "path": "order.customer", "type": "string", "sourceId": "orders" }]),
    );
    let ir = parse(value.clone());
    assert!(ir.data_sources[0].model.is_none());
    assert!(ir.fields[0].model_path.is_none());

    let written = serde_json::to_value(&ir).expect("serialize");
    assert!(written["dataSources"][0].get("model").is_none());
    assert!(written["fields"][0].get("modelPath").is_none());
    assert_eq!(written, value);
    assert!(ir.validate_report().errors.is_empty());
}

#[test]
fn duplicate_sibling_names_are_rejected() {
    let model = json!({
        "version": 1,
        "root": { "name": "root", "kind": "object", "children": [
            { "name": "a", "kind": "string" },
            { "name": "a", "kind": "number" }
        ]}
    });
    let ir = parse(document(source_with_model(model), json!([])));
    let report = ir.validate_report();
    let entry = finding(&report, "model.duplicate-sibling");
    assert_eq!(
        entry.path.as_deref(),
        Some("/dataSources/0/model/root/children/1/name")
    );
}

#[test]
fn object_without_children_is_rejected() {
    let model = json!({ "version": 1, "root": { "name": "o", "kind": "object" } });
    let ir = parse(document(source_with_model(model), json!([])));
    let report = ir.validate_report();
    assert!(codes(&report).contains(&"model.object-children"));
}

#[test]
fn array_without_item_is_rejected() {
    let model = json!({ "version": 1, "root": { "name": "a", "kind": "array" } });
    let ir = parse(document(source_with_model(model), json!([])));
    let report = ir.validate_report();
    assert!(codes(&report).contains(&"model.array-item"));
}

#[test]
fn a_leaf_carries_neither_children_nor_item() {
    let model = json!({
        "version": 1,
        "root": {
            "name": "s", "kind": "string",
            "children": [{ "name": "x", "kind": "string" }],
            "item": { "name": "y", "kind": "string" }
        }
    });
    let ir = parse(document(source_with_model(model), json!([])));
    let report = ir.validate_report();
    assert!(codes(&report).contains(&"model.leaf-children"));
    assert!(codes(&report).contains(&"model.leaf-item"));
}

fn nested_objects(levels: usize) -> Value {
    let mut node = json!({ "name": "leaf", "kind": "string" });
    for level in (1..levels).rev() {
        node = json!({
            "name": format!("n{level}"),
            "kind": "object",
            "children": [node]
        });
    }
    node
}

#[test]
fn depth_is_capped_at_32() {
    let allowed = json!({ "version": 1, "root": nested_objects(32) });
    let ir = parse(document(source_with_model(allowed), json!([])));
    assert!(
        ir.validate_report().errors.is_empty(),
        "{:?}",
        codes(&ir.validate_report())
    );

    let too_deep = json!({ "version": 1, "root": nested_objects(33) });
    let ir = parse(document(source_with_model(too_deep), json!([])));
    let report = ir.validate_report();
    let entry = finding(&report, "model.depth");
    assert_eq!(entry.actual.as_deref(), Some("33"));
    assert_eq!(
        report
            .errors
            .iter()
            .filter(|finding| finding.code == "model.depth")
            .count(),
        1,
        "the walk stops at the first over-deep node"
    );
}

#[test]
fn invalid_names_are_rejected() {
    for name in ["a.b", "1x", "", "a b"] {
        let model = json!({ "version": 1, "root": { "name": name, "kind": "string" } });
        let ir = parse(document(source_with_model(model), json!([])));
        let report = ir.validate_report();
        assert!(
            codes(&report).contains(&"model.name"),
            "{name:?} must be rejected"
        );
    }
}

#[test]
fn the_reserved_xml_segments_are_valid_names() {
    let model = json!({
        "version": 1,
        "root": { "name": "order", "kind": "object", "children": [
            { "name": "@id", "kind": "number" },
            { "name": "#text", "kind": "string" }
        ]}
    });
    let ir = parse(document(source_with_model(model), json!([])));
    assert!(ir.validate_report().errors.is_empty());
}

#[test]
fn an_unknown_kind_is_a_read_error() {
    let model = json!({ "version": 1, "root": { "name": "x", "kind": "table" } });
    let error =
        serde_json::from_value::<v2::ProjectIr>(document(source_with_model(model), json!([])))
            .expect_err("an unknown model kind must not deserialize");
    assert!(error.to_string().contains("unknown model kind"), "{error}");
}

#[test]
fn nullable_on_a_container_is_rejected() {
    let model = json!({
        "version": 1,
        "root": { "name": "o", "kind": "object", "nullable": true, "children": [
            { "name": "x", "kind": "string" }
        ]}
    });
    let ir = parse(document(source_with_model(model), json!([])));
    assert!(codes(&ir.validate_report()).contains(&"model.nullable-container"));
}

#[test]
fn an_empty_source_path_is_rejected() {
    let model =
        json!({ "version": 1, "root": { "name": "x", "kind": "string", "sourcePath": " " } });
    let ir = parse(document(source_with_model(model), json!([])));
    assert!(codes(&ir.validate_report()).contains(&"model.source-path"));
}

#[test]
fn an_unsupported_model_version_is_rejected() {
    let model = json!({ "version": 2, "root": { "name": "x", "kind": "string" } });
    let ir = parse(document(source_with_model(model), json!([])));
    let report = ir.validate_report();
    let entry = finding(&report, "model.version");
    assert_eq!(entry.path.as_deref(), Some("/dataSources/0/model/version"));
}

#[test]
fn model_path_resolves_through_objects_and_array_items() {
    let fields = json!([
        field("item.sku", "string", Some("order.lines.sku")),
        field("order-id", "number", Some("order.@id")),
        field("order-text", "string", Some("order.#text")),
        field("customer", "string", Some("order.customer.name")),
    ]);
    let ir = parse(document(source_with_model(orders_model()), fields));
    assert!(
        ir.validate_report().errors.is_empty(),
        "{:?}",
        codes(&ir.validate_report())
    );
}

#[test]
fn model_path_requires_a_source_id() {
    let fields = json!([{ "path": "x", "type": "string", "modelPath": "order.customer.name" }]);
    let ir = parse(document(source_with_model(orders_model()), fields));
    let report = ir.validate_report();
    let entry = finding(&report, "field.model-path-source");
    assert_eq!(entry.path.as_deref(), Some("/fields/0/modelPath"));
}

#[test]
fn model_path_requires_a_model_on_the_source() {
    let fields = json!([field("x", "string", Some("order.customer.name"))]);
    let ir = parse(document(json!({ "id": "orders", "kind": "json" }), fields));
    let report = ir.validate_report();
    assert!(codes(&report).contains(&"field.model-path-no-model"));
}

#[test]
fn model_path_with_an_unknown_segment_is_rejected() {
    for path in [
        "invoice.customer.name",
        "order.lines.missing",
        "order.customer.name.extra",
    ] {
        let fields = json!([field("x", "string", Some(path))]);
        let ir = parse(document(source_with_model(orders_model()), fields));
        let report = ir.validate_report();
        let entry = finding(&report, "field.model-path-unknown");
        assert_eq!(entry.path.as_deref(), Some("/fields/0/modelPath"));
    }
}

#[test]
fn model_path_to_an_object_or_array_is_rejected() {
    for path in ["order.customer", "order.lines"] {
        let fields = json!([field("x", "string", Some(path))]);
        let ir = parse(document(source_with_model(orders_model()), fields));
        assert!(
            codes(&ir.validate_report()).contains(&"field.model-path-kind"),
            "{path}"
        );
    }
}

#[test]
fn model_path_type_mismatch_is_rejected() {
    let fields = json!([field("x", "string", Some("order.lines.qty"))]);
    let ir = parse(document(source_with_model(orders_model()), fields));
    let report = ir.validate_report();
    let entry = finding(&report, "field.model-path-type");
    assert_eq!(entry.path.as_deref(), Some("/fields/0/modelPath"));
}

#[test]
fn mixed_accepts_every_field_type() {
    let model = json!({
        "version": 1,
        "root": { "name": "order", "kind": "object", "children": [
            { "name": "value", "kind": "mixed" }
        ]}
    });
    for kind in ["string", "number", "date", "boolean"] {
        let fields = json!([field("x", kind, Some("order.value"))]);
        let ir = parse(document(source_with_model(model.clone()), fields));
        assert!(ir.validate_report().errors.is_empty(), "{kind}");
    }
}

#[test]
fn model_path_with_an_unknown_source_keeps_the_existing_error() {
    let fields = json!([
        { "path": "x", "type": "string", "sourceId": "missing", "modelPath": "order.customer.name" }
    ]);
    let ir = parse(document(source_with_model(orders_model()), fields));
    let report = ir.validate_report();
    assert!(codes(&report).contains(&"field.unknown-source"));
    assert!(!codes(&report).contains(&"field.model-path-no-model"));
}

#[test]
fn model_path_with_an_empty_segment_is_a_syntax_error() {
    let fields = json!([field("x", "string", Some("order..name"))]);
    let ir = parse(document(source_with_model(orders_model()), fields));
    let report = ir.validate_report();
    assert!(codes(&report).contains(&"field.model-path-syntax"));
}

// D021 / invariant 29: the project-scoped model reference is an additive
// sibling of the inline model. Core validation is local and pure: it checks
// the model id grammar and the inline xor modelRef rule; resolution against a
// project is a host-level concern (`model.refUnresolved` / `model.refInvalid`).
#[test]
fn model_ref_round_trips_without_inline_model() {
    let value = document(
        json!({ "id": "orders", "kind": "sql", "modelRef": "dataset-deck-report" }),
        json!([
            { "path": "item.sku", "type": "string", "sourceId": "orders", "modelPath": "order.lines.sku" }
        ]),
    );
    let ir = parse(value.clone());
    assert_eq!(
        ir.data_sources[0].model_ref.as_deref(),
        Some("dataset-deck-report")
    );
    assert!(ir.data_sources[0].model.is_none());

    let report = ir.validate_report();
    assert!(report.errors.is_empty(), "{:?}", codes(&report));
    assert!(!codes(&report).contains(&"field.model-path-no-model"));

    let written = serde_json::to_value(&ir).expect("serialize");
    assert_eq!(
        written["dataSources"][0]["modelRef"],
        json!("dataset-deck-report")
    );
    assert!(written["dataSources"][0].get("model").is_none());
    let reparsed: v2::ProjectIr = serde_json::from_value(written).expect("reparse");
    assert_eq!(reparsed, ir);
}

#[test]
fn model_ref_rejects_invalid_ids() {
    for model_ref in ["", "a/b", "a.b", "a b", "../escape", "model.json"] {
        let value = document(
            json!({ "id": "orders", "kind": "sql", "modelRef": model_ref }),
            json!([]),
        );
        let ir = parse(value);
        let report = ir.validate_report();
        let entry = finding(&report, "model.refInvalid");
        assert_eq!(entry.path.as_deref(), Some("/dataSources/0/modelRef"));
        assert_eq!(entry.actual.as_deref(), Some(model_ref));
    }
}

#[test]
fn model_ref_accepts_the_id_grammar() {
    for model_ref in ["dataset-deck-report", "orders", "DataSet_1", "A-B_c9"] {
        let value = document(
            json!({ "id": "orders", "kind": "sql", "modelRef": model_ref }),
            json!([]),
        );
        let ir = parse(value);
        let report = ir.validate_report();
        assert!(
            report.errors.is_empty(),
            "{model_ref}: {:?}",
            codes(&report)
        );
    }
}

#[test]
fn model_and_model_ref_are_mutually_exclusive() {
    let value = document(
        json!({
            "id": "orders",
            "kind": "json",
            "model": orders_model(),
            "modelRef": "dataset-deck-report"
        }),
        json!([]),
    );
    let ir = parse(value);
    let report = ir.validate_report();
    let entry = finding(&report, "model.refInlineConflict");
    assert_eq!(entry.path.as_deref(), Some("/dataSources/0/modelRef"));
}

#[test]
fn an_absent_model_and_model_ref_is_legal() {
    let value = document(json!({ "id": "orders", "kind": "json" }), json!([]));
    let ir = parse(value);
    let written = serde_json::to_value(&ir).expect("serialize");
    assert!(written["dataSources"][0].get("model").is_none());
    assert!(written["dataSources"][0].get("modelRef").is_none());
    assert!(ir.validate_report().errors.is_empty());
}

#[test]
fn semantic_view_exposes_a_model_ref() {
    let value = document(
        json!({ "id": "orders", "kind": "sql", "modelRef": "dataset-deck-report" }),
        json!([]),
    );
    let ir = parse(value);
    let view = v2::semantic_view(&ir, "orders", "file", 4);
    assert_eq!(view["dataSources"][0]["modelRef"], "dataset-deck-report");
    assert!(view["dataSources"][0].get("model").is_none());
}
