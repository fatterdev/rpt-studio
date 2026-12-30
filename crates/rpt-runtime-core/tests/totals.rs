// WP4 goldens (EXECUTIVE-PLAN §5): the totals engine executes the same
// semantics in every backend — flow HTML, positioned HTML and PDF. The goldens
// pinned here (docs/FORMAT.md §Totals):
// - report-scope final kinds display the completed bucket (grand total);
// - running kinds display the accumulator as of the current row;
// - an empty bucket is not invented data (sum/count are 0, avg/min have no
//   value  empty value + warning);
// - page scope is evaluated by the positioned runtime only (flow renders the
//   placeholder + warning);
// - the same value lands in the PDF.
use rpt_core::{
    Binding, CustomSize, Field, FieldType, Frame, Layout, Margins, Meta, Mm, MmSigned, Node,
    NodeId, NodeKind, PageSetup, PageSize, ProjectIr, Repeat, TotalDef, TotalKind, TotalScope,
};
use rpt_runtime_core::{RenderOptions, render_to_html, render_to_pdf};
use serde_json::json;

fn frame(x: f64, y: f64, w: f64, h: f64) -> Frame {
    Frame {
        x: MmSigned::from_f64(x).unwrap(),
        y: MmSigned::from_f64(y).unwrap(),
        width: Mm::from_f64(w).unwrap(),
        height: Mm::from_f64(h).unwrap(),
    }
}

fn node(id: &str, kind: NodeKind) -> Node {
    Node {
        id: NodeId::new(id).unwrap(),
        kind,
        text: (kind == NodeKind::Text).then(|| "Report".to_string()),
        children: None,
        runs: None,
        asset_id: None,
        table: None,
        style_hints: None,
        frame: None,
        role: None,
        checkbox: None,
        barcode: None,
        crosstab: None,
        chart: None,
    }
}

fn framed(n: Node, f: Frame) -> Node {
    n.framed(f)
}

fn page_setup() -> PageSetup {
    PageSetup {
        size: PageSize::Custom(CustomSize {
            width: Mm::from_f64(90.0).unwrap(),
            height: Mm::from_f64(60.0).unwrap(),
        }),
        margins: Margins {
            top: Mm::from_f64(5.0).unwrap(),
            right: Mm::from_f64(5.0).unwrap(),
            bottom: Mm::from_f64(5.0).unwrap(),
            left: Mm::from_f64(5.0).unwrap(),
        },
        columns: None,
        running_header: None,
        running_footer: None,
        show_page_numbers: None,
    }
}

fn positioned_ir() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: "1".to_string(),
        meta: Meta {
            importer: None,
            name: "Totals".to_string(),
            description: None,
        },
        page_setup: page_setup(),
        layout: Layout::Positioned,
        fields: vec![
            Field {
                path: "orderlines.qty".to_string(),
                kind: FieldType::Number,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
            Field {
                path: "orderlines.label".to_string(),
                kind: FieldType::String,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
        ],
        document: node("root", NodeKind::Section).framed(frame(0.0, 0.0, 80.0, 50.0)),
        bindings: Vec::new(),
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    };
    ir.layout = Layout::Positioned;
    ir.schema_version = "1".to_string();
    let repeat = Node {
        children: Some(vec![
            framed(node("rowQty", NodeKind::Field), frame(0.0, 0.0, 30.0, 5.0)),
            framed(node("grand", NodeKind::Field), frame(40.0, 0.0, 30.0, 5.0)),
        ]),
        ..node("lines", NodeKind::Repeat)
    }
    .framed(frame(0.0, 0.0, 80.0, 5.0));
    ir.document.children = Some(vec![
        framed(node("title", NodeKind::Text), frame(0.0, 0.0, 80.0, 5.0)),
        repeat,
    ]);
    ir.bindings.push(Binding {
        node_id: NodeId::new("rowQty").unwrap(),
        field_path: "orderlines.qty".to_string(),
        expr: None,
    });
    ir.repeats.push(Repeat {
        node_id: NodeId::new("lines").unwrap(),
        collection_path: "orderlines".to_string(),
        alias: "orderlines".to_string(),
        groups: Vec::new(),
        filter: None,
    });
    ir
}

fn data() -> serde_json::Value {
    json!({
        "orderlines": [
            { "label": "a", "qty": 4 },
            { "label": "b", "qty": 12 }
        ]
    })
}

fn add_total(
    ir: &mut ProjectIr,
    id: &str,
    node: &str,
    kind: TotalKind,
    field: &str,
    scope: TotalScope,
) {
    ir.totals.push(TotalDef {
        id: id.to_string(),
        node_ids: vec![NodeId::new(node).unwrap()],
        kind,
        field_path: field.to_string(),
        scope,
        reset_on: None,
    });
}

fn add_display(ir: &mut ProjectIr, id: &str, x: f64, y: f64) {
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(framed(node(id, NodeKind::Field), frame(x, y, 30.0, 5.0)));
}

