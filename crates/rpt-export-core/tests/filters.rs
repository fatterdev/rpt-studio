//! Row filter emission goldens (D014 / WP11, docs/FORMAT.md §Filters): the
//! four exporters wrap the repeat's row content in the target's if-construct
//! over an **engine call** by repeat id — the source record selection never
//! appears in the template; the flow and positioned paths both carry it.

use rpt_core::{
    Binding, CustomSize, Expr, Field, FieldType, Frame, Layout, Margins, Meta, Mm, MmSigned, Node,
    NodeId, NodeKind, PageSetup, PageSize, ProjectIr, Repeat,
};
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target.
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&base_ir(Layout::Flow));
    common::assert_v1_v2_parity(&base_ir(Layout::Positioned));
}

const FILTER_SOURCE: &str = "field(\"item.qty\") > 1";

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

fn field_def(path: &str, kind: FieldType) -> Field {
    Field {
        path: path.to_string(),
        kind,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    }
}

fn base_ir(layout: Layout) -> ProjectIr {
    let positioned = layout == Layout::Positioned;
    let row_field = node("skuField", NodeKind::Field);
    let row_field = if positioned {
        row_field.framed(frame(0.0, 0.0, 40.0, 6.0))
    } else {
        row_field
    };
    let repeat_node = node("rows", NodeKind::Repeat);
    let repeat_node = if positioned {
        repeat_node
            .framed(frame(0.0, 0.0, 90.0, 8.0))
            .with_children(vec![row_field])
    } else {
        let mut repeat_node = repeat_node;
        repeat_node.children = Some(vec![row_field]);
        repeat_node
    };
    let root = node("root", NodeKind::Section);
    let root = if positioned {
        root.framed(frame(0.0, 0.0, 90.0, 20.0))
            .with_children(vec![repeat_node])
    } else {
        let mut root = root;
        root.children = Some(vec![repeat_node]);
        root
    };
    ProjectIr {
        schema_version: if positioned {
            rpt_core::IR_SCHEMA_VERSION_POSITIONED.to_string()
        } else {
            rpt_core::IR_SCHEMA_VERSION_FLOW.to_string()
        },
        meta: Meta {
            importer: None,
            name: "Filters export".to_string(),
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
        layout,
        fields: vec![
            field_def("item.sku", FieldType::String),
            field_def("item.qty", FieldType::Number),
        ],
        document: root,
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
            filter: Some(Expr {
                lang: "rhai".to_string(),
                source: FILTER_SOURCE.to_string(),
            }),
        }],
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    }
}

fn exported(ir: &ProjectIr, exporter: &str, path: &str) -> String {
    let files = export(ir, exporter, &ExportOptions::default()).expect("exports");
    files
        .into_iter()
        .find(|f| f.path == path)
        .map(|f| f.content)
        .unwrap_or_else(|| panic!("missing {path}"))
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

#[test]
fn handlebars_wraps_the_row_in_the_filter_engine_call() {
    let ir = base_ir(Layout::Flow);
    let template = exported(&ir, "handlebars", "report.hbs");
    assert!(template.contains("{{#each items as |item|}}"), "{template}");
    assert!(
        template.contains("{{#if (rs-filter \"rows\")}}"),
        "{template}"
    );
    // The wrapper nests inside the loop and closes before it.
    let each = template.find("{{#each").unwrap();
    let filter = template.find("{{#if (rs-filter").unwrap();
    let close = template.find("{{/if}}").unwrap();
    let each_close = template.find("{{/each}}").unwrap();
    assert!(each < filter && filter < close && close < each_close);
    // The source record selection never appears in the template.
    assert!(!template.contains("item.qty"), "{template}");
    // The positioned path carries the same wrapper.
    let positioned = base_ir(Layout::Positioned);
    let template = exported(&positioned, "handlebars", "report.hbs");
    assert!(
        template.contains("{{#if (rs-filter \"rows\")}}"),
        "{template}"
    );
}

#[test]
fn razor_wraps_the_row_in_the_filters_map_and_carries_the_model_member() {
    let ir = base_ir(Layout::Flow);
    let view = exported(&ir, "razor", "Report.cshtml");
    assert!(view.contains("@if (Model.Filters[\"rows\"])"), "{view}");
    let model = exported(&ir, "razor", "ReportModel.cs");
    assert!(
        model.contains("public Dictionary<string, bool> Filters"),
        "{model}"
    );
    assert!(!view.contains("item.qty"), "{view}");
    let positioned = base_ir(Layout::Positioned);
    let view = exported(&positioned, "razor", "Report.cshtml");
    assert!(view.contains("@if (Model.Filters[\"rows\"])"), "{view}");
}

#[test]
fn liquid_wraps_the_row_in_the_filters_map() {
    let ir = base_ir(Layout::Flow);
    let template = exported(&ir, "liquid", "report.liquid");
    assert!(
        template.contains("{% if filters[\"rows\"] %}"),
        "{template}"
    );
    assert!(!template.contains("item.qty"), "{template}");
    let positioned = base_ir(Layout::Positioned);
    let template = exported(&positioned, "liquid", "report.liquid");
    assert!(
        template.contains("{% if filters[\"rows\"] %}"),
        "{template}"
    );
}

#[test]
fn vue_wraps_the_row_in_the_filters_prop() {
    let ir = base_ir(Layout::Flow);
    let sfc = exported(&ir, "vue", "Report.vue");
    assert!(sfc.contains("<template v-if=\"filters['rows']\">"), "{sfc}");
    // The component declares the engine-computed filter map.
    assert!(
        sfc.contains("type ReportFilters = Record<string, boolean>;"),
        "{sfc}"
    );
    assert!(sfc.contains("filters: ReportFilters;"), "{sfc}");
    assert!(!sfc.contains("item.qty"), "{sfc}");
    let positioned = base_ir(Layout::Positioned);
    let sfc = exported(&positioned, "vue", "Report.vue");
    assert!(sfc.contains("<template v-if=\"filters['rows']\">"), "{sfc}");
}

#[test]
fn unfiltered_repeats_emit_no_filter_wrapper() {
    let mut ir = base_ir(Layout::Flow);
    ir.repeats[0].filter = None;
    let template = exported(&ir, "handlebars", "report.hbs");
    assert!(!template.contains("rs-filter"), "{template}");
    let view = exported(&ir, "razor", "Report.cshtml");
    assert!(!view.contains("Model.Filters"), "{view}");
    let model = exported(&ir, "razor", "ReportModel.cs");
    assert!(
        !model.contains("Dictionary<string, bool> Filters"),
        "{model}"
    );
}
