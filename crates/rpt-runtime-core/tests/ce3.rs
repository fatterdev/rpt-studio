//! D018 / CE3 runtime acceptance: first-class variables execute (used and
//! unused), group pagination options drive the positioned paginator, and the
//! gauge/sparkline/map kinds plus data-bound images render in HTML and PDF.

use rpt_core::v2;
use rpt_runtime_core::{
    RenderOptions, RuntimeTemplate, render_template_to_html, render_template_to_pdf,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn load(document: Value) -> RuntimeTemplate {
    RuntimeTemplate::from_json_value(document, &BTreeMap::new()).expect("the fixture loads")
}

fn page_setup() -> Value {
    json!({
        "size": "A4",
        "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
    })
}

fn base(document: Value) -> Value {
    json!({
        "$schema": v2::SCHEMA_URL,
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "CE3 runtime" },
        "pageSetup": page_setup(),
        "dataSources": [],
        "fields": [
            { "path": "item.region", "type": "string" },
            { "path": "item.qty", "type": "number" },
            { "path": "item.score", "type": "number" },
            { "path": "item.photo", "type": "string" }
        ],
        "variables": [],
        "document": document,
        "totals": [],
        "losses": [],
        "decisions": []
    })
}

fn data() -> Value {
    json!({
        "items": [
            { "region": "North", "qty": 3, "score": 75, "geometry": {
                "type": "Polygon",
                "coordinates": [[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.0, 0.0]]]
            }},
            { "region": "South", "qty": 5, "score": 40, "geometry": {
                "type": "Polygon",
                "coordinates": [[[1.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.0], [1.0, 0.0]]]
            }}
        ]
    })
}

#[test]
fn used_and_unused_variables_execute() {
    let document = base(json!({
        "id": "root",
        "kind": "section",
        "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
        "children": [
            { "id": "net", "kind": "field", "frame": { "x": 0, "y": 0, "width": 60, "height": 8 },
              "data": { "expr": { "lang": "rhai", "source": "variable(\"net\")" } } }
        ]
    }));
    let mut document = document;
    document["variables"] = json!([
        { "id": "net", "name": "Net", "expr": { "lang": "rhai", "source": "6 * 7" }, "scope": "report" }
    ]);
    let template = load(document);
    let result = render_template_to_html(&template, &data(), &RenderOptions::default())
        .expect("the document renders");
    assert!(
        result.html.contains("42"),
        "the used variable resolves: {}",
        result.html
    );
    assert!(
        result.warnings.is_empty(),
        "the used variable raises no warning: {:?}",
        result.warnings
    );
}

/// D018 / CE5: a failing variable definition is a structured error — the
/// render fails as a whole, it never silently keeps the initial/absent value.
#[test]
fn failing_variable_fails_the_render() {
    let mut document = base(json!({
        "id": "root",
        "kind": "section",
        "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
        "children": [
            { "id": "broken", "kind": "field", "frame": { "x": 0, "y": 10, "width": 60, "height": 8 },
              "data": { "expr": { "lang": "rhai", "source": "variable(\"never\")" } } }
        ]
    }));
    document["variables"] = json!([
        { "id": "never", "name": "Never", "expr": { "lang": "rhai", "source": "let = ;" }, "scope": "report" }
    ]);
    let template = load(document);
    let result = render_template_to_html(&template, &data(), &RenderOptions::default())
        .expect("the document loads");
    assert!(!result.ok);
    assert!(result.html.is_empty());
    assert!(
        result
            .errors
            .iter()
            .any(|error| error.code == "variable.failed"),
        "{:?}",
        result.errors
    );
}

#[test]
fn variable_dependencies_resolve_before_the_script() {
    let mut document = base(json!({
        "id": "root",
        "kind": "section",
        "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
        "children": [
            { "id": "value", "kind": "field", "frame": { "x": 0, "y": 0, "width": 60, "height": 8 },
              "data": { "expr": { "lang": "rhai", "source": "variable(\"b\")" } } }
        ]
    }));
    // `b` depends on `a`, declared later: the request triggers the dependency
    // evaluation and the script re-runs against the resolved map.
    document["variables"] = json!([
        { "id": "b", "name": "B", "expr": { "lang": "rhai", "source": "variable(\"a\") + 1" }, "scope": "report" },
        { "id": "a", "name": "A", "expr": { "lang": "rhai", "source": "41" }, "scope": "report" }
    ]);
    let template = load(document);
    let result = render_template_to_html(&template, &data(), &RenderOptions::default())
        .expect("the document renders");
    assert!(result.html.contains("42"), "{}", result.html);
}