#[test]
fn report_scope_sum_displays_the_grand_total_everywhere() {
    let mut ir = positioned_ir();
    add_display(&mut ir, "reportTotal", 40.0, 20.0);
    add_display(&mut ir, "avgTotal", 40.0, 30.0);
    // `grand` sits INSIDE the repeat row and still shows the completed bucket;
    // `reportTotal` sits in the body: same value.
    add_total(
        &mut ir,
        "tSum",
        "grand",
        TotalKind::Sum,
        "orderlines.qty",
        TotalScope::Report,
    );
    add_total(
        &mut ir,
        "tSum2",
        "reportTotal",
        TotalKind::Sum,
        "orderlines.qty",
        TotalScope::Report,
    );
    add_total(
        &mut ir,
        "tAvg",
        "avgTotal",
        TotalKind::Avg,
        "orderlines.qty",
        TotalScope::Report,
    );
    ir.validate().unwrap();
    let html = render_to_html(&ir, &data(), &RenderOptions::default())
        .expect("renders")
        .html;
    // 4 + 12 = 16, shown on both display nodes; avg = 8.
    assert!(html.contains(">16</span>"), "{html}");
    assert!(html.contains(">8</span>"), "{html}");
    let pdf = render_to_pdf(&ir, &data(), &RenderOptions::default()).expect("pdf");
    assert!(pdf.ok, "{:?}", pdf.errors);
    assert!(pdf.bytes.starts_with(b"%PDF"));
    // The totals resolve cleanly; no field warnings remain in the fixture.
    assert!(pdf.warnings.is_empty(), "{:?}", pdf.warnings);
}

#[test]
fn running_kinds_show_the_accumulator_per_row() {
    let mut ir = positioned_ir();
    // rowQty becomes the rowNumber display: drop its binding (one data source
    // per node).
    ir.bindings.clear();
    add_total(
        &mut ir,
        "tRunning",
        "grand",
        TotalKind::RunningValue,
        "orderlines.qty",
        TotalScope::Report,
    );
    add_total(
        &mut ir,
        "tRows",
        "rowQty",
        TotalKind::RowNumber,
        "",
        TotalScope::Report,
    );
    ir.validate().unwrap();
    let html = render_to_html(&ir, &data(), &RenderOptions::default())
        .expect("renders")
        .html;
    // Inside the rows: 4 then 16; the row number runs 1, 2.
    let row_open = html.matches("rs-repeat").count();
    assert!(row_open >= 2, "{html}");
    assert!(html.contains(">4</span>"), "{html}");
    assert!(html.contains(">16</span>"), "{html}");
    assert!(html.contains(">1</span>"), "{html}");
    assert!(html.contains(">2</span>"), "{html}");
}

#[test]
fn empty_buckets_are_not_invented() {
    let mut ir = positioned_ir();
    add_display(&mut ir, "emptySum", 40.0, 40.0);
    add_display(&mut ir, "emptyAvg", 0.0, 40.0);
    // Both totals aggregate a collection absent from the data.
    add_total(
        &mut ir,
        "tSum",
        "emptySum",
        TotalKind::Sum,
        "nothing.qty",
        TotalScope::Report,
    );
    add_total(
        &mut ir,
        "tAvg",
        "emptyAvg",
        TotalKind::Avg,
        "nothing.qty",
        TotalScope::Report,
    );
    ir.validate().unwrap();
    let out = render_to_html(&ir, &data(), &RenderOptions::default()).expect("renders");
    // Sum over no rows = 0 (determined); avg over no rows = no value → error.
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::TOTAL_FAILED
                && w.message.contains("no value"))
    );
}

#[test]
fn page_scope_is_the_positioned_runtimes_job() {
    let mut ir = positioned_ir();
    add_display(&mut ir, "reportTotal", 40.0, 20.0);
    add_total(
        &mut ir,
        "tGrand",
        "grand",
        TotalKind::Sum,
        "orderlines.qty",
        TotalScope::Report,
    );
    add_total(
        &mut ir,
        "tPage",
        "reportTotal",
        TotalKind::Sum,
        "orderlines.qty",
        TotalScope::Page,
    );
    ir.validate().unwrap();
    // Positioned: the bucket for page 1 is the whole body = 16.
    let html = render_to_html(&ir, &data(), &RenderOptions::default()).expect("renders");
    assert!(html.ok, "{:?}", html.errors);
    let html = html.html;
    assert!(html.contains(">16</span>"), "{html}");
    // Flow: no pagination  empty value + warning.
    ir.layout = Layout::Flow;
    ir.schema_version = "0".to_string();
    for child in ir.document.children.as_mut().unwrap() {
        child.frame = None;
    }
    let out = render_to_html(&ir, &data(), &RenderOptions::default()).expect("renders");
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::TOTAL_FAILED
                && w.message.contains("only the positioned runtime paginates"))
    );
}

