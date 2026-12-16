#![recursion_limit = "512"]

//! WP15 — core v2 acceptance: the v2 model, in-memory migration, reading and
//! writing, structured validation, grid coherence and the asset layer.

use rpt_core::v2;
use rpt_core::{Layout, ProjectIr as LegacyProjectIr, loss_occurrence_id};
use serde_json::{Value, json};

/// A real 1×1 PNG (valid magic bytes for the embed path).
const PNG_DATA_URI: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/l8v0NwAAAABJRU5ErkJggg==";

fn blank_fixture() -> String {
    std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/blank/report.rpts"
    ))
    .expect("blank fixture")
}

fn node<'a>(root: &'a v2::Node, id: &str) -> Option<&'a v2::Node> {
    let mut found = None;
    root.for_each_node(&mut |node| {
        if node.id.as_str() == id {
            found = Some(node);
        }
    });
    found
}

/// `textTransform` is a live text style, not a retired placement sink: it
/// parses, round-trips through the closed struct and rejects unknown casings.
#[test]
fn text_transform_round_trips_through_the_closed_style_struct() {
    let mut document = flow_document();
    document["document"]["children"][0]["styleHints"] =
        json!({ "textTransform": "uppercase", "bold": true });
    let loaded = v2::from_json_value(document).expect("textTransform reads");
    let styled = node(&loaded.ir.document, "t").expect("the styled text node");
    assert_eq!(
        styled
            .style_hints
            .as_ref()
            .and_then(|style| style.text_transform),
        Some(rpt_core::TextTransform::Uppercase)
    );

    let written = serde_json::to_value(&loaded.ir).expect("v2 serializes");
    assert_eq!(
        written["document"]["children"][0]["styleHints"]["textTransform"],
        json!("uppercase")
    );

    let mut bad = flow_document();
    bad["document"]["children"][0]["styleHints"] = json!({ "textTransform": "sideways" });
    assert!(
        v2::from_json_value(bad).is_err(),
        "an unknown casing is a hard read error"
    );

    // The placement sinks stay retired (`textTransform` never was one).
    let mut retired = flow_document();
    retired["document"]["children"][0]["styleHints"] = json!({ "marginTop": 2 });
    assert!(v2::from_json_value(retired).is_err());
}

/// PR3 (docs/FORMAT.md §Layout behavior tokens): the four closed style tokens
/// round-trip on a positioned document; a flow document rejects them; the
/// closed value sets are hard read errors.
#[test]
fn layout_behavior_tokens_round_trip_and_stay_positioned() {
    let mut document = positioned_document();
    document["document"]["children"][0]["styleHints"] = json!({
        "canGrow": true,
        "textRotation": 180,
        "dropShadow": true,
        "cornerRadius": 2.5
    });
    let loaded = v2::from_json_value(document).expect("PR3 tokens read");
    let styled = node(&loaded.ir.document, "a").expect("the styled node");
    let style = styled.style_hints.as_ref().expect("the style struct");
    assert_eq!(style.can_grow, Some(true));
    assert_eq!(style.text_rotation, Some(180));
    assert_eq!(style.drop_shadow, Some(true));
    assert_eq!(style.corner_radius, Some(2.5));
    assert!(
        v2::validate(&loaded.ir).errors.is_empty(),
        "{:?}",
        v2::validate(&loaded.ir).errors
    );

    let written = serde_json::to_value(&loaded.ir).expect("v2 serializes");
    assert_eq!(
        written["document"]["children"][0]["styleHints"]["textRotation"],
        json!(180)
    );
    assert_eq!(
        written["document"]["children"][0]["styleHints"]["cornerRadius"],
        json!(2.5)
    );

    // Flow documents reject the positioned-only tokens (never a silent drop).
    let mut flow = flow_document();
    flow["document"]["children"][0]["styleHints"] = json!({ "canGrow": true });
    let loaded: v2::ProjectIr = serde_json::from_value(flow).expect("the struct reads");
    let report = v2::validate(&loaded);
    assert!(
        report
            .errors
            .iter()
            .any(|finding| finding.code == "style.positioned-only"),
        "{:?}",
        report.errors
    );

    // Closed value sets: an out-of-set angle or a negative radius fails the
    // read, never a silent snap.
    for bad in [json!({ "textRotation": 45 }), json!({ "cornerRadius": -1 })] {
        let mut document = positioned_document();
        document["document"]["children"][0]["styleHints"] = bad;
        assert!(v2::from_json_value(document).is_err());
    }

    // Grow-to-fit has no content height on a checkbox.
    let mut checkbox = positioned_document();
    checkbox["document"]["children"][0] = json!({
        "id": "a", "kind": "checkbox",
        "frame": { "x": 0, "y": 0, "width": 15, "height": 10 },
        "gridRef": { "col": 0, "span": 1 },
        "checkbox": {},
        "styleHints": { "canGrow": true }
    });
    let loaded: v2::ProjectIr = serde_json::from_value(checkbox).expect("checkbox reads");
    let report = v2::validate(&loaded);
    assert!(
        report
            .errors
            .iter()
            .any(|finding| finding.code == "style.can-grow-kind"),
        "{:?}",
        report.errors
    );

    // A 90/270 rotation and grow-to-fit change each other's wrap width.
    let mut conflict = positioned_document();
    conflict["document"]["children"][0]["styleHints"] =
        json!({ "canGrow": true, "textRotation": 90 });
    let loaded: v2::ProjectIr = serde_json::from_value(conflict).expect("conflict reads");
    let report = v2::validate(&loaded);
    assert!(
        report
            .errors
            .iter()
            .any(|finding| finding.code == "style.can-grow-rotation"),
        "{:?}",
        report.errors
    );
}

fn error_codes(report: &v2::ValidationReport) -> Vec<&str> {
    report
        .errors
        .iter()
        .map(|finding| finding.code.as_str())
        .collect()
}

