//! Row filter goldens (D014 / WP11, docs/FORMAT.md §Filters): the repeat's
//! lowered record selection drops the rows where the script is not truthy —
//! in the positioned paginator (grouping sorts the selected rows), in the
//! flow HTML and in the PDF; the totals and the crosstab/chart walks read the
//! selected rows; a failed script drops its row with an additive warning.

use rpt_core::{
    Binding, CustomSize, Expr, Field, FieldType, Frame, Layout, Margins, Meta, Mm, MmSigned, Node,
    NodeId, NodeKind, PageSetup, PageSize, ProjectIr, Repeat, TotalDef, TotalKind, TotalScope,
};
use rpt_runtime_core::{RenderOptions, render_to_html, render_to_pdf};
use serde_json::{Value, json};

fn frame(x: f64, y: f64, w: f64, h: f64) -> Frame {
    Frame::new(
        MmSigned::from_f64(x).unwrap(),
        MmSigned::from_f64(y).unwrap(),
        Mm::from_f64(w).unwrap(),
        Mm::from_f64(h).unwrap(),
    )
}

fn node(id: &str, kind: NodeKind) -> Node {
    Node {
        id: NodeId::new(id).unwrap(),
        kind,
        text: None,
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

trait NodeEdit {
    fn with_children(self, children: Vec<Node>) -> Self;
}

impl NodeEdit for Node {
    fn with_children(mut self, children: Vec<Node>) -> Self {
        self.children = Some(children);
        self
    }
}

fn filter(source: &str) -> Expr {
    Expr {
        lang: "rhai".to_string(),
        source: source.to_string(),
    }
}

fn fields() -> Vec<Field> {
    vec![
        Field {
            path: "item.sku".to_string(),
            kind: FieldType::String,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        },
        Field {
            path: "item.qty".to_string(),
            kind: FieldType::Number,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        },
    ]
}

/// The data: three rows, the middle one below the selection threshold.
fn data() -> Value {
    json!({ "items": [
        { "sku": "a1", "qty": 2 },
        { "sku": "a0", "qty": 0 },
        { "sku": "a2", "qty": 5 },
    ]})
}

fn positioned_ir(filter: Option<Expr>) -> ProjectIr {
    let row = node("skuField", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0));
    let repeat_node = node("rows", NodeKind::Repeat)
        .framed(frame(0.0, 0.0, 90.0, 8.0))
        .with_children(vec![row]);
    ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            importer: None,
            name: "Filters".to_string(),
            description: None,
        },
        page_setup: PageSetup {
            size: PageSize::Custom(CustomSize {
                width: Mm::from_i64(100).unwrap(),
                height: Mm::from_i64(90).unwrap(),
            }),
            margins: Margins {
                top: Mm::from_i64(5).unwrap(),
                right: Mm::from_i64(5).unwrap(),
                bottom: Mm::from_i64(5).unwrap(),
                left: Mm::from_i64(5).unwrap(),
            },
            columns: None,
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
        },
        layout: Layout::Positioned,
        fields: fields(),
        document: node("root", NodeKind::Section)
            .framed(frame(0.0, 0.0, 90.0, 20.0))
            .with_children(vec![repeat_node]),
        bindings: vec![Binding {
            node_id: NodeId::new("skuField").unwrap(),
            field_path: "item.sku".to_string(),
            expr: None,
        }],
        repeats: vec![Repeat {
            node_id: NodeId::new("rows").unwrap(),
            collection_path: "items".to_string(),
            alias: "item".to_string(),
            groups: Vec::new(),
            filter,
        }],
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    }
}