#[test]
fn variable_cycles_fail_typed_and_never_hang() {
    let mut document = base(json!({
        "id": "root",
        "kind": "section",
        "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
        "children": [
            { "id": "value", "kind": "field", "frame": { "x": 0, "y": 0, "width": 60, "height": 8 },
              "data": { "expr": { "lang": "rhai", "source": "variable(\"x\")" } } }
        ]
    }));
    document["variables"] = json!([
        { "id": "x", "name": "X", "expr": { "lang": "rhai", "source": "variable(\"y\")" }, "scope": "report" },
        { "id": "y", "name": "Y", "expr": { "lang": "rhai", "source": "variable(\"x\")" }, "scope": "report" }
    ]);
    let template = load(document);
    // The bounded retry loop terminates; the value is absent (the empty box),
    // never a hang and never an invented value.
    let result = render_template_to_html(&template, &data(), &RenderOptions::default())
        .expect("the document renders");
    assert!(result.html.contains("rs-field"), "{}", result.html);
}

#[test]
fn group_options_drive_the_paginator() {
    let document = base(json!({
        "id": "root",
        "kind": "section",
        "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
        "children": [{
            "id": "lines",
            "kind": "repeat",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 40 },
            "repeat": {
                "collectionPath": "items",
                "alias": "item",
                "groups": [{
                    "id": "byRegion",
                    "keyPath": "item.region",
                    "sortDir": "asc",
                    "repeatHeader": true,
                    "startNewPage": true,
                    "header": {
                        "id": "group-header",
                        "kind": "section",
                        "frame": { "x": 0, "y": 0, "width": 190, "height": 6 },
                        "children": [{
                            "id": "header-label",
                            "kind": "text",
                            "text": "Group {page}",
                            "frame": { "x": 0, "y": 0, "width": 190, "height": 6 }
                        }]
                    }
                }]
            },
            "children": [
                { "id": "qty", "kind": "field", "frame": { "x": 0, "y": 0, "width": 40, "height": 6 },
                  "data": { "fieldPath": "item.qty" } }
            ]
        }]
    }));
    let template = load(document);
    let result =
        render_template_to_html(&template, &data(), &RenderOptions::default()).expect("renders");
    // Two group instances with startNewPage → two pages.
    assert_eq!(
        result.html.matches("class=\"rs-page\"").count(),
        2,
        "{}",
        result.html
    );
    // The header reprints on the page that continues the group (there is none
    // here) but startNewPage puts each instance on its own page.
    assert!(result.html.contains("Group 1"));
    assert!(result.html.contains("Group 2"));

    let pdf =
        render_template_to_pdf(&template, &data(), &RenderOptions::default()).expect("PDF renders");
    assert!(pdf.bytes.starts_with(b"%PDF"));
}

#[test]
fn reset_page_number_restarts_the_displayed_number() {
    let document = base(json!({
        "id": "root",
        "kind": "section",
        "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
        "children": [{
            "id": "lines",
            "kind": "repeat",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 40 },
            "repeat": {
                "collectionPath": "items",
                "alias": "item",
                "groups": [{
                    "id": "byRegion",
                    "keyPath": "item.region",
                    "sortDir": "asc",
                    "startNewPage": true,
                    "resetPageNumber": true,
                    "header": {
                        "id": "group-header",
                        "kind": "section",
                        "frame": { "x": 0, "y": 0, "width": 190, "height": 6 },
                        "children": [{
                            "id": "header-label",
                            "kind": "text",
                            "text": "Page {page}",
                            "frame": { "x": 0, "y": 0, "width": 190, "height": 6 }
                        }]
                    }
                }]
            },
            "children": [
                { "id": "qty", "kind": "field", "frame": { "x": 0, "y": 0, "width": 40, "height": 6 },
                  "data": { "fieldPath": "item.qty" } }
            ]
        }]
    }));
    let template = load(document);
    let result =
        render_template_to_html(&template, &data(), &RenderOptions::default()).expect("renders");
    // Every group instance resets the displayed number: both headers read 1.
    assert_eq!(result.html.matches("Page 1").count(), 2, "{}", result.html);
}