fn warning_codes(report: &v2::ValidationReport) -> Vec<&str> {
    report
        .warnings
        .iter()
        .map(|finding| finding.code.as_str())
        .collect()
}

fn v2_from_value(value: Value) -> v2::ProjectIr {
    serde_json::from_value(value).expect("v2 shape")
}

fn flow_document() -> Value {
    json!({
        "$schema": v2::SCHEMA_URL,
        "schemaVersion": "2",
        "layout": "flow",
        "meta": { "name": "Flow" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "dataSources": [],
        "fields": [{ "path": "x", "type": "string" }],
        "document": {
            "id": "root",
            "kind": "section",
            "children": [
                { "id": "t", "kind": "text", "text": "hello" },
                { "id": "f", "kind": "field", "data": { "fieldPath": "x" } }
            ]
        },
        "totals": [],
        "losses": [],
        "decisions": []
    })
}

fn positioned_document() -> Value {
    json!({
        "$schema": v2::SCHEMA_URL,
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "Positioned" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 15, "right": 15, "bottom": 15, "left": 15 },
            "grid": { "columns": 12 }
        },
        "dataSources": [],
        "fields": [{ "path": "x", "type": "string" }],
        "document": {
            "id": "root",
            "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 180, "height": 267 },
            "children": [
                {
                    "id": "a",
                    "kind": "text",
                    "text": "A",
                    "frame": { "x": 0, "y": 0, "width": 15, "height": 10 },
                    "gridRef": { "col": 0, "span": 1 }
                }
            ]
        },
        "totals": [],
        "losses": [],
        "decisions": []
    })
}

#[test]
fn blank_fixture_reads_and_migrates_to_v2() {
    let loaded = v2::from_json_str(&blank_fixture()).expect("blank fixture reads");
    assert!(loaded.migrated);
    assert_eq!(loaded.ir.schema_version, "2");
    assert_eq!(loaded.ir.layout, Layout::Flow);
    loaded
        .ir
        .validate()
        .expect("migrated blank fixture validates");

    let customer = node(&loaded.ir.document, "customerName").expect("customerName");
    assert_eq!(
        customer
            .data
            .as_ref()
            .and_then(|data| data.field_path.as_deref()),
        Some("customer.name")
    );
    let items = node(&loaded.ir.document, "itemsBlock").expect("itemsBlock");
    let repeat = items.repeat.as_ref().expect("repeat spec");
    assert_eq!(repeat.collection_path, "items");
    assert_eq!(repeat.alias, "item");

    let text = loaded.ir.to_json_string(true).expect("serialize");
    assert!(text.contains("\"$schema\""));
    assert!(text.contains("\"schemaVersion\": \"2\""));
    assert!(text.contains("\"layout\": \"flow\""));
    assert!(text.contains("\"dataSources\": []"));
    assert!(text.contains("\"totals\": []"));
    assert!(text.contains("\"losses\": []"));
    assert!(text.contains("\"decisions\": []"));
    assert!(!text.contains("\"bindings\""));
    assert!(!text.contains("\"repeats\""));
    assert!(!text.contains("\"conditions\""));
    assert!(!text.contains("\"visibilities\""));
    assert!(!text.contains("\"assetId\""));

    // The writer is stable and the output re-reads as a v2 document.
    assert_eq!(text, loaded.ir.to_json_string(true).unwrap());
    let again = v2::from_json_str(&text).expect("v2 re-read");
    assert!(!again.migrated);
    assert_eq!(again.ir, loaded.ir);
}

