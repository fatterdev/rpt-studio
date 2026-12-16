//! D018 / CE3 exporter acceptance: the gauge/sparkline/map leaves compile to
//! engine calls (never in-template geometry) and the group pagination options
//! ride the target's group wrapper.

use rpt_core::v2;
use rpt_export_core::{ExportOptions, export_v2};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn fixture() -> Value {
    json!({
        "$schema": v2::SCHEMA_URL,
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "CE3 exports" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "dataSources": [],
        "fields": [
            { "path": "item.region", "type": "string" },
            { "path": "item.qty", "type": "number" },
            { "path": "item.score", "type": "number" }
        ],
        "document": {
            "id": "root",
            "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
            "children": [
                {
                    "id": "lines",
                    "kind": "repeat",
                    "frame": { "x": 0, "y": 0, "width": 190, "height": 40 },
                    "repeat": {
                        "collectionPath": "items",
                        "alias": "item",
                        "groups": [{
                            "id": "byRegion",
                            "keyPath": "item.region",
                            "startNewPage": true,
                            "keepTogether": true,
                            "visibleGroupsPerPage": 2,
                            "union": "onEveryPage",
                            "header": {
                                "id": "group-header",
                                "kind": "section",
                                "frame": { "x": 0, "y": 0, "width": 190, "height": 6 }
                            }
                        }]
                    },
                    "children": [
                        { "id": "qty", "kind": "field", "frame": { "x": 0, "y": 0, "width": 40, "height": 6 },
                          "data": { "fieldPath": "item.qty" } }
                    ]
                },
                { "id": "gauge", "kind": "gauge", "frame": { "x": 0, "y": 50, "width": 60, "height": 40 },
                  "gauge": { "kind": "arc", "valuePath": "item.score", "min": 0, "max": 100 } },
                { "id": "spark", "kind": "sparkline", "frame": { "x": 70, "y": 50, "width": 60, "height": 12 },
                  "sparkline": { "kind": "line", "categoryPath": "item.region", "valuePath": "item.qty", "agg": "sum" } },
                { "id": "map", "kind": "map", "frame": { "x": 0, "y": 100, "width": 190, "height": 80 },
                  "map": { "regionsPath": "items", "namePath": "item.region", "valuePath": "item.qty", "geometryPath": "geometry" } }
            ]
        },
        "variables": [],
        "totals": [],
        "losses": [],
        "decisions": []
    })
}

fn files(exporter: &str) -> Vec<(String, String)> {
    let loaded = v2::from_json_value(fixture()).expect("fixture reads");
    export_v2(
        &loaded.ir,
        &BTreeMap::new(),
        exporter,
        &ExportOptions::default(),
    )
    .expect("exports")
    .into_iter()
    .map(|file| (file.path, file.content))
    .collect()
}

fn all(files: &[(String, String)]) -> String {
    files
        .iter()
        .map(|(_, content)| content.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn visual_kinds_compile_to_engine_calls() {
    let handlebars = all(&files("handlebars"));
    assert!(handlebars.contains("rs-gauge \"gauge\""), "{handlebars}");
    assert!(
        handlebars.contains("rs-sparkline \"spark\""),
        "{handlebars}"
    );
    assert!(handlebars.contains("rs-map \"map\""), "{handlebars}");

    let liquid = all(&files("liquid"));
    assert!(liquid.contains("gauges[\"gauge\"]"), "{liquid}");
    assert!(liquid.contains("sparklines[\"spark\"]"), "{liquid}");
    assert!(liquid.contains("maps[\"map\"]"), "{liquid}");

    let razor = all(&files("razor"));
    assert!(razor.contains("Model.Gauges[\"gauge\"]"), "{razor}");
    assert!(razor.contains("Model.Sparklines[\"spark\"]"), "{razor}");
    assert!(razor.contains("Model.Maps[\"map\"]"), "{razor}");

    let vue = all(&files("vue"));
    assert!(vue.contains("gauges['gauge']"), "{vue}");
    assert!(vue.contains("sparklines['spark']"), "{vue}");
    assert!(vue.contains("maps['map']"), "{vue}");
}

#[test]
fn group_options_ride_the_group_wrapper() {
    let handlebars = all(&files("handlebars"));
    assert!(
        handlebars.contains("rs-group-start \"byRegion\""),
        "{handlebars}"
    );
    // The static options are exported as data attributes on the band wrapper
    // (the host group walker applies them; startNewPage also emits the CSS
    // page-break rule).
    assert!(
        handlebars.contains("data-rs-group-options") || handlebars.contains("break-before"),
        "{handlebars}"
    );
}