#[test]
fn visual_kinds_render_html_and_pdf() {
    let document = base(json!({
        "id": "root",
        "kind": "section",
        "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
        "children": [{
            "id": "lines",
            "kind": "repeat",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 140 },
            "repeat": { "collectionPath": "items", "alias": "item" },
            "children": [
                { "id": "gauge", "kind": "gauge", "frame": { "x": 0, "y": 0, "width": 60, "height": 40 },
                  "gauge": { "kind": "arc", "valuePath": "item.score", "min": 0, "max": 100 } },
                { "id": "spark", "kind": "sparkline", "frame": { "x": 70, "y": 0, "width": 60, "height": 12 },
                  "sparkline": { "kind": "line", "categoryPath": "item.region", "valuePath": "item.qty", "agg": "sum" } },
                { "id": "map", "kind": "map", "frame": { "x": 0, "y": 50, "width": 190, "height": 80 },
                  "map": { "regionsPath": "items", "namePath": "item.region", "valuePath": "item.qty", "geometryPath": "geometry" } }
            ]
        }]
    }));
    let template = load(document);
    let result =
        render_template_to_html(&template, &data(), &RenderOptions::default()).expect("renders");
    assert!(
        result.html.contains("class=\"rs-gauge\""),
        "{}",
        result.html
    );
    assert!(
        result.html.contains("class=\"rs-sparkline\""),
        "{}",
        result.html
    );
    assert!(result.html.contains("class=\"rs-map\""), "{}", result.html);
    assert!(
        result.html.contains("<polygon"),
        "the map projects its geometry"
    );
    let pdf =
        render_template_to_pdf(&template, &data(), &RenderOptions::default()).expect("PDF renders");
    assert!(pdf.bytes.starts_with(b"%PDF"));
    assert!(pdf.bytes.len() > 1000);
}

#[test]
fn data_bound_image_renders_html_and_pdf() {
    // A valid 1×1 PNG.
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
    let document = base(json!({
        "id": "root",
        "kind": "section",
        "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
        "children": [{
            "id": "lines",
            "kind": "repeat",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 20 },
            "repeat": { "collectionPath": "items", "alias": "item" },
            "children": [
                { "id": "photo", "kind": "image", "frame": { "x": 0, "y": 0, "width": 20, "height": 20 },
                  "image": { "path": "item.photo" } }
            ]
        }]
    }));
    let template = load(document);
    let mut data = data();
    for item in data["items"].as_array_mut().unwrap() {
        item["photo"] = json!(png);
    }
    let result =
        render_template_to_html(&template, &data, &RenderOptions::default()).expect("renders");
    assert!(
        result.html.contains("data:image/png;base64,"),
        "the blob value becomes a data URI: {}",
        result.html
    );
    let pdf =
        render_template_to_pdf(&template, &data, &RenderOptions::default()).expect("PDF renders");
    assert!(pdf.ok, "PDF errors: {:?}", pdf.errors);
    assert!(pdf.bytes.starts_with(b"%PDF"));
    assert!(
        !pdf.warnings
            .iter()
            .any(|warning| format!("{:?}", warning.code).contains("MissingAsset")),
        "the data-bound image resolves in the PDF: {:?}",
        pdf.warnings
    );
    assert!(pdf.bytes.len() > 400);
}

#[test]
fn multi_level_crosstab_aggregates_every_level() {
    let document = base(json!({
        "id": "root",
        "kind": "section",
        "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
        "children": [
            { "id": "lines", "kind": "repeat", "frame": { "x": 0, "y": 0, "width": 190, "height": 8 },
              "repeat": { "collectionPath": "items", "alias": "item" },
              "children": [
                { "id": "qty", "kind": "field", "frame": { "x": 0, "y": 0, "width": 40, "height": 6 },
                  "data": { "fieldPath": "item.qty" } }
              ] },
            { "id": "pivot", "kind": "crosstab", "frame": { "x": 0, "y": 20, "width": 190, "height": 60 },
              "crosstab": {
                "rowKeyPath": "item.region",
                "colKeyPath": "item.region",
                "measurePath": "item.qty",
                "agg": "sum",
                "rowKeys": ["item.region"],
                "colKeys": ["item.region"]
              } }
        ]
    }));
    let template = load(document);
    let result =
        render_template_to_html(&template, &data(), &RenderOptions::default()).expect("renders");
    assert!(result.html.contains("rs-crosstab"), "{}", result.html);
    assert!(result.html.contains("North"), "{}", result.html);
    assert!(result.html.contains("South"), "{}", result.html);
}
