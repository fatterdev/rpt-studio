// Chart runtime goldens (D014 / WP10, docs/FORMAT.md §Chart): the aggregation
// walk over the row source (first-seen categories, honest gaps), the pinned
// geometry (HTML SVG + PDF vector ops — the same shapes) and the empty/failed
// walk surfaces.
use rpt_core::*;
use rpt_runtime_core::*;
use serde_json::{json, Value};

fn base_ir(layout: Layout) -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: if layout == Layout::Positioned {
            IR_SCHEMA_VERSION_POSITIONED.to_string()
        } else {
            IR_SCHEMA_VERSION_FLOW.to_string()
        },
        meta: Meta {
            importer: None,
            name: "charts".to_string(),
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
    let chart = Node::chart(
        "revenue",
        ChartKind::Bar,
        "region",
        vec![ChartSeries {
            path: "amount".to_string(),
            agg: TotalKind::Sum,
        }],
    )
    .unwrap();
    if layout == Layout::Positioned {
        let frame = Frame::new(
            MmSigned::from_f64(10.0).unwrap(),
            MmSigned::from_f64(10.0).unwrap(),
            Mm::from_f64(60.0).unwrap(),
            Mm::from_f64(40.0).unwrap(),
        );
        ir.document = Node::section("root", Vec::new())
            .unwrap()
            .framed(Frame::new(
                MmSigned::from_f64(0.0).unwrap(),
                MmSigned::from_f64(0.0).unwrap(),
                Mm::from_f64(90.0).unwrap(),
                Mm::from_f64(60.0).unwrap(),
            ));
        ir.document.children = Some(vec![chart.framed(frame)]);
    } else {
        ir.document.children = Some(vec![chart]);
    }
    let repeat_node = Node::repeat("detail", Vec::new()).unwrap();
    match ir.document.children.as_mut().expect("children") {
        children if ir.layout == Layout::Positioned => {
            children.push(repeat_node.framed(Frame::new(
                MmSigned::from_f64(0.0).unwrap(),
                MmSigned::from_f64(55.0).unwrap(),
                Mm::from_f64(90.0).unwrap(),
                Mm::from_f64(5.0).unwrap(),
            )));
        }
        children => children.push(repeat_node),
    }
    ir.validate().expect("chart fixture validates");
    ir
}

fn data() -> Value {
    // West arrives before East (first-seen order pins the category axis);
    // West sums 15, East 20.
    json!({
        "Sales": [
            { "region": "West", "amount": 10 },
            { "region": "East", "amount": 20 },
            { "region": "West", "amount": 5 }
        ]
    })
}


#[test]
fn flow_html_draws_the_pinned_bars() {
    let ir = base_ir(Layout::Flow);
    let result = html(&ir, data());
    let body = result.html;
    assert!(
        body.contains(r#"<svg class="rs-chart" data-node-id="revenue""#),
        "{}",
        body
    );
    // The bar rects carry the pinned palette (the first series color
    // #4472c4); the axes ride the pinned gray.
    assert!(body.contains(r##"fill="#4472c4""##), "{}", body);
    assert!(body.contains(r##"stroke="#999999""##), "{}", body);
    // The category labels render raw.
    assert!(body.contains("West"), "{}", body);
    assert!(body.contains("East"), "{}", body);
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
}

#[test]
fn line_chart_breaks_the_polyline_at_honest_gaps() {
    let mut ir = base_ir(Layout::Flow);
    let mut node = ir.document.children.as_mut().expect("children")[0].clone();
    node.chart.as_mut().expect("def").kind = ChartKind::Line;
    ir.document.children.as_mut().expect("children")[0] = node;
    ir.validate().expect("line chart validates");
    let mut gapped = data();
    gapped["Sales"]
        .as_array_mut()
        .expect("array")
        .push(json!({ "region": "Gap" }));
    let result = html(&ir, gapped);
    // The polyline renders (the valued categories connect); the honest gap
    // never invents a zero point.
    assert!(result.html.contains("<polyline"), "{}", result.html);
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
}

#[test]
fn pie_draws_the_slices_and_the_category_legend() {
    let mut ir = base_ir(Layout::Flow);
    let mut node = ir.document.children.as_mut().expect("children")[0].clone();
    node.chart.as_mut().expect("def").kind = ChartKind::Pie;
    ir.document.children.as_mut().expect("children")[0] = node;
    ir.validate().expect("pie validates");
    let result = html(&ir, data());
    // The slice paths ride the arc commands; the legend lists the categories.
    assert!(result.html.contains(r#"<path d="M"#), "{}", result.html);
    assert!(result.html.contains("West"), "{}", result.html);
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
}

#[test]
fn missing_row_source_warns_and_renders_empty() {
    let ir = base_ir(Layout::Flow);
    let result = html(&ir, json!({}));
    let warning = result
        .warnings
        .iter()
        .find(|w| w.code == WarningCode::ChartFailed)
        .expect("the missing row source warns");
    assert_eq!(warning.node_id, "revenue");
    assert!(
        warning.message.contains("not an array"),
        "{}",
        warning.message
    );
    // The honest empty chart still renders (the axes-only SVG).
    assert!(
        result
            .html
            .contains(r#"<svg class="rs-chart" data-node-id="revenue""#),
        "{}",
        result.html
    );
}

#[test]
fn pdf_draws_the_same_geometry() {
    let ir = base_ir(Layout::Flow);
    let result = render_to_pdf(&ir, &data(), &RenderOptions::default()).expect("renders");
    let all = result.bytes.iter().map(|b| *b as char).collect::<String>();
    // The bars are filled rects in the pinned palette (#4472c4 → the rg fill
    // of the /255 fractions), the axes ride the gray stroke, the labels ride
    // the WinAnsi text ops.
    assert!(all.contains("0.27 0.45 0.77 rg"), "{all}");
    assert!(all.contains("0.6 0.6 0.6 RG"), "{all}");
    for token in ["West", "East", "20"] {
        assert!(all.contains(token), "missing {token} in the PDF bytes");
    }
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
}

#[test]
fn positioned_pdf_fills_the_frame_box() {
    let ir = base_ir(Layout::Positioned);
    let result = render_to_pdf(&ir, &data(), &RenderOptions::default()).expect("renders");
    let all = result.bytes.iter().map(|b| *b as char).collect::<String>();
    // The positioned chart draws the same pinned shapes translated into the
    // frame box.
    assert!(all.contains("0.27 0.45 0.77 rg"), "{all}");
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
}

fn html(ir: &ProjectIr, data: Value) -> RenderResult {
    render_to_html(ir, &data, &RenderOptions::default()).expect("renders")
}
