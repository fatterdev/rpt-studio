//! v2 runtime execution (D015 / WP16, docs/formats/rpts-v2.md §10–§12):
//! `"2"` documents execute their inline `data`/`repeat`/`condition`/`hideWhen`/
//! `totalId`/`image` fields through the same engine as the legacy path, the
//! hybrid asset model resolves embedded and external sources, inert roles stay
//! inert, and `gridRef` never becomes rendering geometry.

#![recursion_limit = "256"]

use std::collections::BTreeMap;

use rpt_runtime_core::{
    RuntimeTemplate, render_template_to_html, render_template_to_pdf, supported_format_versions,
};
use serde_json::{Value, json};

const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn png_bytes() -> Vec<u8> {
    // The fixture is a valid 1×1 PNG (magic bytes checked by the tests).
    let mut out = Vec::new();
    let mut input = PNG_BASE64.as_bytes();
    // Minimal local decoder: the fixture is standard padded base64.
    let mut buffer = 0u32;
    let mut bits = 0u32;
    while let [first, rest @ ..] = input {
        input = rest;
        let digit = match *first {
            b'A'..=b'Z' => *first - b'A',
            b'a'..=b'z' => *first - b'a' + 26,
            b'0'..=b'9' => *first - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        buffer = (buffer << 6) | u32::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    assert_eq!(&out[..8], b"\x89PNG\r\n\x1a\n");
    out
}

fn flow_v2() -> Value {
    json!({
        "$schema": "https://example.test/ir-schema-v2.json",
        "schemaVersion": "2",
        "layout": "flow",
        "meta": { "name": "V2 flow", "version": "1.0.0", "author": "test" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 20, "right": 15, "bottom": 20, "left": 15 },
            "runningHeader": "{{reportName}}",
            "showPageNumbers": true
        },
        "dataSources": [
            { "id": "crm", "kind": "sql", "query": "SELECT 1", "description": "inert" }
        ],
        "fields": [
            { "path": "customer.name", "type": "string", "label": "Customer", "sourceId": "crm" },
            { "path": "customer.vip", "type": "boolean" },
            { "path": "item.region", "type": "string" },
            { "path": "item.quarter", "type": "string" },
            { "path": "item.sku", "type": "string" },
            { "path": "item.qty", "type": "number", "format": { "kind": "number", "pattern": "#,##0" } }
        ],
        "document": {
            "id": "root",
            "kind": "section",
            "label": "Root",
            "notes": "agent guidance",
            "children": [
                { "id": "title", "kind": "text", "text": "Invoice" },
                { "id": "rich", "kind": "text", "runs": [
                    { "text": "Hello", "style": { "bold": true } },
                    { "text": "\n" },
                    { "text": "world" }
                ] },
                { "id": "name", "kind": "field", "data": { "fieldPath": "customer.name" } },
                { "id": "totalQty", "kind": "field", "totalId": "tQty" },
                { "id": "lines", "kind": "repeat", "repeat": {
                    "collectionPath": "items",
                    "alias": "item",
                    "filter": { "lang": "rhai", "source": "field(\"item.qty\") > 0" }
                }, "children": [
                    { "id": "sku", "kind": "field", "data": { "fieldPath": "item.sku" } },
                    { "id": "qty", "kind": "field", "data": { "fieldPath": "item.qty" } },
                    { "id": "gross", "kind": "field", "data": { "expr": {
                        "lang": "rhai",
                        "source": "field(\"item.qty\") * 2"
                    } } },
                    { "id": "cond", "kind": "conditional", "condition": {
                        "fieldPath": "item.qty", "operator": "truthy"
                    }, "children": [
                        { "id": "positive", "kind": "text", "text": "positive" }
                    ] },
                    { "id": "hidden", "kind": "text", "text": "hidden when qty > 1",
                      "hideWhen": { "lang": "rhai", "source": "field(\"item.qty\") > 1" } }
                ] },
                { "id": "grid", "kind": "table", "table": {
                    "columns": [30, 30],
                    "rows": [
                        { "cells": [
                            { "children": [{ "id": "cellText", "kind": "text", "text": "Cell" }] },
                            { "children": [
                                { "id": "cellField", "kind": "field", "data": { "fieldPath": "customer.name" } },
                                { "id": "cellImage", "kind": "image", "image": {
                                    "source": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
                                } }
                            ], "colSpan": 1, "styleHints": { "bold": true } }
                        ] }
                    ]
                } },
                { "id": "check", "kind": "checkbox", "checkbox": {},
                  "data": { "fieldPath": "customer.vip" } },
                { "id": "code", "kind": "barcode", "barcode": { "symbology": "code128" },
                  "data": { "fieldPath": "customer.name" } },
                { "id": "pivot", "kind": "crosstab", "crosstab": {
                    "rowKeyPath": "item.region", "colKeyPath": "item.quarter",
                    "measurePath": "item.qty", "agg": "sum"
                } },
                { "id": "chart", "kind": "chart", "chart": {
                    "kind": "bar", "categoryPath": "item.region",
                    "series": [{ "path": "item.qty", "agg": "sum" }]
                } },
                { "id": "logo", "kind": "image", "image": {
                    "source": "assets/logo.png", "fit": "contain"
                } },
                { "id": "seal", "kind": "image", "image": {
                    "source": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
                    "fit": "fill"
                } },
                { "id": "noData", "kind": "image" }
            ]
        },
        "totals": [
            { "id": "tQty", "kind": "sum", "fieldPath": "item.qty", "scope": "report" }
        ],
        "losses": [],
        "decisions": []
    })
}

fn flow_data() -> Value {
    json!({
        "customer": { "name": "Ada", "vip": true },
        "items": [
            { "region": "West", "quarter": "Q1", "sku": "A-1", "qty": 3 },
            { "region": "East", "quarter": "Q1", "sku": "B-2", "qty": 0 },
            { "region": "West", "quarter": "Q1", "sku": "C-3", "qty": 5 }
        ]
    })
}

fn load_flow() -> RuntimeTemplate {
    let mut assets = BTreeMap::new();
    assets.insert("assets/logo.png".to_string(), png_bytes());
    RuntimeTemplate::from_json_value(flow_v2(), &assets).expect("v2 flow validates")
}

#[test]
fn supported_format_versions_include_v2() {
    assert_eq!(supported_format_versions(), &["0", "1", "2"]);
}

#[test]
fn v2_flow_executes_inline_constructs() {
    let template = load_flow();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    let html = &out.html;

    // data (fieldPath + expr), repeat + filter, condition, hideWhen, totalId.
    assert!(html.contains(">Ada</span>"), "{html}");
    assert!(html.contains(">A-1</span>") && html.contains(">C-3</span>"));
    assert!(!html.contains(">B-2</span>"), "the filter drops qty 0");
    assert!(
        html.contains(">6</span>") && html.contains(">10</span>"),
        "expr gross"
    );
    assert!(
        html.contains(">8</span>"),
        "report total over selected rows"
    );
    assert_eq!(html.matches(">positive</p>").count(), 2);
    assert!(
        !html.contains("hidden when qty > 1"),
        "hideWhen truthy hides"
    );
    assert!(
        !html.contains("unresolved guard"),
        "hideWhen: null stays hidden"
    );

    // table, checkbox, barcode, crosstab, chart.
    assert!(html.contains("rs-table") && html.contains(">Cell</td>"));
    assert!(html.contains("rs-checkbox"));
    assert!(html.contains("rs-barcode") && html.contains("<svg"));
    assert!(html.contains("rs-crosstab") && html.contains("<td>Q1</td>"));
    assert!(html.contains("rs-chart") && html.contains("data-node-id=\"chart\""));

    // image: external map + embedded data URI + placement without a source.
    assert!(html.contains(&format!("src=\"data:image/png;base64,{PNG_BASE64}\"")));
    // PR5 closure: a data-less placement keeps its box (empty span), never an
    // `<img>` with a guessed or empty source.
    assert!(html.contains("class=\"rs-image rs-image--empty\" data-node-id=\"noData\""));
    assert!(!html.contains("<img class=\"rs-image\" data-node-id=\"noData\""));

    // The data-less image is a missing optional value.
    assert!(out.warnings.iter().any(|warning| warning.code
        == rpt_runtime_core::codes::VALUE_MISSING
        && warning.node_id == "noData"));
}

#[test]
fn v2_external_asset_map_resolves_and_missing_file_fails() {
    let template = load_flow();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(out.ok, "{:?}", out.errors);
    assert!(out.html.contains("src=\"data:image/png;base64,iVBORw0KGgo"));
    // Remove the external file: the declared source cannot resolve — a
    // structured error, never a guessed or empty image.
    let without = RuntimeTemplate::from_json_value(flow_v2(), &BTreeMap::new()).unwrap();
    let out = render_template_to_html(&without, &flow_data(), &Default::default()).unwrap();
    assert!(!out.ok);
    assert!(out.html.is_empty());
    assert!(
        out.errors
            .iter()
            .any(|error| error.code == rpt_runtime_core::codes::IMAGE_ASSET
                && error.node_id == "logo"),
        "{:?}",
        out.errors
    );
}

#[test]
fn v2_pdf_is_deterministic_and_explicit() {
    let template = load_flow();
    let data = flow_data();
    let first = render_template_to_pdf(&template, &data, &Default::default()).unwrap();
    let second = render_template_to_pdf(&template, &data, &Default::default()).unwrap();
    assert_eq!(first.bytes, second.bytes, "PDF is byte-deterministic");
    assert!(first.ok, "{:?}", first.errors);
    assert!(first.bytes.starts_with(b"%PDF-1.4"));
    // The data-less image is the only degradation; both surfaces report it.
    assert!(
        first
            .warnings
            .iter()
            .any(|warning| warning.code == rpt_runtime_core::codes::VALUE_MISSING)
    );
    assert!(
        render_template_to_html(&template, &data, &Default::default())
            .unwrap()
            .warnings
            .iter()
            .any(|warning| warning.code == rpt_runtime_core::codes::VALUE_MISSING)
    );
}

fn positioned_v2() -> Value {
    json!({
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "V2 positioned" },
        "pageSetup": {
            "size": { "width": 100, "height": 60 },
            "margins": { "top": 5, "right": 5, "bottom": 5, "left": 5 },
            "grid": { "columns": 12 }
        },
        "fields": [
            { "path": "item.region", "type": "string" },
            { "path": "item.sku", "type": "string" },
            { "path": "item.qty", "type": "number" }
        ],
        "document": {
            "id": "root",
            "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 90, "height": 50 },
            "children": [
                { "id": "pageHead", "kind": "section", "role": "pageHeader",
                  "frame": { "x": 0, "y": 0, "width": 90, "height": 8 },
                  "children": [{ "id": "headText", "kind": "text", "text": "Header",
                    "frame": { "x": 0, "y": 0, "width": 90, "height": 4 } }] },
                { "id": "pageFoot", "kind": "section", "role": "pageFooter",
                  "frame": { "x": 0, "y": 45, "width": 90, "height": 5 },
                  "children": [{ "id": "footText", "kind": "text", "text": "Footer",
                    "frame": { "x": 0, "y": 0, "width": 90, "height": 4 } }] },
                { "id": "lines", "kind": "repeat",
                  "frame": { "x": 0, "y": 0, "width": 90, "height": 10 },
                  "repeat": {
                    "collectionPath": "items", "alias": "item",
                    "groups": [
                        { "id": "byRegion", "keyPath": "item.region", "sortDir": "asc",
                          "repeatHeader": true,
                          "header": { "id": "groupHead", "kind": "section",
                            "frame": { "x": 0, "y": 0, "width": 90, "height": 4 },
                            "children": [{ "id": "groupHeadText", "kind": "text",
                              "text": "Region", "frame": { "x": 0, "y": 0, "width": 90, "height": 4 } }] },
                          "footer": { "id": "groupFoot", "kind": "section",
                            "frame": { "x": 0, "y": 0, "width": 90, "height": 4 },
                            "children": [
                              { "id": "groupFootText", "kind": "text", "text": "Group total",
                                "frame": { "x": 0, "y": 0, "width": 45, "height": 4 } },
                              { "id": "groupQty", "kind": "field", "totalId": "tGroupQty",
                                "frame": { "x": 45, "y": 0, "width": 45, "height": 4 } }
                            ] } }
                    ],
                    "filter": { "lang": "rhai", "source": "field(\"item.qty\") > 0" }
                  },
                  "children": [
                    { "id": "sku", "kind": "field", "data": { "fieldPath": "item.sku" },
                      "frame": { "x": 0, "y": 0, "width": 45, "height": 5 } },
                    { "id": "qty", "kind": "field", "data": { "fieldPath": "item.qty" },
                      "frame": { "x": 45, "y": 0, "width": 45, "height": 5 } }
                  ] },
                { "id": "detailBand", "kind": "section", "role": "detail",
                  "frame": { "x": 0, "y": 0, "width": 90, "height": 5 },
                  "behavior": { "overflow": "truncate", "anchor": "fixed" },
                  "children": [{ "id": "detailText", "kind": "text", "text": "inert detail",
                    "frame": { "x": 0, "y": 0, "width": 90, "height": 5 } }] },
                { "id": "gridText", "kind": "text", "text": "grid text",
                  "gridRef": { "col": 0, "span": 6 },
                  "frame": { "x": 0, "y": 0, "width": 45, "height": 5 } },
                { "id": "logo", "kind": "image", "image": { "source": "assets/logo.png" },
                  "frame": { "x": 0, "y": 0, "width": 20, "height": 10 } }
            ]
        },
        "totals": [
            { "id": "tGroupQty", "kind": "sum", "fieldPath": "item.qty",
              "scope": "group", "resetOn": "item.region" }
        ],
        "losses": [],
        "decisions": []
    })
}

