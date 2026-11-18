//! v2 runtime execution (D015 / WP16, docs/formats/rpts-v2.md §10–§12):
//! `"2"` documents execute their inline `data`/`repeat`/`condition`/`hideWhen`/
//! `totalId`/`image` fields through the same engine as the legacy path, the
//! hybrid asset model resolves embedded and external sources, inert roles stay
//! inert, and `gridRef` never becomes rendering geometry.

#![recursion_limit = "256"]

use std::collections::BTreeMap;

use rpt_runtime_core::{
    RuntimeTemplate, WarningCode, render_template_to_html, render_template_to_pdf,
    supported_format_versions,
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
                      "hideWhen": { "lang": "rhai", "source": "field(\"item.qty\") > 1" } },
                    { "id": "unresolved", "kind": "text", "text": "unresolved guard",
                      "hideWhen": null }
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

    // image: external map + embedded data URI + placement without data.
    assert!(html.contains(&format!("src=\"data:image/png;base64,{PNG_BASE64}\"")));
    assert!(html.contains("data-node-id=\"noData\""));

    // Honest warnings: the unresolved guard and the data-less image.
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == WarningCode::VisibilityFailed)
    );
    assert!(out
        .warnings
        .iter()
        .any(|warning| warning.code == WarningCode::MissingAsset && warning.node_id == "noData"));
}

#[test]
fn v2_external_asset_map_resolves_and_missing_file_degrades() {
    let template = load_flow();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(out.html.contains("src=\"data:image/png;base64,iVBORw0KGgo"));
    // Remove the external file: the node degrades, the render still succeeds.
    let without = RuntimeTemplate::from_json_value(flow_v2(), &BTreeMap::new()).unwrap();
    let out = render_template_to_html(&without, &flow_data(), &Default::default()).unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == WarningCode::MissingAsset && warning.node_id == "logo")
    );
    assert!(out.html.contains("data-node-id=\"logo\""));
    assert!(
        !out.html.contains("data-node-id=\"logo\" src="),
        "the missing external file renders the empty box, not a guessed image"
    );
}

#[test]
fn v2_pdf_is_deterministic_and_honest() {
    let template = load_flow();
    let data = flow_data();
    let first = render_template_to_pdf(&template, &data, &Default::default()).unwrap();
    let second = render_template_to_pdf(&template, &data, &Default::default()).unwrap();
    assert_eq!(first.bytes, second.bytes, "PDF is byte-deterministic");
    assert!(first.bytes.starts_with(b"%PDF-1.4"));
    // The honesty signals ride both surfaces (the flow PDF layout has no
    // totals engine — a documented v1 limit, so the warning lists are not
    // asserted equal here; the v1/v2 parity gate compares them 1:1).
    for code in [WarningCode::VisibilityFailed, WarningCode::MissingAsset] {
        assert!(first.warnings.iter().any(|warning| warning.code == code));
        assert!(
            render_template_to_html(&template, &data, &Default::default())
                .unwrap()
                .warnings
                .iter()
                .any(|warning| warning.code == code)
        );
    }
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
fn v2_unknown_property_and_enum_warn_but_render() {
    let mut value = flow_v2();
    value["document"]["futureProperty"] = json!(true);
    value["document"]["children"][0]["hideWhen"] = json!({ "lang": "rhai", "source": "false" });
    // An unknown additive role is inert; the reader warns.
    let mut positioned = positioned_v2();
    positioned["document"]["children"][3]["role"] = json!("futureRole");
    positioned["document"]["children"][3]["behavior"] = json!({ "overflow": "clip" });
    let template = RuntimeTemplate::from_json_value(positioned, &BTreeMap::new()).unwrap();
    let out = render_template_to_html(&template, &positioned_data(), &Default::default()).unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == WarningCode::UnknownProperty
                || warning.code == WarningCode::UnsupportedValue)
    );
    assert!(
        out.html.contains(">inert detail</p>"),
        "inert unknown role renders normally"
    );

    let template = RuntimeTemplate::from_json_value(value, &BTreeMap::new()).unwrap();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == WarningCode::UnknownProperty)
    );
}

#[test]
fn v2_unknown_expression_engine_is_not_executed_as_rhai() {
    let mut value = flow_v2();
    // `gross` is the third child of the repeat: its script would succeed in
    // Rhai, but the declared engine is unknown — the field stays unbound.
    value["document"]["children"][4]["children"][2]["data"]["expr"]["lang"] = json!("javascript");
    let template = RuntimeTemplate::from_json_value(value, &BTreeMap::new()).unwrap();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == WarningCode::UnsupportedValue)
    );
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == WarningCode::UnboundField && warning.node_id == "gross")
    );
    assert!(!out.html.contains(">6</span>"));
}

#[test]
fn v2_unknown_barcode_symbology_renders_the_honest_placeholder() {
    let mut value = flow_v2();
    value["document"]["children"][7]["barcode"]["symbology"] = json!("datamatrix");
    let template = RuntimeTemplate::from_json_value(value, &BTreeMap::new()).unwrap();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == WarningCode::UnsupportedValue)
    );
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == WarningCode::BarcodeFailed && warning.node_id == "code")
    );
}

#[test]
fn v2_unknown_chart_kind_degrades_to_the_placeholder() {
    let mut value = flow_v2();
    value["document"]["children"][9]["chart"]["kind"] = json!("radar");
    let template = RuntimeTemplate::from_json_value(value, &BTreeMap::new()).unwrap();
    let out = render_template_to_html(&template, &flow_data(), &Default::default()).unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|warning| warning.code == WarningCode::UnsupportedValue)
    );
    assert!(out.html.contains("data-node-id=\"chart\""));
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