#[test]
fn comprehensive_v1_document_migrates_without_losing_a_construct() {
    let occurrence = loss_occurrence_id("loss.test.formula", "formula:1");
    let legacy_json = json!({
        "schemaVersion": "1",
        "layout": "positioned",
        "meta": { "name": "Legacy", "description": "all constructs", "importer": "test" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 },
            "columns": 1,
            "runningHeader": "Page {page}",
            "showPageNumbers": true
        },
        "fields": [
            { "path": "customer.name", "type": "string" },
            { "path": "line.Qty", "type": "number", "format": { "kind": "number", "pattern": "#,##0.00" } },
            { "path": "item.sku", "type": "string", "prompt": "SKU", "default": "A", "multi": false },
            { "path": "item.Qty", "type": "number" },
            { "path": "show", "type": "boolean" },
            { "path": "hide", "type": "boolean" },
            { "path": "flag", "type": "boolean" },
            { "path": "sku", "type": "string" }
        ],
        "document": {
            "id": "root",
            "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
            "children": [
                { "id": "title", "kind": "text", "text": "Title", "frame": { "x": 0, "y": 0, "width": 190, "height": 10 } },
                {
                    "id": "rich",
                    "kind": "text",
                    "runs": [
                        { "text": "Bold", "style": { "bold": true } },
                        { "text": "\n" },
                        { "text": "plain" }
                    ],
                    "frame": { "x": 0, "y": 10, "width": 190, "height": 10 }
                },
                { "id": "cust", "kind": "field", "frame": { "x": 0, "y": 20, "width": 90, "height": 10 } },
                { "id": "gross", "kind": "field", "frame": { "x": 95, "y": 20, "width": 90, "height": 10 } },
                { "id": "totalQty", "kind": "field", "frame": { "x": 0, "y": 30, "width": 90, "height": 10 } },
                { "id": "chk", "kind": "checkbox", "checkbox": {}, "frame": { "x": 95, "y": 30, "width": 10, "height": 10 } },
                {
                    "id": "bar",
                    "kind": "barcode",
                    "barcode": { "symbology": "code128" },
                    "frame": { "x": 110, "y": 30, "width": 50, "height": 10 }
                },
                {
                    "id": "logo",
                    "kind": "image",
                    "assetId": "img-abc",
                    "frame": { "x": 0, "y": 40, "width": 30, "height": 30 }
                },
                {
                    "id": "grid",
                    "kind": "table",
                    "frame": { "x": 0, "y": 70, "width": 190, "height": 40 },
                    "table": {
                        "columns": [50, 50, 90],
                        "rows": [{
                            "cells": [
                                {
                                    "children": [{
                                        "id": "cellText",
                                        "kind": "text",
                                        "text": "A",
                                        "frame": { "x": 0, "y": 0, "width": 50, "height": 10 }
                                    }]
                                },
                                {
                                    "colSpan": 2,
                                    "children": [{
                                        "id": "cellField",
                                        "kind": "field",
                                        "frame": { "x": 0, "y": 0, "width": 140, "height": 10 }
                                    }]
                                }
                            ]
                        }]
                    }
                },
                {
                    "id": "cond",
                    "kind": "conditional",
                    "frame": { "x": 0, "y": 110, "width": 190, "height": 20 },
                    "children": [{
                        "id": "condText",
                        "kind": "text",
                        "text": "shown",
                        "frame": { "x": 0, "y": 0, "width": 90, "height": 10 }
                    }]
                },
                { "id": "vis", "kind": "text", "text": "guarded", "frame": { "x": 0, "y": 110, "width": 90, "height": 10 } },
                { "id": "visNull", "kind": "text", "text": "hidden", "frame": { "x": 95, "y": 110, "width": 90, "height": 10 } },
                {
                    "id": "items",
                    "kind": "repeat",
                    "frame": { "x": 0, "y": 130, "width": 190, "height": 90 },
                    "children": [
                        { "id": "itemSku", "kind": "field", "frame": { "x": 0, "y": 0, "width": 90, "height": 5 } },
                        { "id": "itemQty", "kind": "field", "frame": { "x": 95, "y": 0, "width": 90, "height": 5 } }
                    ]
                },
                {
                    "id": "ct",
                    "kind": "crosstab",
                    "frame": { "x": 0, "y": 230, "width": 90, "height": 40 },
                    "crosstab": {
                        "rowKeyPath": "item.sku",
                        "colKeyPath": "item.Qty",
                        "measurePath": "item.Qty",
                        "agg": "sum"
                    }
                },
                {
                    "id": "chart",
                    "kind": "chart",
                    "frame": { "x": 95, "y": 230, "width": 90, "height": 40 },
                    "chart": {
                        "kind": "bar",
                        "categoryPath": "item.sku",
                        "series": [{ "path": "item.Qty", "agg": "sum" }]
                    }
                }
            ]
        },
        "bindings": [
            { "nodeId": "cust", "fieldPath": "customer.name" },
            { "nodeId": "gross", "fieldPath": "", "expr": { "lang": "rhai", "source": "field(\"line.Qty\") * 2" } },
            { "nodeId": "chk", "fieldPath": "flag" },
            { "nodeId": "bar", "fieldPath": "sku" },
            { "nodeId": "cellField", "fieldPath": "customer.name" },
            { "nodeId": "itemSku", "fieldPath": "item.sku" },
            { "nodeId": "itemQty", "fieldPath": "item.Qty" }
        ],
        "repeats": [{
            "nodeId": "items",
            "collectionPath": "items",
            "alias": "item",
            "filter": { "lang": "rhai", "source": "field(\"item.Qty\") > 0" },
            "groups": [{
                "id": "bySku",
                "keyPath": "item.sku",
                "sortDir": "asc",
                "repeatHeader": true,
                "header": {
                    "id": "gh",
                    "kind": "section",
                    "frame": { "x": 0, "y": 0, "width": 190, "height": 10 },
                    "children": [{
                        "id": "ghText",
                        "kind": "text",
                        "text": "Group",
                        "frame": { "x": 0, "y": 0, "width": 190, "height": 10 }
                    }]
                },
                "footer": {
                    "id": "gf",
                    "kind": "section",
                    "frame": { "x": 0, "y": 0, "width": 190, "height": 10 },
                    "children": [{
                        "id": "gfText",
                        "kind": "text",
                        "text": "End",
                        "frame": { "x": 0, "y": 0, "width": 190, "height": 10 }
                    }]
                }
            }]
        }],
        "conditions": [{ "nodeId": "cond", "fieldPath": "show", "operator": "truthy" }],
        "visibilities": [
            { "nodeId": "vis", "expr": { "lang": "rhai", "source": "field(\"hide\")" } },
            { "nodeId": "visNull", "expr": null }
        ],
        "totals": [{
            "id": "tq",
            "nodeIds": ["totalQty"],
            "kind": "sum",
            "fieldPath": "item.Qty",
            "scope": "report"
        }],
        "assets": [{
            "id": "img-abc",
            "mediaType": "image/png",
            "dataBase64": "aGVsbG8="
        }],
        "losses": [{
            "catalogId": "loss.test.formula",
            "status": "open",
            "sourceRef": "formula:1",
            "occurrenceId": occurrence,
            "payload": "{fn}",
            "nodeIds": ["cust"]
        }],
        "decisions": [{
            "occurrenceId": occurrence,
            "catalogId": "loss.test.formula",
            "sourceRef": "formula:1",
            "patch": { "kind": "binding" }
        }]
    });

    let legacy: LegacyProjectIr = serde_json::from_value(legacy_json).expect("legacy shape");
    legacy.validate().expect("legacy invariants");

    let migrated = v2::migrate(&legacy).expect("migration");
    migrated.ir.validate().expect("migrated v2 invariants");
    assert!(migrated.warnings.is_empty(), "{:?}", migrated.warnings);

    let root = &migrated.ir.document;
    let cust = node(root, "cust").unwrap();
    assert_eq!(
        cust.data.as_ref().unwrap().field_path.as_deref(),
        Some("customer.name")
    );
    let gross = node(root, "gross").unwrap();
    assert_eq!(
        gross.data.as_ref().unwrap().expr.as_ref().unwrap().source,
        "field(\"line.Qty\") * 2"
    );
    assert!(gross.data.as_ref().unwrap().field_path.is_none());
    assert_eq!(
        node(root, "chk")
            .unwrap()
            .data
            .as_ref()
            .unwrap()
            .field_path
            .as_deref(),
        Some("flag")
    );
    assert_eq!(
        node(root, "bar")
            .unwrap()
            .data
            .as_ref()
            .unwrap()
            .field_path
            .as_deref(),
        Some("sku")
    );

    let total = node(root, "totalQty").unwrap();
    assert_eq!(total.total_id.as_deref(), Some("tq"));
    assert!(total.data.is_none());
    assert_eq!(migrated.ir.totals[0].id, "tq");
    assert_eq!(migrated.ir.totals[0].kind.as_str(), "sum");

    let items = node(root, "items").unwrap();
    let repeat = items.repeat.as_ref().unwrap();
    assert_eq!(repeat.collection_path, "items");
    assert_eq!(repeat.alias, "item");
    assert_eq!(
        repeat.filter.as_ref().unwrap().source,
        "field(\"item.Qty\") > 0"
    );
    assert_eq!(repeat.groups.len(), 1);
    assert_eq!(repeat.groups[0].id, "bySku");
    assert_eq!(repeat.groups[0].sort_dir.as_str(), "asc");
    assert!(node(repeat.groups[0].header.as_ref().unwrap(), "ghText").is_some());
    assert!(node(repeat.groups[0].footer.as_ref().unwrap(), "gfText").is_some());

    let cond = node(root, "cond").unwrap();
    assert_eq!(cond.condition.as_ref().unwrap().field_path, "show");
    assert_eq!(cond.condition.as_ref().unwrap().operator.as_str(), "truthy");

    let vis = node(root, "vis").unwrap();
    assert_eq!(
        vis.hide_when.as_ref().unwrap().as_ref().unwrap().source,
        "field(\"hide\")"
    );
    let vis_null = node(root, "visNull").unwrap();
    assert_eq!(vis_null.hide_when, Some(None));

    let logo = node(root, "logo").unwrap();
    let image = logo.image.as_ref().unwrap();
    assert_eq!(image.source.as_deref(), Some("assets/img-abc.png"));
    assert_eq!(image.fit(), v2::ImageFit::Contain);
    assert_eq!(
        migrated.assets.get("assets/img-abc.png").map(Vec::as_slice),
        Some(b"hello".as_slice())
    );

    assert!(node(root, "cellText").is_some());
    assert!(node(root, "cellField").is_some());
    assert_eq!(
        node(root, "cellField")
            .unwrap()
            .data
            .as_ref()
            .unwrap()
            .field_path
            .as_deref(),
        Some("customer.name")
    );

    assert_eq!(migrated.ir.losses, legacy.losses);
    assert_eq!(migrated.ir.decisions, legacy.decisions);
    assert_eq!(migrated.ir.meta.importer.as_deref(), Some("test"));
    assert_eq!(migrated.ir.page_setup.columns, Some(1));
    assert_eq!(
        migrated.ir.page_setup.running_header.as_deref(),
        Some("Page {page}")
    );
    assert_eq!(
        migrated.ir.fields[1].format.as_ref().unwrap().pattern,
        "#,##0.00"
    );
    assert_eq!(migrated.ir.fields[2].prompt.as_deref(), Some("SKU"));
    assert_eq!(migrated.ir.fields[2].default.as_ref().unwrap(), &json!("A"));

    let text = migrated.ir.to_json_string(true).unwrap();
    for legacy_key in [
        "\"bindings\"",
        "\"repeats\"",
        "\"conditions\"",
        "\"visibilities\"",
        "\"assets\"",
        "\"assetId\"",
    ] {
        assert!(!text.contains(legacy_key), "legacy key {legacy_key} leaked");
    }
    let reread = v2::from_json_str(&text).expect("v2 re-read");
    assert_eq!(reread.ir, migrated.ir);
    assert!(!reread.migrated);
}