fn positioned_data() -> Value {
    let items: Vec<Value> = (0..7)
        .map(|index| {
            json!({
                "region": if index < 4 { "West" } else { "East" },
                "sku": format!("S-{index}"),
                "qty": index + 1
            })
        })
        .collect();
    json!({ "items": items })
}

#[test]
fn v2_positioned_roles_groups_and_grid() {
    let mut assets = BTreeMap::new();
    assets.insert("assets/logo.png".to_string(), png_bytes());
    let template = RuntimeTemplate::from_json_value(positioned_v2(), &assets).unwrap();
    let out = render_template_to_html(&template, &positioned_data(), &Default::default()).unwrap();
    let pages = out.html.matches("class=\"rs-page\"").count();
    assert!(pages > 1, "the repeat spans pages: {pages}");

    // pageHeader/pageFooter are behavioral: stamped on every page.
    assert_eq!(out.html.matches(">Header</p>").count(), pages);
    assert_eq!(out.html.matches(">Footer</p>").count(), pages);
    // The inert `detail` role is not behavioral: rendered once in the body.
    assert_eq!(out.html.matches(">inert detail</p>").count(), 1);

    // Groups execute: header per group (reprinted on continuation pages),
    // group total per instance.
    assert!(out.html.matches(">Region</p>").count() >= 2);
    assert!(out.html.contains(">Group total</p>"));
    assert!(out.html.contains(">10</span>"), "West total 1+2+3+4");
    assert!(out.html.contains(">18</span>"), "East total 5+6+7");
    // gridRef is metadata: the frame (45 mm) is the rendering width.
    assert!(
        out.html.contains("width:45mm"),
        "frame stays the rendering truth"
    );
}

