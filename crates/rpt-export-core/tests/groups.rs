//! Group export goldens (D014 / WP8, docs/FORMAT.md §Groups): the group bands
//! export inside the row template, wrapped in the target's group-start/end
//! construct around the engine call (group id) — never the key expression as
//! break logic; headers print in nesting order before the row, footers
//! innermost-first after it.

use rpt_core::{
    Binding, CustomSize, Field, FieldType, Frame, Layout, Margins, Meta, Mm, MmSigned, Node,
    NodeId, NodeKind, PageSetup, PageSize, ProjectIr, Repeat, SortDir, TotalDef, TotalKind,
    TotalScope,
};
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target.
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&grouped_ir());
}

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

fn find_file(files: &[rpt_export_core::ExportedFile], path: &str) -> String {
    files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("missing {path}"))
        .content
        .clone()
}

/// A positioned document with a repeat carrying two nested groups: the outer
/// header shows the key value (a bound field), the inner footer shows a
/// group-scope total.
fn grouped_ir() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            importer: None,
            name: "Grouped export".to_string(),
            description: None,
        },
        page_setup: PageSetup {
            size: PageSize::Custom(CustomSize {
                width: Mm::from_i64(100).unwrap(),
                height: Mm::from_i64(50).unwrap(),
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
        fields: vec![
            Field {
                path: "OrderLines.Region".to_string(),
                kind: FieldType::String,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
            Field {
                path: "OrderLines.Name".to_string(),
                kind: FieldType::String,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
        ],
        document: node("root", NodeKind::Section).framed(frame(0.0, 0.0, 90.0, 40.0)),
        bindings: vec![
            Binding {
                node_id: NodeId::new("regionLabel").unwrap(),
                field_path: "OrderLines.Region".to_string(),
                expr: None,
            },
            Binding {
                node_id: NodeId::new("skuField").unwrap(),
                field_path: "OrderLines.Name".to_string(),
                expr: None,
            },
        ],
        repeats: vec![Repeat {
            node_id: NodeId::new("rows").unwrap(),
            collection_path: "OrderLines".to_string(),
            alias: "orderlines".to_string(),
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

    let outer_header = node("outerHeader", NodeKind::Section)
        .framed(frame(0.0, 0.0, 90.0, 8.0))
        .with_children(vec![
            node("regionLabel", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
        ]);
    let inner_footer = node("innerFooter", NodeKind::Section)
        .framed(frame(0.0, 0.0, 90.0, 8.0))
        .with_children(vec![
            node("groupTotal", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
        ]);
    let repeat = node("rows", NodeKind::Repeat)
        .framed(frame(0.0, 0.0, 90.0, 12.0))
        .with_children(vec![
            node("skuField", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
        ]);
    ir.document.children = Some(vec![repeat]);
    ir.repeats[0].groups = vec![
        rpt_core::GroupDef {
            id: "gRegion".to_string(),
            key_path: "OrderLines.Region".to_string(),
            period: None,
            sort_dir: SortDir::Asc,
            repeat_header: true,
            keep_together: None,
            visible_groups_per_page: None,
            start_new_page: None,
            union: None,
            min_height_to_start_new_page: None,
            reset_page_number: None,
            header: Some(outer_header),
            footer: None,
        },
        rpt_core::GroupDef {
            id: "gLine".to_string(),
            key_path: "OrderLines.Name".to_string(),
            period: None,
            sort_dir: SortDir::Desc,
            repeat_header: false,
            keep_together: None,
            visible_groups_per_page: None,
            start_new_page: None,
            union: None,
            min_height_to_start_new_page: None,
            reset_page_number: None,
            header: None,
            footer: Some(inner_footer),
        },
    ];
    // The inner footer shows a group-scope total.
    ir.totals.push(TotalDef {
        id: "tQtySum".to_string(),
        node_ids: vec![NodeId::new("groupTotal").unwrap()],
        kind: TotalKind::Sum,
        field_path: "OrderLines.Qty".to_string(),
        scope: TotalScope::Group,
        reset_on: Some("OrderLines.Name".to_string()),
    });
    ir.validate().expect("grouped fixture validates");
    ir
}

#[test]
fn handlebars_wraps_group_bands_in_engine_calls() {
    let files = export(&grouped_ir(), "handlebars", &ExportOptions::default()).unwrap();
    let hbs = find_file(&files, "report.hbs");
    // The engine calls, never the key expression as break logic.
    assert!(hbs.contains("{{#if (rs-group-start \"gRegion\")}}"));
    assert!(hbs.contains("{{#if (rs-group-end \"gLine\")}}"));
    // Nesting order: outer header → inner footer (no inner header, no outer
    // footer) around the row template.
    let start = hbs
        .find("{{#each OrderLines as |orderlines|}}")
        .expect("loop");
    let end = hbs.find("{{/each}}").expect("loop close");
    let body = &hbs[start..end];
    let header_pos = body
        .find("{{#if (rs-group-start \"gRegion\")}}")
        .expect("header wrap");
    let row_pos = body.find("class=\"rs-row\"").expect("row");
    let footer_pos = body
        .find("{{#if (rs-group-end \"gLine\")}}")
        .expect("footer wrap");
    assert!(header_pos < row_pos && row_pos < footer_pos, "{body}");
    // The band's field shows the key value through the binding (the display
    // of the group key is a field, not the break logic).
    assert!(body.contains("{{OrderLines.Region}}"));
    // The footer band carries the group total engine call.
    assert!(body.contains("{{rs-total \"tQtySum\"}}"));
}

#[test]
fn razor_wraps_group_bands_in_model_maps() {
    let files = export(&grouped_ir(), "razor", &ExportOptions::default()).unwrap();
    let cshtml = find_file(&files, "Report.cshtml");
    assert!(cshtml.contains("@if (Model.GroupStarts[\"gRegion\"])"));
    assert!(cshtml.contains("@if (Model.GroupEnds[\"gLine\"])"));
    // The model carries the per-row group maps when the report declares groups.
    let model = find_file(&files, "ReportModel.cs");
    assert!(model.contains("public Dictionary<string, bool> GroupStarts"));
    assert!(model.contains("public Dictionary<string, bool> GroupEnds"));
}

#[test]
fn liquid_wraps_group_bands_in_injected_maps() {
    let files = export(&grouped_ir(), "liquid", &ExportOptions::default()).unwrap();
    let liquid = find_file(&files, "report.liquid");
    assert!(liquid.contains("{% if groupStarts[\"gRegion\"] %}"));
    assert!(liquid.contains("{% if groupEnds[\"gLine\"] %}"));
}

#[test]
fn vue_wraps_group_bands_in_props() {
    let files = export(&grouped_ir(), "vue", &ExportOptions::default()).unwrap();
    let sfc = find_file(&files, "Report.vue");
    assert!(sfc.contains("<template v-if=\"groupStarts['gRegion']\">"));
    assert!(sfc.contains("<template v-if=\"groupEnds['gLine']\">"));
    assert!(sfc.contains("groupStarts: ReportGroupMarks;"));
    assert!(sfc.contains("type ReportGroupMarks = Record<string, boolean>;"));
}