#[test]
fn hide_when_null_is_distinct_from_absent_and_round_trips() {
    let mut value = flow_document();
    let children = value["document"]["children"].as_array_mut().unwrap();
    children.push(json!({
        "id": "hidden",
        "kind": "text",
        "text": "hidden",
        "hideWhen": null
    }));
    let ir = v2_from_value(value);
    ir.validate().expect("null guard is valid");
    assert_eq!(node(&ir.document, "hidden").unwrap().hide_when, Some(None));
    assert_eq!(node(&ir.document, "t").unwrap().hide_when, None);

    let text = ir.to_json_string(true).unwrap();
    assert!(text.contains("\"hideWhen\": null"));
    let reread = v2::from_json_str(&text).unwrap();
    assert_eq!(reread.ir.document, ir.document);
}

#[test]
fn grid_derivation_is_micrometre_exact() {
    let value = positioned_document();
    let ir = v2_from_value(value);
    let report = ir.validate_report();
    assert!(report.is_ok(), "{:?}", report.errors);
    assert!(report.warnings.is_empty());

    // 180 mm / 12 columns: col 0 = 0 mm, span 1 = 15 mm.
    assert_eq!(v2::derive_grid_um(180_000, 0, 12), 0);
    assert_eq!(v2::derive_grid_um(180_000, 1, 12), 15_000);
    assert_eq!(v2::derive_grid_um(180_000, 3, 12), 45_000);
    assert_eq!(v2::derive_grid_um(180_000, 11, 12), 165_000);
    // 100 mm / 3 columns: 33.333 mm (round to the nearest micrometre).
    assert_eq!(v2::derive_grid_um(100_000, 1, 3), 33_333);
    assert_eq!(v2::derive_grid_um(100_000, 2, 3), 66_667);

    // A coherent 45.000 mm passes; 45.001 mm fails with expected/actual.
    let mut bad = positioned_document();
    bad["document"]["children"][0]["frame"]["x"] = json!(45.001);
    bad["document"]["children"][0]["gridRef"] = json!({ "col": 3, "span": 2 });
    bad["document"]["children"][0]["frame"]["width"] = json!(30.0);
    let report = v2_from_value(bad).validate_report();
    assert!(!report.is_ok());
    let finding = report
        .errors
        .iter()
        .find(|finding| finding.code == "grid.x")
        .expect("grid.x finding");
    assert_eq!(finding.expected.as_deref(), Some("45.000 mm (45000 µm)"));
    assert_eq!(finding.actual.as_deref(), Some("45.001 mm (45001 µm)"));

    // Nested content box: 90 mm - 2 mm - 3 mm = 85 mm; col 1 = 7.083 mm.
    let mut nested = positioned_document();
    nested["document"]["children"] = json!([{
        "id": "nested",
        "kind": "section",
        "frame": { "x": 0, "y": 0, "width": 90, "height": 100 },
        "styleHints": { "padding": { "left": 2, "right": 3 } },
        "children": [{
            "id": "n",
            "kind": "text",
            "text": "n",
            "frame": { "x": 7.083, "y": 0, "width": 7.083, "height": 10 },
            "gridRef": { "col": 1, "span": 1 }
        }]
    }]);
    let report = v2_from_value(nested.clone()).validate_report();
    assert!(report.is_ok(), "{:?}", report.errors);
    nested["document"]["children"][0]["children"][0]["frame"]["x"] = json!(7.084);
    let report = v2_from_value(nested).validate_report();
    assert!(error_codes(&report).contains(&"grid.x"));
}