#[test]
fn v2_unknown_property_and_inert_role_warn_but_render() {
    let mut value = flow_v2();
    value["document"]["futureProperty"] = json!(true);
    // An unknown additive role is inert; the reader warns.
    let mut positioned = positioned_v2();
    positioned["document"]["children"][3]["role"] = json!("futureRole");
    positioned["document"]["children"][3]["behavior"] = json!({ "overflow": "clip" });
    let mut assets = BTreeMap::new();
    assets.insert("assets/logo.png".to_string(), png_bytes());
    let template = RuntimeTemplate::from_json_value(positioned, &assets).unwrap();
    let out = render_template_to_html(&template, &positioned_data(), &Default::default()).unwrap();
    assert!(out.ok, "{:?}", out.errors);
    assert!(out.warnings.iter().any(|warning| warning.code
        == rpt_runtime_core::codes::PROPERTY_UNKNOWN
        || warning.code == rpt_runtime_core::codes::ROLE_UNKNOWN));
    assert!(
        out.html.contains(">inert detail</p>"),
        "inert unknown role renders normally"
    );

    let mut assets = BTreeMap::new();
    assets.insert("assets/logo.png".to_string(), png_bytes());
    let template = RuntimeTemplate::from_json_value(value, &assets).unwrap();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(out.ok, "{:?}", out.errors);
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == rpt_runtime_core::codes::PROPERTY_UNKNOWN)
    );
}

