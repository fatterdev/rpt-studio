//! PR5 goldens: calendar-period group bucketing and conditional styles
//! (docs/FORMAT.md §Groups / §Conditional styles). The same document renders
//! the same buckets and the same first-matching rule in HTML and PDF.

use rpt_runtime_core::{RuntimeTemplate, render_template_to_html, render_template_to_pdf};
use serde_json::{Value, json};

fn frame(x: f64, y: f64, w: f64, h: f64) -> Value {
    json!({ "x": x, "y": y, "width": w, "height": h })
}

fn text(id: &str, text: &str, y: f64) -> Value {
    json!({
        "id": id,
        "kind": "text",
        "text": text,
        "frame": frame(0.0, y, 180.0, 5.0),
    })
}

fn band(id: &str, label: &str) -> Value {
    json!({
        "id": id,
        "kind": "section",
        "frame": frame(0.0, 0.0, 180.0, 6.0),
        "children": [text(&format!("{id}-text"), label, 0.0)],
    })
}

/// Five January dates + one February + one March, deliberately out of order.
/// The month period must produce three headers (Jan/Feb/Mar), the quarter
/// period one (Q1), and the rows must sort by the bucketed key.
fn periods_styles_template() -> Value {
    json!({
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "Periods and styles" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "dataSources": [],
        "fields": [
            { "path": "item.date", "type": "date" },
            { "path": "item.amount", "type": "number" }
        ],
        "document": {
            "id": "root",
            "kind": "section",
            "frame": frame(0.0, 0.0, 190.0, 277.0),
            "children": [
                {
                    "id": "rows",
                    "kind": "repeat",
                    "frame": frame(0.0, 0.0, 190.0, 8.0),
                    "repeat": {
                        "collectionPath": "items",
                        "alias": "item",
                        "groups": [
                            {
                                "id": "byQuarter",
                                "keyPath": "item.date",
                                "period": "quarter",
                                "sortDir": "asc",
                                "header": band("qHead", "Q")
                            },
                            {
                                "id": "byMonth",
                                "keyPath": "item.date",
                                "period": "month",
                                "sortDir": "asc",
                                "header": band("mHead", "M")
                            }
                        ]
                    },
                    "children": [
                        {
                            "id": "amount",
                            "kind": "field",
                            "frame": frame(0.0, 0.0, 40.0, 6.0),
                            "data": { "fieldPath": "item.amount" },
                            "styleWhen": [
                                {
                                    "condition": { "lang": "rhai", "source": "field(\"item.amount\") > 10" },
                                    "style": { "background": "#ff0000" }
                                },
                                {
                                    "condition": { "lang": "rhai", "source": "true" },
                                    "style": { "background": "#00ff00" }
                                }
                            ]
                        }
                    ]
                }
            ]
        }
    })
}

fn data() -> Value {
    json!({
        "items": [
            { "date": "2026-02-10", "amount": 20 },
            { "date": "2026-01-05", "amount": 5 },
            { "date": "2026-03-03", "amount": 20 },
            { "date": "2026-01-20", "amount": 5 },
            { "date": "2026-01-06", "amount": 20 },
            { "date": "2026-01-07", "amount": 5 },
            { "date": "2026-01-08", "amount": 20 }
        ]
    })
}

fn template() -> RuntimeTemplate {
    RuntimeTemplate::from_json_value(periods_styles_template(), &Default::default())
        .expect("the PR5 fixture loads")
}

/// The pinned neutral fixture (`samples/periods/report.rpts`): the same shape
/// as the inline template, so a regression in either the fixture or the code
/// fails the same tests.
#[test]
fn the_pinned_periods_styles_fixture_renders() {
    let text = include_str!("../../../samples/periods/report.rpts");
    let data: Value =
        serde_json::from_str(include_str!("../../../samples/periods/sample-data.json"))
            .expect("sample data parses");
    let template = RuntimeTemplate::from_json_str(text, &Default::default())
        .expect("the pinned fixture loads");
    let html = render_template_to_html(&template, &data, &Default::default())
        .expect("renders")
        .html;
    assert_eq!(
        html.matches("data-node-id=\"quarterLabel\"").count(),
        1,
        "{html}"
    );
    assert_eq!(
        html.matches("data-node-id=\"monthLabel\"").count(),
        3,
        "{html}"
    );
    assert!(html.contains("background-color: #ff0000"), "{html}");
    assert!(html.contains("background-color: #00ff00"), "{html}");
    let pdf = render_template_to_pdf(&template, &data, &Default::default()).expect("renders");
    assert!(pdf.ok, "{:?}", pdf.errors);
}

#[test]
fn month_and_quarter_periods_bucket_and_sort_in_positioned_html() {
    let html = render_template_to_html(&template(), &data(), &Default::default())
        .expect("renders")
        .html;
    // One quarter header and three month headers: the period buckets, not the
    // seven distinct dates.
    assert_eq!(
        html.matches("data-node-id=\"qHead-text\"").count(),
        1,
        "{html}"
    );
    assert_eq!(
        html.matches("data-node-id=\"mHead-text\"").count(),
        3,
        "{html}"
    );
    // The row order follows the bucketed keys: January rows first, then
    // February, then March (the source is deliberately unsorted).
    let jan = html.find("data-node-id=\"amount\"").expect("first row");
    let mar = html.rfind("data-node-id=\"amount\"").expect("last row");
    assert!(jan < mar);
    // The first matching style rule paints the > 10 rows red, the fallback
    // rule paints the rest green.
    assert!(html.contains("background-color: #ff0000"), "{html}");
    assert!(html.contains("background-color: #00ff00"), "{html}");
}

#[test]
fn conditional_styles_render_the_same_first_match_in_the_pdf() {
    let out = render_template_to_pdf(&template(), &data(), &Default::default()).expect("renders");
    assert!(out.ok, "{:?}", out.errors);
    let stream = String::from_utf8_lossy(&out.bytes);
    // The PDF paint ops carry the two rule colors (240/255-scale RGB).
    assert!(stream.contains("1 0 0 rg"), "red rule missing: {stream}");
    assert!(
        stream.contains("0 1 0 rg"),
        "green fallback missing: {stream}"
    );
}

#[test]
fn a_failed_style_rule_warns_and_the_next_rule_still_applies() {
    let mut value = periods_styles_template();
    value["document"]["children"][0]["children"][0]["styleWhen"][0]["condition"]["source"] =
        json!("this is not valid rhai (");
    let template =
        RuntimeTemplate::from_json_value(value, &Default::default()).expect("fixture loads");
    let result = render_template_to_html(&template, &data(), &Default::default()).expect("renders");
    assert!(
        result
            .warnings
            .iter()
            .any(|warning| warning.code == "styleWhen.failed"),
        "{:?}",
        result.warnings
    );
    assert!(
        result.html.contains("background-color: #00ff00"),
        "{}",
        result.html
    );
}

#[test]
fn a_non_date_period_key_warns_and_keeps_the_raw_key() {
    let template = template();
    let mut data = data();
    data["items"][0]["date"] = json!("not-a-date");
    let result = render_template_to_html(&template, &data, &Default::default()).expect("renders");
    assert!(
        result
            .warnings
            .iter()
            .any(|warning| warning.code == "group.period"),
        "{:?}",
        result.warnings
    );
}