#[test]
fn millimetre_quantum_rejects_sub_micrometre_values() {
    let mut value = positioned_document();
    value["document"]["children"][0]["frame"]["x"] = json!(0.0001);
    let ir = v2_from_value(value);
    let report = ir.validate_report();
    let finding = report
        .errors
        .iter()
        .find(|finding| finding.code == "mm.precision")
        .expect("precision finding");
    assert_eq!(finding.actual.as_deref(), Some("0.0001"));

    // Trailing zeros are exact: 1.0000 mm is still 1 mm (no gridRef, so the
    // check is about the quantum only).
    let mut exact = positioned_document();
    exact["document"]["children"][0]
        .as_object_mut()
        .unwrap()
        .remove("gridRef");
    exact["document"]["children"][0]["frame"]["x"] = json!(1.0);
    assert!(v2_from_value(exact).validate().is_ok());
}

#[test]
fn image_sources_and_the_naming_rule() {
    use v2::ImageSource;

    assert!(matches!(
        v2::parse_image_source("assets/company-logo.png"),
        Ok(ImageSource::Path("assets/company-logo.png"))
    ));
    for invalid in [
        "",
        "/assets/x.png",
        "../x.png",
        "C:/x.png",
        "a\\b.png",
        "a//b.png",
    ] {
        assert!(v2::parse_image_source(invalid).is_err(), "{invalid:?}");
    }
    let uri = v2::parse_image_source("data:image/png;base64,aGVsbG8=").unwrap();
    assert!(matches!(
        uri,
        ImageSource::DataUri {
            media_type: "image/png",
            payload: "aGVsbG8="
        }
    ));
    // The schema accepts the unpadded form too.
    assert!(v2::parse_image_source("data:image/png;base64,aGVsbG8").is_ok());
    assert!(v2::parse_image_source("data:image/png;base64,a").is_err());
    assert!(v2::parse_image_source("data:image/tiff;base64,aGVsbG8=").is_err());
    assert!(v2::parse_image_source("data:image/png;base64,***").is_err());

    assert_eq!(
        v2::sanitize_asset_file_name(Some("Company Logo.PNG"), "image/png", b"x"),
        "assets/company-logo.png"
    );
    let fallback = v2::sanitize_asset_file_name(None, "image/png", b"x");
    assert!(fallback.starts_with("assets/img-"));
    assert!(fallback.ends_with(".png"));
    assert_eq!(fallback.len(), "assets/img-".len() + 12 + ".png".len());

    let mut allocator = v2::AssetNameAllocator::new();
    let first = allocator.allocate(Some("Logo.PNG"), "image/png", b"same");
    let second = allocator.allocate(Some("Other.PNG"), "image/png", b"same");
    assert_eq!(first, second, "same bytes dedup to one file");
    let third = allocator.allocate(Some("Logo.PNG"), "image/png", b"different");
    assert_eq!(third, "assets/logo-2.png");
}

#[test]
fn shared_image_paths_are_allowed_and_case_variants_are_rejected() {
    let mut value = flow_document();
    value["document"]["children"] = json!([
        { "id": "one", "kind": "image", "image": { "source": "assets/logo.png" } },
        { "id": "two", "kind": "image", "image": { "source": "assets/logo.png" } }
    ]);
    v2_from_value(value)
        .validate()
        .expect("the same external path may back multiple placements");

    let mut value = flow_document();
    value["document"]["children"] = json!([
        { "id": "one", "kind": "image", "image": { "source": "assets/logo.png" } },
        { "id": "two", "kind": "image", "image": { "source": "assets/Logo.png" } }
    ]);
    let report = v2_from_value(value).validate_report();
    assert!(
        error_codes(&report).contains(&"image.duplicate-path"),
        "case variants of one path are ambiguous: {:?}",
        error_codes(&report)
    );
}