#[test]
fn v2_unknown_expression_engine_fails_the_render() {
    let mut value = flow_v2();
    // `gross` is the third child of the repeat: its declared engine is unknown,
    // so the construct cannot execute.
    value["document"]["children"][4]["children"][2]["data"]["expr"]["lang"] = json!("javascript");
    let template = RuntimeTemplate::from_json_value(value, &BTreeMap::new()).unwrap();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(!out.ok);
    assert!(out.html.is_empty());
    assert!(
        out.errors
            .iter()
            .any(|error| error.code == rpt_runtime_core::codes::ENUM_UNSUPPORTED)
    );
}

#[test]
fn v2_unknown_barcode_symbology_fails_the_render() {
    let mut value = flow_v2();
    value["document"]["children"][7]["barcode"]["symbology"] = json!("datamatrix");
    let template = RuntimeTemplate::from_json_value(value, &BTreeMap::new()).unwrap();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|error| error.code == rpt_runtime_core::codes::ENUM_UNSUPPORTED)
    );
}

#[test]
fn v2_unknown_chart_kind_fails_the_render() {
    let mut value = flow_v2();
    value["document"]["children"][9]["chart"]["kind"] = json!("radar");
    let template = RuntimeTemplate::from_json_value(value, &BTreeMap::new()).unwrap();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|error| error.code == rpt_runtime_core::codes::ENUM_UNSUPPORTED)
    );
}