fn flow_ir(filter: Option<Expr>) -> ProjectIr {
    let row = node("skuField", NodeKind::Field);
    let repeat_node = node("rows", NodeKind::Repeat).with_children(vec![row]);
    ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_FLOW.to_string(),
        meta: Meta {
            importer: None,
            name: "Filters".to_string(),
            description: None,
        },
        page_setup: PageSetup {
            size: PageSize::Custom(CustomSize {
                width: Mm::from_i64(100).unwrap(),
                height: Mm::from_i64(90).unwrap(),
            }),
            margins: Margins {
                top: Mm::from_i64(5).unwrap(),
                right: Mm::from_i64(5).unwrap(),
                bottom: Mm::from_i64(5).unwrap(),
                left: Mm::from_i64(5).unwrap(),
            },
            columns: None,
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
        },
        layout: Layout::Flow,
        fields: fields(),
        document: node("root", NodeKind::Section).with_children(vec![repeat_node]),
        bindings: vec![Binding {
            node_id: NodeId::new("skuField").unwrap(),
            field_path: "item.sku".to_string(),
            expr: None,
        }],
        repeats: vec![Repeat {
            node_id: NodeId::new("rows").unwrap(),
            collection_path: "items".to_string(),
            alias: "item".to_string(),
            groups: Vec::new(),
            filter,
        }],
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    }
}

#[test]
fn positioned_filter_drops_rows_in_html_and_pdf() {
    let ir = positioned_ir(Some(filter("field(\"item.qty\") > 1")));
    ir.validate().unwrap();
    let data = data();
    let html = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(html.html.contains(">a1<"));
    assert!(!html.html.contains(">a0<"), "{}", html.html);
    assert!(html.html.contains(">a2<"));
    let pdf = render_to_pdf(&ir, &data, &RenderOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&pdf.bytes).to_string();
    assert!(text.contains("(a1)"), "{text}");
    assert!(!text.contains("(a0)"), "{text}");
    assert!(text.contains("(a2)"), "{text}");
    assert!(html.warnings.is_empty(), "{:?}", html.warnings);
}

#[test]
fn flow_filter_drops_rows_in_html_and_pdf() {
    let ir = flow_ir(Some(filter("field(\"item.qty\") > 1")));
    ir.validate().unwrap();
    let data = data();
    let html = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(html.html.contains(">a1<"));
    assert!(!html.html.contains(">a0<"), "{}", html.html);
    assert!(html.html.contains(">a2<"));
    let pdf = render_to_pdf(&ir, &data, &RenderOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&pdf.bytes).to_string();
    assert!(text.contains("(a1)"), "{text}");
    assert!(!text.contains("(a0)"), "{text}");
    assert!(text.contains("(a2)"), "{text}");
}

#[test]
fn without_a_filter_every_row_renders() {
    let ir = positioned_ir(None);
    let html = render_to_html(&ir, &data(), &RenderOptions::default()).unwrap();
    assert!(html.html.contains(">a0<"));
    assert!(html.html.contains(">a1<"));
    assert!(html.html.contains(">a2<"));
}

#[test]
fn a_selection_that_removes_every_row_renders_nothing() {
    let ir = positioned_ir(Some(filter("field(\"item.qty\") > 100")));
    let html = render_to_html(&ir, &data(), &RenderOptions::default()).unwrap();
    assert!(!html.html.contains(">a0<"));
    assert!(!html.html.contains(">a1<"));
    assert!(!html.html.contains(">a2<"));
    assert!(html.warnings.is_empty(), "{:?}", html.warnings);
}

#[test]
fn a_failed_filter_script_fails_the_render() {
    // `1 / 0` raises an arithmetic error on the engine: the script fails per
    // row. (A missing field is `null` — falsy, not a failure.)
    let ir = positioned_ir(Some(filter("1 / 0 > 1")));
    let html = render_to_html(&ir, &data(), &RenderOptions::default()).unwrap();
    assert!(!html.ok);
    assert!(html.html.is_empty());
    assert!(
        html.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::FILTER_FAILED),
        "{:?}",
        html.errors
    );
}