#[test]
fn externalize_and_embed_round_trip() {
    let mut value = flow_document();
    value["document"]["children"] = json!([
        {
            "id": "one",
            "kind": "image",
            "label": "Company Logo",
            "image": { "source": PNG_DATA_URI }
        },
        {
            "id": "two",
            "kind": "image",
            "image": { "source": PNG_DATA_URI }
        }
    ]);
    let mut ir = v2_from_value(value);
    ir.validate().unwrap();

    let files = v2::externalize_embedded_images(&mut ir).expect("externalize");
    assert_eq!(files.len(), 1, "same bytes = one file");
    ir.validate()
        .expect("two placements sharing one external path are legal");
    let path = node(&ir.document, "one")
        .unwrap()
        .image
        .as_ref()
        .unwrap()
        .source
        .clone()
        .unwrap();
    assert_eq!(path, "assets/company-logo.png");
    assert_eq!(
        node(&ir.document, "two")
            .unwrap()
            .image
            .as_ref()
            .unwrap()
            .source
            .as_deref()
            .unwrap(),
        path
    );
    assert_eq!(
        files.get(&path).map(Vec::as_slice),
        Some(
            rpt_core::b64::decode(
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/l8v0NwAAAABJRU5ErkJggg=="
            )
            .unwrap()
            .as_slice()
        )
    );
    assert!(v2::collect_referenced_paths(&ir).contains(&path));

    let report = v2::embed_images(&mut ir, &files);
    assert_eq!(report.embedded, 2);
    assert!(report.missing.is_empty());
    assert!(report.unsupported.is_empty());
    assert!(
        node(&ir.document, "one")
            .unwrap()
            .image
            .as_ref()
            .unwrap()
            .source
            .as_deref()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );

    let mut missing = BTreeMap::new();
    missing.insert("assets/other.png".to_string(), b"not an image".to_vec());
    let mut ir2 = v2_from_value(flow_document());
    ir2.document = v2::Node::section(
        "root",
        vec![
            v2::Node::new("img", rpt_core::NodeKind::Image)
                .unwrap()
                .with_image(v2::ImageSpec::path("assets/other.png")),
        ],
    )
    .unwrap();
    let report = v2::embed_images(&mut ir2, &missing);
    assert_eq!(report.unsupported, vec!["assets/other.png".to_string()]);
    let report = v2::embed_images(&mut ir2, &BTreeMap::new());
    assert_eq!(report.missing, vec!["assets/other.png".to_string()]);
}

use std::collections::BTreeMap;

#[test]
fn validation_reports_the_v2_invariants() {
    // Duplicate node id.
    let mut duplicate = flow_document();
    duplicate["document"]["children"][1]["id"] = json!("t");
    assert!(
        error_codes(&v2_from_value(duplicate).validate_report()).contains(&"node.duplicate-id")
    );

    // text + runs.
    let mut both = flow_document();
    both["document"]["children"][0]["runs"] = json!([{ "text": "x" }]);
    assert!(error_codes(&v2_from_value(both).validate_report()).contains(&"node.text-runs-both"));

    // Leaf with children.
    let mut leaf = flow_document();
    leaf["document"]["children"][1]["children"] = json!([]);
    assert!(
        error_codes(&v2_from_value(leaf).validate_report())
            .contains(&"node.children-outside-container")
    );

    // data on a text node.
    let mut data_on_text = flow_document();
    data_on_text["document"]["children"][0]["data"] = json!({ "fieldPath": "x" });
    assert!(
        error_codes(&v2_from_value(data_on_text).validate_report())
            .contains(&"node.data-outside-value-leaf")
    );

    // fieldPath + expr.
    let mut both_sources = flow_document();
    both_sources["document"]["children"][1]["data"] = json!({
        "fieldPath": "x",
        "expr": { "lang": "rhai", "source": "1" }
    });
    assert!(
        error_codes(&v2_from_value(both_sources).validate_report()).contains(&"node.data-both")
    );

    // totalId on a non-field.
    let mut total_on_text = flow_document();
    total_on_text["document"]["children"][0]["totalId"] = json!("tq");
    let report = v2_from_value(total_on_text).validate_report();
    assert!(error_codes(&report).contains(&"node.total-id-outside-field"));

    // totalId that does not resolve.
    let mut unknown_total = flow_document();
    unknown_total["document"]["children"][1]["totalId"] = json!("missing");
    assert!(
        error_codes(&v2_from_value(unknown_total).validate_report())
            .contains(&"node.unknown-total")
    );

    // Empty repeat alias.
    let mut alias = flow_document();
    alias["document"]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "r", "kind": "repeat", "repeat": { "collectionPath": "items", "alias": "" }
        }));
    assert!(error_codes(&v2_from_value(alias).validate_report()).contains(&"repeat.alias"));

    // Groups on a flow document.
    let mut groups = flow_document();
    groups["document"]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "r", "kind": "repeat",
            "repeat": {
                "collectionPath": "items", "alias": "item",
                "groups": [{ "id": "g", "keyPath": "item.sku" }]
            }
        }));
    assert!(
        error_codes(&v2_from_value(groups).validate_report())
            .contains(&"repeat.groups-outside-positioned")
    );

    // Role on a non-section.
    let mut role = flow_document();
    role["document"]["children"][0]["role"] = json!("detail");
    let report = v2_from_value(role).validate_report();
    assert!(error_codes(&report).contains(&"node.role-outside-section"));
    assert!(error_codes(&report).contains(&"node.role-outside-positioned"));

    // Missing frame on a positioned node.
    let mut frame = positioned_document();
    frame["document"]["children"][0]
        .as_object_mut()
        .unwrap()
        .remove("frame");
    assert!(error_codes(&v2_from_value(frame).validate_report()).contains(&"layout.frame-missing"));

    // Frame on a flow node.
    let mut flow_frame = flow_document();
    flow_frame["document"]["children"][0]["frame"] =
        json!({ "x": 0, "y": 0, "width": 10, "height": 10 });
    assert!(
        error_codes(&v2_from_value(flow_frame).validate_report())
            .contains(&"layout.frame-outside-positioned")
    );

    // gridRef without a declared grid.
    let mut no_grid = positioned_document();
    no_grid["pageSetup"].as_object_mut().unwrap().remove("grid");
    assert!(error_codes(&v2_from_value(no_grid).validate_report()).contains(&"grid.missing"));

    // gridRef out of bounds.
    let mut bounds = positioned_document();
    bounds["document"]["children"][0]["gridRef"] = json!({ "col": 11, "span": 2 });
    assert!(error_codes(&v2_from_value(bounds).validate_report()).contains(&"grid.bounds"));

    // Table collision and a container inside a cell.
    let mut table = positioned_document();
    table["document"]["children"][0] = json!({
        "id": "table",
        "kind": "table",
        "frame": { "x": 0, "y": 0, "width": 180, "height": 50 },
        "table": {
            "columns": [90, 90],
            "rows": [{
                "cells": [
                    { "children": [] },
                    { "rowSpan": 2, "children": [] }
                ]
            }, {
                "cells": [{
                    "colSpan": 2,
                    "children": [{
                        "id": "inner",
                        "kind": "section",
                        "frame": { "x": 0, "y": 0, "width": 180, "height": 10 }
                    }]
                }]
            }]
        }
    });
    let report = v2_from_value(table).validate_report();
    let codes = error_codes(&report);
    assert!(codes.contains(&"table.cell-kind"), "{codes:?}");
    assert!(codes.contains(&"table.cell-collision"), "{codes:?}");

    // Pie with two series.
    let mut pie = flow_document();
    pie["document"]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "chart", "kind": "chart",
            "chart": {
                "kind": "pie", "categoryPath": "x",
                "series": [{ "path": "x", "agg": "sum" }, { "path": "x", "agg": "avg" }]
            }
        }));
    assert!(error_codes(&v2_from_value(pie).validate_report()).contains(&"chart.pie-series"));

    // Total without the required field path; group without resetOn.
    let mut totals = flow_document();
    totals["totals"] = json!([
        { "id": "sum", "kind": "sum", "fieldPath": "", "scope": "report" },
        { "id": "grp", "kind": "count", "fieldPath": "", "scope": "group" }
    ]);
    let report = v2_from_value(totals).validate_report();
    let codes = error_codes(&report);
    assert!(codes.contains(&"total.field-path"), "{codes:?}");
    assert!(codes.contains(&"total.reset-on"), "{codes:?}");

    // Unknown data source reference and duplicate ids.
    let mut fields = flow_document();
    fields["dataSources"] = json!([{ "id": "src", "kind": "sql" }]);
    fields["fields"][0]["sourceId"] = json!("missing");
    assert!(
        error_codes(&v2_from_value(fields).validate_report()).contains(&"field.unknown-source")
    );

    // Loss occurrence mismatch.
    let mut loss = flow_document();
    loss["losses"] = json!([{
        "catalogId": "loss.x", "status": "open", "sourceRef": "s",
        "occurrenceId": "0000000000000000"
    }]);
    assert!(error_codes(&v2_from_value(loss).validate_report()).contains(&"loss.occurrence-id"));

    // Negative page content box.
    let mut margins = flow_document();
    margins["pageSetup"]["margins"]["left"] = json!(205);
    assert!(error_codes(&v2_from_value(margins).validate_report()).contains(&"page.content-width"));
}