/// D018 / CE6: a source chart placement with no definition lowers to the
/// explicit empty chart - the render succeeds, draws the bare axes and carries
/// the `chart.empty` warning (a source fact, never a coverage row).
#[test]
fn v2_explicit_empty_chart_renders_bare_axes_with_the_source_warning() {
    let mut value = flow_v2();
    value["document"]["children"][9]["chart"] = json!({
        "kind": "bar",
        "categoryPath": "",
        "series": [],
        "empty": true
    });
    let mut assets = BTreeMap::new();
    assets.insert("assets/logo.png".to_string(), png_bytes());
    let template = RuntimeTemplate::from_json_value(value, &assets).unwrap();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(out.ok, "{:?}", out.errors);
    assert!(
        out.html.contains("class=\"rs-chart\""),
        "the empty chart renders its axes: {}",
        out.html
    );
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == rpt_runtime_core::codes::CHART_EMPTY),
        "{:?}",
        out.warnings
    );
    assert!(
        !out.errors
            .iter()
            .any(|error| error.code == rpt_runtime_core::codes::CHART_FAILED),
        "{:?}",
        out.errors
    );
}

#[test]
fn v2_unsupported_future_version_is_refused() {
    let mut value = flow_v2();
    value["schemaVersion"] = json!("3");
    let error = RuntimeTemplate::from_json_value(value, &BTreeMap::new()).unwrap_err();
    assert!(error.to_string().contains("unsupported schemaVersion"));
}

#[test]
fn legacy_ir_labelled_v2_does_not_render_through_v1_registries() {
    // A v1-shaped document that lies about its version must not slip through
    // the legacy entry point (the v2 path owns `"2"`).
    let raw = include_str!("../../../samples/blank/report.rpts");
    let mut ir: rpt_core::ProjectIr = serde_json::from_str(raw).unwrap();
    ir.schema_version = "2".to_string();
    let error = rpt_runtime_core::render_to_html(&ir, &json!({}), &Default::default()).unwrap_err();
    assert!(error.to_string().contains("unsupported schemaVersion"));
}

