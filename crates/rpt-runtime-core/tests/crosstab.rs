// Crosstab runtime goldens (D014 / WP10, docs/FORMAT.md §Crosstab): the
// aggregation walk over the row source (dense matrix, first-seen keys, empty
// empty cells, totals flags), the HTML table surfaces (flow + positioned +
// cells) and the PDF table synthesis — the same render strings everywhere.
use rpt_core::*;
use rpt_runtime_core::*;
use serde_json::{Value, json};

fn base_ir(layout: Layout) -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: if layout == Layout::Positioned {
            IR_SCHEMA_VERSION_POSITIONED.to_string()
        } else {
            IR_SCHEMA_VERSION_FLOW.to_string()
        },
        meta: Meta {
            importer: None,
            name: "crosstabs".to_string(),
            description: None,
        },
        page_setup: PageSetup {
            size: PageSize::Preset(PresetSize::A4),
            margins: Margins {
                top: Mm::from_i64(0).unwrap(),
                right: Mm::from_i64(0).unwrap(),
                bottom: Mm::from_i64(0).unwrap(),
                left: Mm::from_i64(0).unwrap(),
            },
            columns: None,
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
        },
        layout,
        fields: vec![
            Field {
                path: "region".to_string(),
                kind: FieldType::String,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
            Field {
                path: "quarter".to_string(),
                kind: FieldType::String,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
            Field {
                path: "amount".to_string(),
                kind: FieldType::Number,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
        ],
        document: Node::section("root", Vec::new()).unwrap(),
        bindings: Vec::new(),
        repeats: vec![Repeat {
            node_id: NodeId::new("detail").unwrap(),
            collection_path: "Sales".to_string(),
            alias: "sales".to_string(),
            groups: Vec::new(),
            filter: None,
        }],
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    };
    let mut matrix =
        Node::crosstab("pivot", "region", "quarter", "amount", TotalKind::Sum).unwrap();
    matrix.crosstab.as_mut().expect("def").totals = Some(CrosstabTotals {
        per_row: true,
        per_column: true,
    });
    if layout == Layout::Positioned {
        let frame = Frame::new(
            MmSigned::from_f64(10.0).unwrap(),
            MmSigned::from_f64(10.0).unwrap(),
            Mm::from_f64(60.0).unwrap(),
            Mm::from_f64(30.0).unwrap(),
        );
        ir.document = Node::section("root", Vec::new())
            .unwrap()
            .framed(Frame::new(
                MmSigned::from_f64(0.0).unwrap(),
                MmSigned::from_f64(0.0).unwrap(),
                Mm::from_f64(90.0).unwrap(),
                Mm::from_f64(60.0).unwrap(),
            ));
        ir.document.children = Some(vec![matrix.framed(frame)]);
    } else {
        ir.document.children = Some(vec![matrix]);
    }
    // The row source repeat exists in the document (the repeats registry
    // requires the node).
    let repeat_node = Node::repeat("detail", Vec::new()).unwrap();
    match ir.document.children.as_mut().expect("children") {
        children if ir.layout == Layout::Positioned => {
            children.push(repeat_node.framed(Frame::new(
                MmSigned::from_f64(0.0).unwrap(),
                MmSigned::from_f64(45.0).unwrap(),
                Mm::from_f64(90.0).unwrap(),
                Mm::from_f64(10.0).unwrap(),
            )));
        }
        children => children.push(repeat_node),
    }
    ir.validate().expect("crosstab fixture validates");
    ir
}

fn data() -> Value {
    // 2×2 dense matrix plus one row the walk has never seen: the arrival
    // order pins Q1 before Q2 and West before East; the West/Q2 combination
    // stays unobserved (empty cell).
    json!({
        "Sales": [
            { "region": "West", "quarter": "Q1", "amount": 10 },
            { "region": "East", "quarter": "Q1", "amount": 20 },
            { "region": "West", "quarter": "Q1", "amount": 5 },
            { "region": "East", "quarter": "Q2", "amount": 40 },
            { "region": "West", "quarter": "Q3", "amount": 1 }
        ]
    })
}

fn html(ir: &ProjectIr, data: Value) -> RenderResult {
    render_to_html(ir, &data, &RenderOptions::default()).expect("renders")
}

#[test]
fn crosstab_requires_exact_collection_and_row_keys() {
    let ir = base_ir(Layout::Flow);
    let mismatched = html(
        &ir,
        json!({
            "SALES": [
                { "Region": "West", "Quarter": "Q1", "Amount": 10 },
                { "Region": "East", "Quarter": "Q1", "Amount": 20 }
            ]
        }),
    );
    assert!(
        mismatched
            .errors
            .iter()
            .any(|e| e.code == rpt_runtime_core::codes::CROSSTAB_FAILED),
        "{:?}",
        mismatched.errors
    );
    assert!(
        !mismatched.html.contains("<td>West</td>"),
        "{}",
        mismatched.html
    );

    let exact = html(
        &ir,
        json!({
            "Sales": [
                { "region": "West", "quarter": "Q1", "amount": 10 },
                { "region": "East", "quarter": "Q1", "amount": 20 }
            ]
        }),
    );
    assert!(exact.ok, "{:?}", exact.errors);
    assert!(exact.html.contains("<td>West</td>"), "{}", exact.html);
    assert!(exact.html.contains("<td>East</td>"), "{}", exact.html);
    assert!(exact.html.contains("<td>30</td>"), "{}", exact.html);

    // A case variant alongside the exact collection key is ignored.
    let variant = html(
        &ir,
        json!({
            "Sales": [{ "region": "West", "quarter": "Q1", "amount": 10 }],
            "sales": [{ "region": "East", "quarter": "Q1", "amount": 20 }]
        }),
    );
    assert!(variant.ok, "{:?}", variant.errors);
    assert!(variant.html.contains("<td>West</td>"), "{}", variant.html);
    assert!(!variant.html.contains("<td>East</td>"), "{}", variant.html);
}

#[test]
fn crosstab_dotted_collection_path_resolves_nested_rows() {
    let mut ir = base_ir(Layout::Flow);
    ir.repeats[0].collection_path = "invoice.lines".to_string();
    let result = html(
        &ir,
        json!({
            "invoice": {
                "lines": [
                    { "region": "West", "quarter": "Q1", "amount": 10 },
                    { "region": "East", "quarter": "Q1", "amount": 20 },
                    { "region": "West", "quarter": "Q1", "amount": 5 }
                ]
            }
        }),
    );
    assert!(result.ok, "{:?}", result.errors);
    assert!(result.html.contains("<td>West</td>"), "{}", result.html);
    assert!(result.html.contains("<td>East</td>"), "{}", result.html);
    assert!(result.html.contains("<td>15</td>"), "{}", result.html);
    assert!(result.html.contains("<td>35</td>"), "{}", result.html);
}

#[test]
fn crosstab_repeat_alias_head_requires_exact_case() {
    let mut ir = base_ir(Layout::Flow);
    ir.repeats[0].alias = "line".to_string();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::repeat("otherLines", Vec::new()).unwrap());
    ir.repeats.push(Repeat {
        node_id: NodeId::new("otherLines").unwrap(),
        collection_path: "Other".to_string(),
        alias: "LINE".to_string(),
        groups: Vec::new(),
        filter: None,
    });
    let pivot = ir
        .document
        .children
        .as_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n.id.as_str() == "pivot")
        .unwrap();
    let def = pivot.crosstab.as_mut().unwrap();
    def.row_key_path = "Line.region".to_string();
    def.col_key_path = "Line.quarter".to_string();
    def.measure_path = "Line.amount".to_string();
    ir.validate().expect("crosstab fixture validates");
    let data = json!({
        "Sales": [{ "region": "West", "quarter": "Q1", "amount": 10 }],
        "Other": [{ "region": "East", "quarter": "Q1", "amount": 20 }]
    });
    // `Line` matches neither `line` nor `LINE` exactly: no row key resolves.
    let mismatched = html(&ir, data.clone());
    assert!(mismatched.ok, "{:?}", mismatched.errors);
    assert!(
        !mismatched.html.contains("<td>West</td>"),
        "{}",
        mismatched.html
    );
    assert!(
        !mismatched.html.contains("<td>East</td>"),
        "{}",
        mismatched.html
    );

    // The exact alias resolves the repeat it names.
    let pivot = ir
        .document
        .children
        .as_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n.id.as_str() == "pivot")
        .unwrap();
    let def = pivot.crosstab.as_mut().unwrap();
    def.row_key_path = "line.region".to_string();
    def.col_key_path = "line.quarter".to_string();
    def.measure_path = "line.amount".to_string();
    ir.validate().expect("crosstab fixture validates");
    let exact = html(&ir, data);
    assert!(exact.ok, "{:?}", exact.errors);
    assert!(exact.html.contains("<td>West</td>"), "{}", exact.html);
    assert!(exact.html.contains("<td>10</td>"), "{}", exact.html);
    assert!(!exact.html.contains("<td>East</td>"), "{}", exact.html);
}