#[test]
fn unknown_kinds_and_group_scope_degrade_to_the_documented_fallback() {
    let mut ir = positioned_ir();
    add_display(&mut ir, "reportTotal", 40.0, 20.0);
    add_display(&mut ir, "avgTotal", 40.0, 30.0);
    add_total(
        &mut ir,
        "tMedian",
        "reportTotal",
        TotalKind::Other("median".into()),
        "orderlines.qty",
        TotalScope::Report,
    );
    add_total(
        &mut ir,
        "tGroup",
        "avgTotal",
        TotalKind::Sum,
        "orderlines.qty",
        TotalScope::Group,
    );
    ir.totals[1].reset_on = Some("orderlines.label".to_string());
    ir.validate().unwrap();
    let out = render_to_html(&ir, &data(), &RenderOptions::default()).expect("renders");
    assert!(!out.ok);
    assert_eq!(
        out.errors
            .iter()
            .filter(|w| w.code == rpt_runtime_core::codes::TOTAL_FAILED)
            .count(),
        2,
        "{:?}",
        out.errors
    );
}

#[test]
fn case_mismatched_repeat_alias_heads_do_not_guess_an_aggregation_source() {
    use rpt_runtime_core::compute_totals;
    let mut ir = positioned_ir();
    ir.repeats[0].alias = "line".to_string();
    ir.document.children.as_mut().unwrap().push(framed(
        node("otherLines", NodeKind::Repeat),
        frame(0.0, 45.0, 30.0, 5.0),
    ));
    ir.repeats.push(Repeat {
        node_id: NodeId::new("otherLines").unwrap(),
        collection_path: "other".to_string(),
        alias: "LINE".to_string(),
        groups: Vec::new(),
        filter: None,
    });
    add_display(&mut ir, "ambigTotal", 40.0, 20.0);
    add_total(
        &mut ir,
        "tAmbig",
        "ambigTotal",
        TotalKind::Sum,
        "Line.qty",
        TotalScope::Report,
    );
    ir.validate().unwrap();
    let data = json!({
        "orderlines": [{ "label": "a", "qty": 4 }, { "label": "b", "qty": 12 }],
        "other": [{ "label": "c", "qty": 100 }]
    });
    // `Line` matches neither `line` nor `LINE` exactly: no guessed source,
    // and the case-mismatched row key resolves to no value — the sum is 0.
    let out = compute_totals(&ir, &data);
    assert_eq!(out.values.get("tAmbig").and_then(|v| v.as_f64()), Some(0.0));

    // Exact heads resolve their own repeat.
    ir.totals[0].field_path = "line.qty".to_string();
    let out = compute_totals(&ir, &data);
    assert_eq!(
        out.values.get("tAmbig").and_then(|v| v.as_f64()),
        Some(16.0)
    );
    ir.totals[0].field_path = "LINE.qty".to_string();
    let out = compute_totals(&ir, &data);
    assert_eq!(
        out.values.get("tAmbig").and_then(|v| v.as_f64()),
        Some(100.0)
    );
}

#[test]
fn totals_dotted_collection_path_resolves_nested_rows() {
    use rpt_runtime_core::compute_totals;
    let mut ir = positioned_ir();
    ir.repeats[0].collection_path = "invoice.orderlines".to_string();
    add_display(&mut ir, "reportTotal", 40.0, 20.0);
    add_total(
        &mut ir,
        "tSum",
        "reportTotal",
        TotalKind::Sum,
        "orderlines.qty",
        TotalScope::Report,
    );
    ir.validate().unwrap();
    let out = compute_totals(
        &ir,
        &json!({
            "invoice": {
                "orderlines": [{ "label": "a", "qty": 4 }, { "label": "b", "qty": 12 }]
            }
        }),
    );
    assert_eq!(out.values.get("tSum").and_then(|v| v.as_f64()), Some(16.0));
}

#[test]
fn compute_totals_exposes_report_scope_values_by_id() {
    use rpt_runtime_core::compute_totals;
    let mut ir = positioned_ir();
    add_display(&mut ir, "reportTotal", 40.0, 20.0);
    add_display(&mut ir, "avgTotal", 40.0, 30.0);
    add_display(&mut ir, "emptySum", 40.0, 40.0);
    add_total(
        &mut ir,
        "tSum",
        "reportTotal",
        TotalKind::Sum,
        "orderlines.qty",
        TotalScope::Report,
    );
    add_total(
        &mut ir,
        "tAvg",
        "avgTotal",
        TotalKind::Avg,
        "orderlines.qty",
        TotalScope::Report,
    );
    add_total(
        &mut ir,
        "tPage",
        "emptySum",
        TotalKind::Sum,
        "orderlines.qty",
        TotalScope::Page,
    );
    ir.validate().unwrap();
    let out = compute_totals(&ir, &data());
    assert_eq!(out.values.get("tSum").and_then(|v| v.as_f64()), Some(16.0));
    assert_eq!(out.values.get("tAvg").and_then(|v| v.as_f64()), Some(8.0));
    // Page scope needs the paginator: a warning, never a guessed value.
    assert!(!out.values.contains_key("tPage"));
    assert!(out.warnings.iter().any(
        |w| w.code == rpt_runtime_core::codes::TOTAL_UNRESOLVED && w.message.contains("tPage")
    ));
}