#[test]
fn additive_values_warn_and_never_fail() {
    let mut value = flow_document();
    value["document"]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "cond", "kind": "conditional",
            "condition": { "fieldPath": "x", "operator": "startsWith" },
            "children": []
        }));
    value["document"]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "bar", "kind": "barcode",
            "barcode": { "symbology": "code93" },
            "data": { "fieldPath": "x" }
        }));
    value["fields"][0]["type"] = json!("decimal");
    let ir = v2_from_value(value);
    let report = ir.validate_report();
    assert!(report.is_ok(), "{:?}", report.errors);
    let codes = warning_codes(&report);
    assert!(codes.contains(&"condition.unknown-operator"), "{codes:?}");
    assert!(codes.contains(&"barcode.unknown-symbology"), "{codes:?}");
    assert!(codes.contains(&"field.unknown-type"), "{codes:?}");

    // Unknown expression engines degrade with a warning too.
    let mut expr = flow_document();
    expr["document"]["children"][1]["data"] = json!({
        "expr": { "lang": "python", "source": "1 + 1" }
    });
    let report = v2_from_value(expr).validate_report();
    assert!(report.is_ok());
    assert!(warning_codes(&report).contains(&"expr.unknown-lang"));

    // Unknown behavior values warn.
    let mut behavior = positioned_document();
    behavior["document"]["children"][0]["behavior"] =
        json!({ "overflow": "clip", "anchor": "sticky" });
    let report = v2_from_value(behavior).validate_report();
    assert!(report.is_ok());
    assert!(warning_codes(&report).contains(&"behavior.unknown-overflow"));
    assert!(warning_codes(&report).contains(&"behavior.unknown-anchor"));
}

#[test]
fn v2_writer_drops_unknown_properties_so_the_host_gates_the_save() {
    // D020 / WP40: the reader warns (forward-compatible), but the canonical
    // writer emits the closed v2 shape. The host must therefore confirm the
    // loss before saving a file that carried unknown properties.
    let mut value = flow_document();
    value["future"] = json!({ "feature": true });
    let loaded = v2::from_json_value(value).expect("unknown properties warn, not fail");
    assert!(
        loaded
            .warnings
            .iter()
            .any(|finding| finding.code == "property.unknown"),
        "missing property.unknown warning: {:?}",
        loaded.warnings
    );
    let text = loaded
        .ir
        .to_json_string(true)
        .expect("the loaded document writes");
    assert!(
        !text.contains("future"),
        "the canonical writer emits the closed v2 shape"
    );
}