/// The grouped walk: the record selection runs **before** grouping — the
/// paginator sorts and breaks over the selected rows only.
#[test]
fn grouped_repeat_sorts_and_breaks_the_selected_rows() {
    let mut ir = positioned_ir(Some(filter("field(\"item.qty\") > 1")));
    let region = node("regionField", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0));
    let repeat_node = node("rows", NodeKind::Repeat)
        .framed(frame(0.0, 0.0, 90.0, 8.0))
        .with_children(vec![
            region.clone(),
            node("skuField", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
        ]);
    let _ = region;
    ir.bindings.push(Binding {
        node_id: NodeId::new("regionField").unwrap(),
        field_path: "item.region".to_string(),
        expr: None,
    });
    ir.fields.push(Field {
        path: "item.region".to_string(),
        kind: FieldType::String,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    ir.repeats[0].groups = vec![rpt_core::GroupDef {
        id: "gRegion".to_string(),
        key_path: "items.region".to_string(),
        period: None,
        sort_dir: rpt_core::SortDir::Asc,
        repeat_header: true,
        keep_together: None,
        visible_groups_per_page: None,
        start_new_page: None,
        union: None,
        min_height_to_start_new_page: None,
        reset_page_number: None,
        header: None,
        footer: None,
    }];
    ir.document.children = Some(vec![repeat_node]);
    ir.validate().unwrap();

    // a0 fails the selection; the West group keeps one row, East two — the
    // sort orders by the key over the selected rows (East first).
    let data = json!({ "items": [
        { "sku": "a1", "qty": 2, "region": "West" },
        { "sku": "a0", "qty": 0, "region": "East" },
        { "sku": "a2", "qty": 5, "region": "East" },
        { "sku": "a3", "qty": 3, "region": "West" },
    ]});
    let html = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(!html.html.contains(">a0<"), "{}", html.html);
    let e2 = html.html.find(">a2<").expect("East row");
    let w1 = html.html.find(">a1<").expect("West row");
    let w3 = html.html.find(">a3<").expect("West row");
    assert!(
        e2 < w1 && w1 < w3,
        "the selected rows sort by the group key (East first, then the West rows in source order)"
    );
}

/// The report-scope total over a filtered repeat aggregates the **selected**
/// rows (the engine builds its buckets from the same row source the
/// placement walks).
#[test]
fn report_totals_aggregate_the_selected_rows() {
    let mut ir = positioned_ir(Some(filter("field(\"item.qty\") > 1")));
    let total_display = node("totalDisplay", NodeKind::Field).framed(frame(0.0, 20.0, 40.0, 6.0));
    let root = ir.document.children.as_mut().unwrap();
    root.push(total_display);
    ir.totals.push(TotalDef {
        id: "qtySum".to_string(),
        node_ids: vec![NodeId::new("totalDisplay").unwrap()],
        kind: TotalKind::Sum,
        field_path: "item.qty".to_string(),
        scope: TotalScope::Report,
        reset_on: None,
    });
    ir.validate().unwrap();
    let html = render_to_html(&ir, &data(), &RenderOptions::default()).unwrap();
    // 2 + 5 = 7 — the filtered-out 0 never enters the bucket.
    assert!(html.html.contains(">7<"), "{}", html.html);
}

/// The crosstab walk reads the **selected** rows: a measure over a filtered
/// repeat shows the same rows the placement walks (WP11 parity).
#[test]
fn crosstab_over_a_filtered_repeat_aggregates_the_selected_rows() {
    let mut ir = positioned_ir(Some(filter("field(\"item.qty\") > 1")));
    let crosstab_node = node("pivot", NodeKind::Crosstab).framed(frame(0.0, 20.0, 60.0, 30.0));
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(crosstab_node.clone());
    let _ = crosstab_node;
    ir.document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .unwrap()
        .crosstab = Some(rpt_core::CrosstabDef {
        row_key_path: "item.region".to_string(),
        col_key_path: "item.kind".to_string(),
        measure_path: "item.qty".to_string(),
        agg: rpt_core::TotalKind::Sum,
        totals: None,
        grid: false,
        suppress_empty_rows: false,
        suppress_empty_columns: false,
        row_keys: Vec::new(),
        col_keys: Vec::new(),
    });
    ir.fields.push(Field {
        path: "item.region".to_string(),
        kind: FieldType::String,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    ir.fields.push(Field {
        path: "item.kind".to_string(),
        kind: FieldType::String,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    ir.validate().unwrap();
    let data = json!({ "items": [
        { "sku": "a1", "qty": 2, "region": "West", "kind": "device" },
        { "sku": "a0", "qty": 0, "region": "East", "kind": "device" },
        { "sku": "a2", "qty": 5, "region": "West", "kind": "device" },
    ]});
    let html = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    // The West row sums the selected rows (2 + 5 = 7); the East row never
    // appears (its only row was selected out).
    assert!(html.html.contains(">7<"), "{}", html.html);
    assert!(!html.html.contains(">East<"), "{}", html.html);
}