#[test]
fn v2_nested_relation_paths_and_parameters_execute() {
    // CE2 (D019): a repeat binds a declared source with a model; the relation
    // path `employees.Person.Office` resolves row-relative through the nested
    // object, and a parameter field (`?Title`, prompt/default) resolves from
    // the data root — the same contract the importers project.
    let template_json = json!({
        "$schema": "https://example.test/ir-schema-v2.json",
        "schemaVersion": "2",
        "layout": "flow",
        "meta": { "name": "Employees" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "dataSources": [{
            "id": "Employees",
            "kind": "dataset",
            "model": { "version": 1, "root": {
                "name": "Employees",
                "kind": "array",
                "item": { "name": "row", "kind": "object", "children": [
                    { "name": "Floor", "kind": "string" },
                    { "name": "Person", "kind": "object", "children": [
                        { "name": "Office", "kind": "string" }
                    ] }
                ] }
            } }
        }],
        "fields": [
            { "path": "employees.Floor", "type": "string",
              "sourceId": "Employees", "modelPath": "Employees.Floor" },
            { "path": "employees.Person.Office", "type": "string",
              "sourceId": "Employees", "modelPath": "Employees.Person.Office" },
            { "path": "?Title", "type": "string", "prompt": "Title", "default": "Q3" }
        ],
        "document": { "id": "root", "kind": "section", "children": [
            { "id": "title", "kind": "field", "data": { "fieldPath": "?Title" } },
            { "id": "rows", "kind": "repeat",
              "repeat": { "collectionPath": "Employees", "alias": "employees" },
              "children": [
                  { "id": "floor", "kind": "field",
                    "data": { "fieldPath": "employees.Floor" } },
                  { "id": "office", "kind": "field",
                    "data": { "fieldPath": "employees.Person.Office" } }
              ] }
        ] }
    });
    let data = json!({
        "?Title": "Q3",
        "Employees": [
            { "Floor": "3", "Person": { "Office": "Rome" } },
            { "Floor": "4", "Person": { "Office": "Milan" } }
        ]
    });
    let template = RuntimeTemplate::from_json_value(template_json, &BTreeMap::new())
        .expect("v2 model validates");
    let out = render_template_to_html(&template, &data, &Default::default()).unwrap();
    let html = &out.html;
    assert!(html.contains("Q3"), "{html}");
    assert!(html.contains("Rome"), "{html}");
    assert!(html.contains("Milan"), "{html}");
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn canonical_root_binding_uses_exact_model_path_for_formatting() {
    // D023: the engine is case-sensitive; a Crystal-style canonical root
    // binding equals fields[].modelPath while fields[].path stays alias-scoped.
    // Formatting must still find the format by exact modelPath equality.
    let ir = json!({
        "schemaVersion": "2",
        "layout": "flow",
        "meta": { "name": "Format root" },
        "pageSetup": { "size": "A4", "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 } },
        "dataSources": [{
            "id": "sp_Source",
            "kind": "sql",
            "model": {
                "version": 1,
                "root": { "name": "sp_Source", "kind": "array", "item": {
                    "name": "row", "kind": "object",
                    "children": [{ "name": "Amount", "kind": "number" }]
                } }
            }
        }],
        "fields": [{
            "path": "sp_source.Amount",
            "type": "number",
            "sourceId": "sp_Source",
            "modelPath": "sp_Source.Amount",
            "format": { "kind": "number", "pattern": "#,##0.00" }
        }],
        "document": {
            "id": "root", "kind": "section",
            "children": [{
                "id": "amount", "kind": "field",
                "data": { "fieldPath": "sp_Source.Amount" }
            }]
        },
        "totals": [], "losses": [], "decisions": []
    });
    let template = RuntimeTemplate::from_json_value(ir, &BTreeMap::new()).expect("valid v2");
    let out = render_template_to_html(
        &template,
        &json!({ "sp_Source": [{ "Amount": 1234.5 }] }),
        &Default::default(),
    )
    .expect("renders");
    assert!(out.ok, "{:?}", out.errors);
    assert!(out.html.contains("1,234.50"), "{}", out.html);
    // A case mismatch is not folded by the exact engine.
    let mismatch = RuntimeTemplate::from_json_value(
        json!({
            "schemaVersion": "2", "layout": "flow", "meta": { "name": "m" },
            "pageSetup": { "size": "A4", "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 } },
            "dataSources": [], "fields": [],
            "document": { "id": "root", "kind": "section", "children": [
                { "id": "f", "kind": "field", "data": { "fieldPath": "sp_Source.Amount" } }
            ] }, "totals": [], "losses": [], "decisions": []
        }),
        &BTreeMap::new(),
    );
    let template = mismatch.expect("valid v2");
    let out = render_template_to_html(
        &template,
        &json!({ "sp_source": [{ "amount": 1234.5 }] }),
        &Default::default(),
    )
    .expect("renders");
    assert!(
        !out.html.contains("1234.5") && !out.html.contains("1,234.50"),
        "{}",
        out.html
    );
}