#[test]
fn flow_html_renders_the_dense_matrix_with_totals() {
    let ir = base_ir(Layout::Flow);
    let result = html(&ir, data());
    let html = result.html;
    // Header: the corner, the observed columns in first-seen order and the
    // totals column label.
    assert!(
        html.contains(r#"<table class="rs-crosstab" data-node-id="pivot">"#),
        "{html}"
    );
    assert!(html.contains("<td>Q1</td>"), "{html}");
    assert!(html.contains("<td>Q2</td>"), "{html}");
    assert!(html.contains("<td>Q3</td>"), "{html}");
    assert!(html.contains("<td>Total</td>"), "{html}");
    // West row: 10 + 5 = 15 in Q1, empty Q2 cell, 1 in Q3, 16 total.
    assert!(html.contains("<td>West</td>"), "{html}");
    assert!(html.contains("<td>15</td>"), "{html}");
    assert!(html.contains("<td>1</td>"), "{html}");
    // East row: 20 in Q1, 40 in Q2.
    assert!(html.contains("<td>40</td>"), "{html}");
    // Column totals: Q1 = 35, grand = 76.
    assert!(html.contains("<td>35</td>"), "{html}");
    assert!(html.contains("<td>76</td>"), "{html}");
    // The unobserved West/Q2 combination renders the empty cell —
    // never a zero.
    assert!(!html.contains("<td>0</td>"), "{html}");
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
}

#[test]
fn row_counting_aggregation_needs_no_measure_path() {
    let mut ir = base_ir(Layout::Flow);
    let mut count =
        Node::crosstab("countPivot", "region", "quarter", "", TotalKind::Count).unwrap();
    if let Some(def) = count.crosstab.as_mut() {
        def.measure_path = String::new();
        def.totals = None;
    }
    let children = ir.document.children.as_mut().expect("children");
    children.insert(0, count);
    ir.validate().expect("count crosstab validates");
    let result = html(&ir, data());
    // West: Q1 twice + Q3 once → Q1 count 2, Q3 count 1; East: Q1 + Q2.
    assert!(result.html.contains("<td>2</td>"), "{}", result.html);
    assert!(result.html.contains("<td>1</td>"), "{}", result.html);
}

#[test]
fn missing_row_source_fails_the_render() {
    let ir = base_ir(Layout::Flow);
    let result = html(&ir, json!({}));
    assert!(!result.ok);
    assert!(result.html.is_empty());
    let error = result
        .errors
        .iter()
        .find(|w| w.code == rpt_runtime_core::codes::CROSSTAB_FAILED)
        .expect("the missing row source fails");
    assert_eq!(error.node_id, "pivot");
    assert!(error.message.contains("not an array"), "{}", error.message);
}

#[test]
fn positioned_html_fills_the_frame_box() {
    let ir = base_ir(Layout::Positioned);
    let result = html(&ir, data());
    let body = result.html;
    // Like tables, the positioned crosstab carries the frame geometry on the
    // table element itself (no extra wrapper div).
    assert!(
        body.contains(
            r#"<table class="rs-crosstab" data-node-id="pivot" style="left:10mm;top:10mm;width:60mm;height:30mm;">"#
        ),
        "{body}"
    );
    // Even widths over the 60 mm frame across 5 columns
    // (corner + Q1/Q2/Q3 + totals).
    assert!(body.contains(r#"<col style="width:12mm">"#), "{body}");
    assert!(body.contains("<td>Total</td>"), "{body}");
}

#[test]
fn pdf_draws_the_same_matrix_through_the_table_machine() {
    let ir = base_ir(Layout::Flow);
    let result = render_to_pdf(&ir, &data(), &RenderOptions::default()).expect("renders");
    // The synthesized table places every cell as text: the header labels, the
    // row keys, the cell values and the totals ride the same strings as HTML.
    let all = result.bytes.iter().map(|b| *b as char).collect::<String>();
    // WinAnsi-encoded text runs carry the literals.
    for token in ["West", "East", "Q1", "Q2", "Q3", "Total", "15", "35", "76"] {
        assert!(all.contains(token), "missing {token} in the PDF bytes");
    }
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
}

#[test]
fn positioned_pdf_clips_the_frame_box() {
    let ir = base_ir(Layout::Positioned);
    let result = render_to_pdf(&ir, &data(), &RenderOptions::default()).expect("renders");
    let all = result.bytes.iter().map(|b| *b as char).collect::<String>();
    for token in ["West", "East", "Q1", "Q3", "Total", "16", "76"] {
        assert!(all.contains(token), "missing {token} in the PDF bytes");
    }
}

#[test]
fn grid_def_pins_the_cell_borders() {
    // def.grid (WP10 D3): the pinned border geometry rides both surfaces —
    // 0.5pt solid #999999 on every cell, `border-collapse` on the table.
    let mut ir = base_ir(Layout::Flow);
    ir.document
        .children
        .as_mut()
        .expect("children")
        .first_mut()
        .expect("crosstab")
        .crosstab
        .as_mut()
        .expect("def")
        .grid = true;
    let result = html(&ir, data());
    assert!(
        result.html.contains(
            r#"<table class="rs-crosstab" data-node-id="pivot" style="border-collapse:collapse">"#
        ),
        "{}",
        result.html
    );
    assert!(
        result
            .html
            .contains(r#"<td style="border:0.5pt solid #999999">Q1</td>"#),
        "{}",
        result.html
    );
    assert!(
        result
            .html
            .contains(r#"<td style="border:0.5pt solid #999999">15</td>"#),
        "{}",
        result.html
    );
    // The PDF synthesis carries the same WP6 border sides on the synthesized
    // cells: the border strokes appear in the content stream (gray stroke
    // color #999999 = 0.6 0.6 0.6, painted with `S`).
    let result = render_to_pdf(&ir, &data(), &RenderOptions::default()).expect("renders");
    let all = result.bytes.iter().map(|b| *b as char).collect::<String>();
    assert!(all.contains("0.6 0.6 0.6 RG"), "{all}");
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
}

#[test]
fn suppress_empty_drops_all_empty_rows_and_columns() {
    // Rows/columns whose every cell stayed without a value drop when the
    // flags are on (Crystal empty-suppression semantics; the empty
    // cell — never a zero — is the `None` finalize). A `Min` aggregation
    // finalizes null-only buckets to `None`, so "Central" (no amounts
    // anywhere) is the all-empty row and "Q9" (only null measures) the
    // all-empty column; with Sum such buckets finalize to a value and the
    // keys stay - the suppression rides the empty `None` cells.
    let mut gapped = data();
    let sales = gapped["Sales"].as_array_mut().expect("array");
    sales.push(json!({ "region": "Central", "quarter": "Q1" }));
    sales.push(json!({ "region": "West", "quarter": "Q9" }));

    let mut ir = base_ir(Layout::Flow);
    ir.document
        .children
        .as_mut()
        .expect("children")
        .first_mut()
        .expect("crosstab")
        .crosstab
        .as_mut()
        .expect("def")
        .agg = TotalKind::Min;

    // Without the flags the keys stay visible (empty cells).
    let result = html(&ir, gapped.clone());
    assert!(result.html.contains("<td>Central</td>"), "{}", result.html);
    assert!(result.html.contains("<td>Q9</td>"), "{}", result.html);

    {
        let def = ir
            .document
            .children
            .as_mut()
            .expect("children")
            .first_mut()
            .expect("crosstab")
            .crosstab
            .as_mut()
            .expect("def");
        def.suppress_empty_rows = true;
        def.suppress_empty_columns = true;
    }
    let result = html(&ir, gapped);
    assert!(!result.html.contains("<td>Central</td>"), "{}", result.html);
    assert!(!result.html.contains("<td>Q9</td>"), "{}", result.html);
    // The valued keys and their numbers survive the drop.
    assert!(result.html.contains("<td>West</td>"), "{}", result.html);
    assert!(result.html.contains("<td>East</td>"), "{}", result.html);
    assert!(result.html.contains("<td>1</td>"), "{}", result.html);
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
}
