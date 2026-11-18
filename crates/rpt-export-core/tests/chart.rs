// Chart across the four exporters (D014 / WP10, docs/FORMAT.md §Chart): the
// engine call only — the host resolves the node's def against the data to the
// rendered SVG through the runtime walk; the template never aggregates, never
// carries an invented geometry.
use rpt_core::*;
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target.
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&ir_with_chart(Layout::Flow));
    common::assert_v1_v2_parity(&ir_with_chart(Layout::Positioned));
}

fn ir_with_chart(layout: Layout) -> ProjectIr {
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
                path: "Sales.Region".to_string(),
                kind: FieldType::String,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
            Field {
                path: "Sales.Amount".to_string(),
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
        "Sales.Region",
        vec![ChartSeries {
            path: "Sales.Amount".to_string(),
            agg: TotalKind::Sum,
        }],
    )
    .unwrap();
    if layout == Layout::Positioned {
        let frame = |x: f64, y: f64| {
            Frame::new(
                MmSigned::from_f64(x).unwrap(),
                MmSigned::from_f64(y).unwrap(),
                Mm::from_f64(80.0).unwrap(),
                Mm::from_f64(40.0).unwrap(),
            )
        };
        ir.document = Node::section("root", Vec::new())
            .unwrap()
            .framed(Frame::new(
                MmSigned::from_f64(0.0).unwrap(),
                MmSigned::from_f64(0.0).unwrap(),
                Mm::from_f64(90.0).unwrap(),
                Mm::from_f64(60.0).unwrap(),
            ));
        ir.document.children = Some(vec![
            chart.framed(frame(5.0, 5.0)),
            Node::repeat("detail", Vec::new())
                .unwrap()
                .framed(frame(5.0, 50.0)),
        ]);
    } else {
        ir.document.children = Some(vec![chart, Node::repeat("detail", Vec::new()).unwrap()]);
    }
    ir.validate().expect("chart fixture validates");
    ir
}

fn templates(target: &str) -> String {
    export(
        &ir_with_chart(Layout::Flow),
        target,
        &ExportOptions::default(),
    )
    .expect("export succeeds")
    .iter()
    .map(|f| f.content.clone())
    .collect::<Vec<_>>()
    .join("\n")
}

fn positioned_templates(target: &str) -> String {
    export(
        &ir_with_chart(Layout::Positioned),
        target,
        &ExportOptions::default(),
    )
    .expect("export succeeds")
    .iter()
    .map(|f| f.content.clone())
    .collect::<Vec<_>>()
    .join("\n")
}

#[test]
fn handlebars_emits_the_triple_brace_engine_call() {
    let hbs = templates("handlebars");
    assert!(hbs.contains(r#"{{{rs-chart "revenue"}}}"#), "{hbs}");
}

#[test]
fn razor_reads_the_charts_dictionary_and_declares_it() {
    let cs = templates("razor");
    assert!(cs.contains(r#"@Html.Raw(Model.Charts["revenue"])"#), "{cs}");
    assert!(
        cs.contains("public Dictionary<string, string> Charts { get; set; } = new();"),
        "{cs}"
    );
}

#[test]
fn liquid_reads_the_charts_map() {
    let liquid = templates("liquid");
    assert!(liquid.contains(r#"{{ charts["revenue"] }}"#), "{liquid}");
}

#[test]
fn vue_injects_the_chart_through_v_html_and_declares_the_prop() {
    let sfc = templates("vue");
    assert!(
        sfc.contains(r#"<span v-html="charts['revenue']"></span>"#),
        "{sfc}"
    );
    assert!(
        sfc.contains("type ReportCharts = Record<string, string>;"),
        "{sfc}"
    );
    assert!(sfc.contains("charts: ReportCharts;"), "{sfc}");
}

#[test]
fn positioned_wraps_the_call_in_the_frame_box() {
    let cs = positioned_templates("razor");
    assert!(cs.contains(r#"@Html.Raw(Model.Charts["revenue"])"#), "{cs}");
    assert!(
        cs.contains(r#"<div class="rs-abs rs-chart" data-node-id="revenue""#),
        "{cs}"
    );
}

#[test]
fn a_chart_free_ir_declares_no_dictionary() {
    // A document without chart nodes: no Charts dictionary, no ReportCharts
    // type (the gate is the node, not a binding). The README documents the
    // call unconditionally — the check skips it.
    let code_files = |target: &str, ir: &ProjectIr| {
        export(ir, target, &ExportOptions::default())
            .expect("export succeeds")
            .into_iter()
            .filter(|f| !f.path.to_lowercase().contains("readme"))
            .map(|f| f.content)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut ir = ir_with_chart(Layout::Flow);
    ir.document
        .children
        .as_mut()
        .expect("children")
        .retain(|n| n.kind != NodeKind::Chart);
    let cs = code_files("razor", &ir);
    assert!(!cs.contains("Charts"), "{cs}");
    let sfc = code_files("vue", &ir);
    assert!(!sfc.contains("charts"), "{sfc}");
}
