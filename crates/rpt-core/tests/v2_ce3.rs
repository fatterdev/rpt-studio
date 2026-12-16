#![recursion_limit = "512"]

//! D018 / CE3 acceptance: first-class variables, group pagination options and
//! the gauge/sparkline/map kinds are part of the v2 model, validate and
//! round-trip; the closed sets reject out-of-shape payloads.

use rpt_core::v2;
use serde_json::{Value, json};

fn ce3_document() -> Value {
    json!({
        "$schema": v2::SCHEMA_URL,
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "CE3" },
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
        "variables": [
            {
                "id": "net-total",
                "name": "NetTotal",
                "expr": { "lang": "rhai", "source": "field(\"item.qty\") * 2" },
                "scope": "report",
                "initial": 0
            },
            {
                "id": "region-total",
                "name": "RegionTotal",
                "expr": { "lang": "rhai", "source": "variable(\"net-total\") + 1" },
                "scope": "group",
                "resetOn": "item.region"
            },
            {
                "id": "row-total",
                "name": "RowTotal",
                "expr": { "lang": "rhai", "source": "field(\"item.qty\")" },
                "scope": "row",
                "resetOn": "item"
            }
        ],
        "document": {
            "id": "root",
            "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
            "children": [
                {
                    "id": "lines",
                    "kind": "repeat",
                    "frame": { "x": 0, "y": 0, "width": 190, "height": 8 },
                    "repeat": {
                        "collectionPath": "items",
                        "alias": "item",
                        "groups": [{
                            "id": "byRegion",
                            "keyPath": "item.region",
                            "sortDir": "asc",
                            "repeatHeader": true,
                            "keepTogether": true,
                            "visibleGroupsPerPage": 2,
                            "startNewPage": true,
                            "union": "onEveryPage",
                            "minHeightToStartNewPage": 20,
                            "resetPageNumber": true,
                            "header": {
                                "id": "group-header",
                                "kind": "section",
                                "frame": { "x": 0, "y": 0, "width": 190, "height": 6 }
                            },
                            "footer": {
                                "id": "group-footer",
                                "kind": "section",
                                "frame": { "x": 0, "y": 0, "width": 190, "height": 6 }
                            }
                        }]
                    },
                    "children": [
                        { "id": "qty", "kind": "field", "frame": { "x": 0, "y": 0, "width": 40, "height": 6 }, "data": { "fieldPath": "item.qty" } }
                    ]
                },
                {
                    "id": "gauge",
                    "kind": "gauge",
                    "frame": { "x": 0, "y": 40, "width": 60, "height": 40 },
                    "gauge": {
                        "kind": "arc",
                        "valuePath": "item.score",
                        "min": 0,
                        "max": 100,
                        "bands": [
                            { "from": 0, "to": 50, "color": "#c00000" },
                            { "from": 50, "to": 100, "color": "#00a000" }
                        ],
                        "label": "Score"
                    }
                },
                {
                    "id": "spark",
                    "kind": "sparkline",
                    "frame": { "x": 70, "y": 40, "width": 60, "height": 12 },
                    "sparkline": {
                        "kind": "line",
                        "categoryPath": "item.region",
                        "valuePath": "item.qty",
                        "agg": "sum",
                        "markers": true
                    }
                },
                {
                    "id": "map",
                    "kind": "map",
                    "frame": { "x": 0, "y": 90, "width": 190, "height": 80 },
                    "map": {
                        "regionsPath": "items",
                        "namePath": "item.region",
                        "valuePath": "item.qty",
                        "geometryPath": "geometry",
                        "palette": ["#dbe5f1", "#1f497d"],
                        "legend": true
                    }
                }
            ]
        },
        "totals": [],
        "losses": [],
        "decisions": []
    })
}

#[test]
fn variables_group_options_and_visual_kinds_round_trip() {
    let loaded = v2::from_json_value(ce3_document()).expect("the CE3 document reads");
    loaded.ir.validate().expect("the CE3 document validates");
    assert_eq!(loaded.ir.variables.len(), 3);
    assert_eq!(loaded.ir.variables[0].scope, v2::VariableScope::Report);
    assert_eq!(
        loaded.ir.variables[1].reset_on.as_deref(),
        Some("item.region")
    );

    let group = loaded.ir.document.children.as_ref().unwrap()[0]
        .repeat
        .as_ref()
        .unwrap()
        .groups[0]
        .clone();
    assert_eq!(group.keep_together, Some(true));
    assert_eq!(group.visible_groups_per_page, Some(2));
    assert_eq!(group.start_new_page, Some(true));
    assert_eq!(group.union, Some(v2::GroupUnion::OnEveryPage));
    assert_eq!(group.reset_page_number, Some(true));

    let written = serde_json::to_value(&loaded.ir).expect("serializes");
    let reread = v2::from_json_value(written).expect("the written document reads");
    reread
        .ir
        .validate()
        .expect("the written document validates");
    assert_eq!(reread.ir.variables, loaded.ir.variables);
}

#[test]
fn variables_validate_scope_and_reset_on() {
    let mut document = ce3_document();
    document["variables"][0]["resetOn"] = json!("item.region");
    assert!(
        v2::from_json_value(document).is_err(),
        "a report-scope variable must not carry resetOn"
    );

    let mut document = ce3_document();
    document["variables"][1]["resetOn"] = json!("no.such.key");
    assert!(
        v2::from_json_value(document).is_err(),
        "a group-scope variable must name a groups[].keyPath"
    );

    let mut document = ce3_document();
    document["variables"][2]["resetOn"] = json!("nope");
    assert!(
        v2::from_json_value(document).is_err(),
        "a row-scope variable must name a repeat alias"
    );
}

#[test]
fn visual_kinds_validate_their_closed_shape() {
    let mut document = ce3_document();
    document["document"]["children"][1]["gauge"]["min"] = json!(100);
    document["document"]["children"][1]["gauge"]["max"] = json!(0);
    assert!(
        v2::from_json_value(document).is_err(),
        "min must be smaller than max"
    );

    let mut document = ce3_document();
    document["document"]["children"][1]["gauge"]["bands"][0]["to"] = json!(200);
    assert!(
        v2::from_json_value(document).is_err(),
        "a band must stay inside the scale"
    );

    let mut document = ce3_document();
    document["document"]["children"][2]["sparkline"]["agg"] = json!("runningValue");
    assert!(
        v2::from_json_value(document).is_err(),
        "running aggregates never finalize a sparkline point"
    );

    let mut document = ce3_document();
    document["document"]["children"][3]["map"]["geometryPath"] = json!("");
    assert!(
        v2::from_json_value(document).is_err(),
        "map paths must not be empty"
    );
}

#[test]
fn crosstab_levels_must_start_with_the_single_key() {
    let mut document = ce3_document();
    let node = json!({
        "id": "pivot",
        "kind": "crosstab",
        "frame": { "x": 0, "y": 0, "width": 190, "height": 40 },
        "crosstab": {
            "rowKeyPath": "item.region",
            "colKeyPath": "item.region",
            "measurePath": "item.qty",
            "agg": "sum",
            "rowKeys": ["item.qty", "item.region"],
            "colKeys": ["item.region"]
        }
    });
    document["document"]["children"] = json!([node]);
    assert!(
        v2::from_json_value(document).is_err(),
        "rowKeys[0] must equal rowKeyPath"
    );
}