#[test]
fn v2_reader_warns_on_unknown_document_properties_and_closed_structs_still_fail() {
    // Additive-forward tolerance (rpts-v2 §3): unknown document properties are
    // ignored with a warning, never a silent success.
    for (label, positioned) in [
        ("top", false),
        ("node", false),
        ("frame", true),
        ("data", false),
        ("repeat", false),
    ] {
        let mut value = if positioned {
            positioned_document()
        } else {
            flow_document()
        };
        match label {
            "top" => value["bogus"] = json!(1),
            "node" => value["document"]["children"][0]["bogus"] = json!(1),
            "frame" => value["document"]["children"][0]["frame"]["bogus"] = json!(1),
            "data" => value["document"]["children"][1]["data"]["bogus"] = json!(1),
            "repeat" => value["document"]["children"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "id": "r", "kind": "repeat",
                    "repeat": { "collectionPath": "items", "alias": "item", "bogus": 1 }
                })),
            _ => unreachable!(),
        }
        let loaded = v2::from_json_value(value).unwrap_or_else(|error| {
            panic!("{label}: unknown property must warn, not fail: {error}")
        });
        assert!(
            loaded
                .warnings
                .iter()
                .any(|finding| finding.code == "property.unknown"),
            "{label}: missing property.unknown warning: {:?}",
            loaded.warnings
        );
    }

    // Strict reads (the producer/schema contract) reject the same property.
    assert!(v2::from_json_value_strict(flow_document()).is_ok());
    let mut strict = flow_document();
    strict["bogus"] = json!(1);
    assert!(v2::from_json_value_strict(strict).is_err());

    // Closed structs are a hard read error: a wrong key there means the file
    // lies about a construct (style/run grammar, leaf defs).
    let mut style = flow_document();
    style["document"]["children"][0]["styleHints"] = json!({ "bogus": 1 });
    assert!(v2::from_json_value(style).is_err());

    let mut barcode = flow_document();
    barcode["document"]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "bar", "kind": "barcode",
            "barcode": { "symbology": "code128", "bogus": 1 }
        }));
    assert!(v2::from_json_value(barcode).is_err());

    let mut chart = flow_document();
    chart["document"]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "chart", "kind": "chart",
            "chart": { "kind": "bar", "categoryPath": "x",
                       "series": [{ "path": "x", "agg": "sum", "bogus": 1 }] }
        }));
    assert!(v2::from_json_value(chart).is_err());

    let mut crosstab = flow_document();
    crosstab["document"]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "ct", "kind": "crosstab",
            "crosstab": { "rowKeyPath": "x", "colKeyPath": "x", "measurePath": "x",
                          "agg": "sum", "bogus": 1 }
        }));
    assert!(v2::from_json_value(crosstab).is_err());

    let mut checkbox = flow_document();
    checkbox["document"]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "chk", "kind": "checkbox", "checkbox": { "bogus": 1 }
        }));
    assert!(v2::from_json_value(checkbox).is_err());
}

#[test]
fn legacy_reader_refuses_v2() {
    let text = v2_from_value(flow_document())
        .to_json_string(false)
        .unwrap();
    assert!(serde_json::from_str::<LegacyProjectIr>(&text).is_err());
}

#[test]
fn writers_are_stable_and_emit_the_optional_registries() {
    let ir = v2_from_value(flow_document());
    let text = ir.to_json_string(false).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    let object = value.as_object().unwrap();
    let keys: Vec<&str> = object.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        vec![
            "$schema",
            "schemaVersion",
            "layout",
            "meta",
            "pageSetup",
            "dataSources",
            "fields",
            "document",
            "totals",
            "losses",
            "decisions"
        ]
    );
    assert_eq!(object["dataSources"], json!([]));
    assert_eq!(object["totals"], json!([]));
    assert_eq!(object["losses"], json!([]));
    assert_eq!(object["decisions"], json!([]));
    assert_eq!(object["layout"], json!("flow"));
    assert_eq!(text, ir.to_json_string(false).unwrap());
}

#[test]
fn migration_disambiguates_case_insensitive_asset_paths() {
    let legacy = serde_json::from_value::<LegacyProjectIr>(json!({
        "schemaVersion": "1",
        "layout": "positioned",
        "meta": { "name": "Assets" },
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
                { "id": "a", "kind": "image", "assetId": "img-A", "frame": { "x": 0, "y": 0, "width": 10, "height": 10 } },
                { "id": "b", "kind": "image", "assetId": "img-a", "frame": { "x": 10, "y": 0, "width": 10, "height": 10 } }
            ]
        },
        "bindings": [],
        "repeats": [],
        "conditions": [],
        "visibilities": [],
        "totals": [],
        "assets": [
            { "id": "img-A", "mediaType": "image/png", "dataBase64": "aGVsbG8=" },
            { "id": "img-a", "mediaType": "image/png", "dataBase64": "d29ybGQ=" }
        ],
        "losses": [],
        "decisions": []
    }))
    .unwrap();
    legacy.validate().unwrap();
    let migrated = v2::migrate(&legacy).unwrap();
    assert_eq!(
        node(&migrated.ir.document, "a")
            .unwrap()
            .image
            .as_ref()
            .unwrap()
            .source
            .as_deref(),
        Some("assets/img-A.png")
    );
    assert_eq!(
        node(&migrated.ir.document, "b")
            .unwrap()
            .image
            .as_ref()
            .unwrap()
            .source
            .as_deref(),
        Some("assets/img-a-2.png")
    );
}

#[test]
fn migration_rejects_duplicate_bindings() {
    let mut value = flow_document();
    value["schemaVersion"] = json!("0");
    value["document"] = json!({
        "id": "root",
        "kind": "section",
        "children": [{ "id": "f", "kind": "field" }]
    });
    value["bindings"] = json!([
        { "nodeId": "f", "fieldPath": "x" },
        { "nodeId": "f", "fieldPath": "x" }
    ]);
    value["repeats"] = json!([]);
    value["conditions"] = json!([]);
    value["visibilities"] = json!([]);
    value["totals"] = json!([]);
    value["assets"] = json!([]);
    value["losses"] = json!([]);
    value["decisions"] = json!([]);
    value["layout"] = json!("flow");
    let legacy: LegacyProjectIr = serde_json::from_value(value).unwrap();
    legacy
        .validate()
        .expect("legacy itself tolerates the duplicate");
    let error = v2::migrate(&legacy).unwrap_err();
    assert!(
        error.to_string().contains("more than one binding"),
        "{error}"
    );
}
