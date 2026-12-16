//! Positioned export goldens (WP3, docs/FORMAT.md §Positioned layout): frames
//! survive export as absolute millimetre boxes in every target; repeat rows
//! loop with the exporter's syntax; flow documents keep the flow template.

use rpt_core::{
    Binding, CustomSize, Field, FieldFormat, FieldType, FormatKind, Frame, Layout, Margins, Meta,
    Mm, MmSigned, Node, NodeId, NodeKind, PageSetup, PageSize, ProjectIr, Repeat,
};
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target (positioned frames, formatted
// fields and the flow template included).
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&positioned_ir());
    common::assert_v1_v2_parity(&formatted_ir());
    common::assert_v1_v2_parity(&flow_formatted_ir());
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

fn positioned_ir() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            importer: None,
            name: "Positioned export".to_string(),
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
                path: "item.sku".to_string(),
                kind: FieldType::String,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
            Field {
                path: "flag".to_string(),
                kind: FieldType::Boolean,
                label: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
        ],
        document: node("root", NodeKind::Section).framed(frame(0.0, 0.0, 90.0, 40.0)),
        bindings: vec![Binding {
            node_id: NodeId::new("skuField").unwrap(),
            field_path: "item.sku".to_string(),
            expr: None,
        }],
        repeats: vec![Repeat {
            node_id: NodeId::new("row").unwrap(),
            collection_path: "items".to_string(),
            alias: "item".to_string(),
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
    let mut row = node("row", NodeKind::Repeat);
    row.children = Some(vec![
        node("skuField", NodeKind::Field).framed(frame(0.0, 0.0, 40.0, 6.0)),
        node("shifted", NodeKind::Text)
            .framed(frame(-1.5, 0.0, 30.0, 6.0))
            .with_text("Neg"),
    ]);
    let body = node("row", NodeKind::Repeat).framed(frame(0.0, 0.0, 90.0, 12.0));
    let _ = body;
    ir.document.children = Some(vec![
        node("pageHead", NodeKind::Section)
            .framed(frame(0.0, 0.0, 90.0, 8.0))
            .with_role(rpt_core::SectionRole::PageHeader)
            .with_children(vec![
                node("headText", NodeKind::Text)
                    .framed(frame(0.0, 0.0, 40.0, 6.0))
                    .with_text("Header"),
            ]),
        node("row", NodeKind::Repeat).framed(frame(0.0, 0.0, 90.0, 12.0)),
    ]);
    // Give the real repeat node children (the second child is a placeholder).
    let children = ir.document.children.as_mut().unwrap();
    children[1] = row.framed(frame(0.0, 0.0, 90.0, 12.0));
    ir.validate().expect("positioned export fixture validates");
    ir
}

trait NodeEdit {
    fn with_text(self, text: &str) -> Self;
    fn with_children(self, children: Vec<Node>) -> Self;
}

impl NodeEdit for Node {
    fn with_text(mut self, text: &str) -> Self {
        self.text = Some(text.to_string());
        self
    }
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

#[test]
fn totals_emit_the_engine_call_in_every_target() {
    let mut ir = positioned_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(node("grandTotal", NodeKind::Field).framed(frame(40.0, 20.0, 40.0, 6.0)));
    ir.totals.push(rpt_core::TotalDef {
        id: "tQtySum".to_string(),
        node_ids: vec![NodeId::new("grandTotal").unwrap()],
        kind: rpt_core::TotalKind::Sum,
        field_path: "item.qty".to_string(),
        scope: rpt_core::TotalScope::Report,
        reset_on: None,
    });
    ir.validate().expect("fixture validates");
    let display_node_id = ir.totals[0].node_ids[0].as_str().to_string();
    let _ = display_node_id;

    let cases: [(&str, &str, &str); 4] = [
        ("handlebars", "report.hbs", "{{rs-total \"tQtySum\"}}"),
        ("razor", "Report.cshtml", "@Model.Totals[\"tQtySum\"]"),
        ("liquid", "report.liquid", "{{ totals.tQtySum }}"),
        ("vue", "Report.vue", "{{ totals.tQtySum }}"),
    ];
    for (exporter, path, call) in cases {
        let files = export(&ir, exporter, &ExportOptions::default()).unwrap();
        let content = find_file(&files, path);
        assert!(
            content.contains(call),
            "{exporter} must emit the engine call {call}"
        );
        // The node is a display node: no data expression, no unbound note.
        let span = content
            .split("data-node-id=\"grandTotal\"")
            .nth(1)
            .expect("the display node is exported")
            .to_string();
        assert!(
            !span.contains("item.qty"),
            "{exporter} must not emit a data expression for a total display node"
        );
        assert!(
            !span.contains("is not bound"),
            "{exporter} must not treat a total display node as unbound"
        );
    }
    // The Razor model carries the Totals dictionary when totals exist.
    let files = export(&ir, "razor", &ExportOptions::default()).unwrap();
    let model = find_file(&files, "ReportModel.cs");
    assert!(model.contains("public Dictionary<string, decimal> Totals"));
    // The Vue component declares the totals prop.
    let files = export(&ir, "vue", &ExportOptions::default()).unwrap();
    let sfc = find_file(&files, "Report.vue");
    assert!(sfc.contains("totals: ReportTotals;"));
    assert!(sfc.contains("type ReportTotals = Record<string, number | string>;"));
}

#[test]
fn handlebars_keeps_overlapping_frames_and_loops_rows() {
    let files = export(&positioned_ir(), "handlebars", &ExportOptions::default()).unwrap();
    let hbs = find_file(&files, "report.hbs");
    // Frame geometry: row anchor at content (0, 8) → page (5, 13); row child
    // at its frame offsets inside the row box.
    assert!(hbs.contains("left:0mm;top:8mm;width:90mm;"));
    assert!(hbs.contains("left:0mm;top:0mm;width:40mm;height:6mm"));
    // Negative frame coordinate preserved.
    assert!(hbs.contains("left:-1.5mm;"));
    // Repeat rows loop with the exporter's syntax; the row box is relative.
    assert!(hbs.contains("{{#each items as |item|}}"));
    assert!(hbs.contains("{{item.sku}}"));
    assert!(hbs.contains("class=\"rs-row\""));
    assert!(hbs.contains("height:12mm;"));
    // The page header role exports as a static stamp.
    assert!(hbs.contains("data-node-id=\"pageHead\""));
    assert!(hbs.contains(">Header<"));
    // Positioned rules are present in the shell.
    assert!(hbs.contains(".rs-abs { position: absolute;"));
}

/// A positioned section at (20, 80) with a child text at the section origin:
/// the child's exported box must be context-relative (0, 0), not the absolute
/// page coordinate (docs/FORMAT.md §Positioned layout).
fn nested_section_ir() -> ProjectIr {
    let mut ir = positioned_ir();
    ir.page_setup.size = PageSize::Custom(CustomSize {
        width: Mm::from_i64(100).unwrap(),
        height: Mm::from_i64(120).unwrap(),
    });
    ir.document.frame = Some(frame(0.0, 0.0, 90.0, 110.0));
    ir.document.children = Some(vec![
        node("posBody", NodeKind::Section)
            .framed(frame(20.0, 80.0, 60.0, 20.0))
            .with_children(vec![
                node("posNote", NodeKind::Text)
                    .framed(frame(0.0, 0.0, 40.0, 6.0))
                    .with_text("Nested"),
            ]),
    ]);
    ir.repeats.clear();
    ir.bindings.clear();
    ir.fields.clear();
    ir.validate().expect("nested export fixture validates");
    ir
}

#[test]
fn nested_section_children_export_context_relative_boxes() {
    let ir = nested_section_ir();
    let cases: [(&str, &str); 4] = [
        ("handlebars", "report.hbs"),
        ("razor", "Report.cshtml"),
        ("liquid", "report.liquid"),
        ("vue", "Report.vue"),
    ];
    for (exporter, path) in cases {
        let files = export(&ir, exporter, &ExportOptions::default()).unwrap();
        let content = find_file(&files, path);
        // The top-level section keeps its content-box frame.
        assert!(
            content.contains(
                "data-node-id=\"posBody\" style=\"left:20mm;top:80mm;width:60mm;height:20mm;\""
            ),
            "{exporter}: {content}"
        );
        // The child frame (0, 0) is relative to the section content box: the
        // template box carries the frame offsets only, never the absolute
        // page coordinate.
        assert!(
            content.contains("data-node-id=\"posNote\" style=\"left:0mm;top:0mm;width:40mm;\""),
            "{exporter}: {content}"
        );
        assert!(
            !content.contains("left:20mm;top:80mm;width:40mm"),
            "{exporter}: the child must not repeat the parent origin: {content}"
        );
        // The child really nests inside the parent div (its CSS containing
        // block).
        let body_at = content.find("data-node-id=\"posBody\"").unwrap();
        let note_at = content.find("data-node-id=\"posNote\"").unwrap();
        assert!(body_at < note_at, "{exporter}: {content}");
        assert!(
            !content[body_at..note_at].contains("</div>"),
            "{exporter}: the child must nest inside the parent box: {content}"
        );
    }
}

#[test]
fn razor_keeps_frames_with_alias_scoped_rows() {
    let files = export(&positioned_ir(), "razor", &ExportOptions::default()).unwrap();
    let cshtml = find_file(&files, "Report.cshtml");
    assert!(cshtml.contains("left:0mm;top:8mm;width:90mm;"));
    assert!(cshtml.contains("@foreach (var item in Model.Items)"));
    assert!(cshtml.contains("@item.Sku"));
    assert!(cshtml.contains("left:-1.5mm;"));
}

#[test]
fn liquid_keeps_frames_with_liquid_loops() {
    let files = export(&positioned_ir(), "liquid", &ExportOptions::default()).unwrap();
    let liquid = find_file(&files, "report.liquid");
    assert!(liquid.contains("left:0mm;top:8mm;width:90mm;"));
    assert!(liquid.contains("{% for item in items %}"));
    assert!(liquid.contains("{{item.sku}}"));
    assert!(liquid.contains("left:-1.5mm;"));
}

#[test]
fn vue_keeps_frames_with_v_for_rows() {
    let files = export(&positioned_ir(), "vue", &ExportOptions::default()).unwrap();
    let sfc = find_file(&files, "Report.vue");
    assert!(sfc.contains("left:0mm;top:8mm;width:90mm;"));
    assert!(sfc.contains("v-for=\"(item, itemIndex) in model.items\""));
    assert!(sfc.contains("{{item.sku}}"));
    assert!(sfc.contains("left:-1.5mm;"));
}

#[test]
fn flow_documents_keep_the_flow_template() {
    let mut ir = positioned_ir();
    ir.layout = Layout::Flow;
    ir.schema_version = rpt_core::IR_SCHEMA_VERSION_FLOW.to_string();
    // Strip frames (a flow document carries none).
    fn strip(node: &mut Node) {
        node.frame = None;
        node.role = None;
        node.children.iter_mut().flatten().for_each(strip);
    }
    strip(&mut ir.document);
    ir.validate().unwrap();
    let files = export(&ir, "handlebars", &ExportOptions::default()).unwrap();
    let hbs = find_file(&files, "report.hbs");
    assert!(!hbs.contains("rs-abs"), "flow export must not go absolute");
    assert!(!hbs.contains("rs-row"));
}

// --- Formatted fields (WP6, docs/FORMAT.md §Formatting) ---------------------

/// The positioned fixture with one formatted number field (format engine call)
/// and one unformatted string field (plain binding) in the same row.
fn formatted_ir() -> ProjectIr {
    let mut ir = positioned_ir();
    ir.fields.push(Field {
        path: "item.qty".to_string(),
        kind: FieldType::Number,
        label: None,
        format: Some(FieldFormat::new(FormatKind::Number, "#,##0.00")),
        prompt: None,
        default: None,
        multi: None,
    });
    ir.fields.push(Field {
        path: "item.note".to_string(),
        kind: FieldType::String,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    let row = ir.document.children.as_mut().unwrap().get_mut(1).unwrap();
    row.children.as_mut().unwrap().extend([
        node("qtyField", NodeKind::Field).framed(frame(45.0, 0.0, 40.0, 6.0)),
        node("noteField", NodeKind::Field).framed(frame(45.0, 7.0, 40.0, 6.0)),
    ]);
    ir.bindings.push(Binding {
        node_id: NodeId::new("qtyField").unwrap(),
        field_path: "item.qty".to_string(),
        expr: None,
    });
    ir.bindings.push(Binding {
        node_id: NodeId::new("noteField").unwrap(),
        field_path: "item.note".to_string(),
        expr: None,
    });
    ir.validate().expect("formatted fixture validates");
    ir
}

fn flow_formatted_ir() -> ProjectIr {
    let mut ir = formatted_ir();
    ir.layout = Layout::Flow;
    ir.schema_version = rpt_core::IR_SCHEMA_VERSION_FLOW.to_string();
    fn strip(node: &mut Node) {
        node.frame = None;
        node.role = None;
        node.children.iter_mut().flatten().for_each(strip);
    }
    strip(&mut ir.document);
    ir.validate().unwrap();
    ir
}

#[test]
fn handlebars_emits_the_format_call_for_formatted_fields() {
    let files = export(&formatted_ir(), "handlebars", &ExportOptions::default()).unwrap();
    let hbs = find_file(&files, "report.hbs");
    assert!(
        hbs.contains("{{rs-format \"qtyField\"}}"),
        "the formatted field emits the engine call\n{hbs}"
    );
    assert!(
        hbs.contains("{{item.sku}}") && hbs.contains("{{item.note}}"),
        "unformatted fields keep the plain binding"
    );
    // The flow path emits the same engine call.
    let files = export(
        &flow_formatted_ir(),
        "handlebars",
        &ExportOptions::default(),
    )
    .unwrap();
    let hbs = find_file(&files, "report.hbs");
    assert!(hbs.contains("{{rs-format \"qtyField\"}}"), "{hbs}");
    assert!(hbs.contains("{{item.sku}}"));
}

#[test]
fn razor_emits_the_format_call_for_formatted_fields() {
    let files = export(&formatted_ir(), "razor", &ExportOptions::default()).unwrap();
    let cshtml = find_file(&files, "Report.cshtml");
    assert!(
        cshtml.contains("@Model.Formats[\"qtyField\"]"),
        "the formatted field emits the engine call\n{cshtml}"
    );
    assert!(
        cshtml.contains("@item.Sku") && cshtml.contains("@item.Note"),
        "unformatted fields keep the plain binding"
    );
    let files = export(&flow_formatted_ir(), "razor", &ExportOptions::default()).unwrap();
    let cshtml = find_file(&files, "Report.cshtml");
    assert!(cshtml.contains("@Model.Formats[\"qtyField\"]"), "{cshtml}");
    assert!(cshtml.contains("@item.Sku"));
}

#[test]
fn liquid_emits_the_format_call_for_formatted_fields() {
    let files = export(&formatted_ir(), "liquid", &ExportOptions::default()).unwrap();
    let liquid = find_file(&files, "report.liquid");
    assert!(
        liquid.contains("{{ formats[\"qtyField\"] }}"),
        "the formatted field emits the engine call\n{liquid}"
    );
    assert!(
        liquid.contains("{{item.sku}}") && liquid.contains("{{item.note}}"),
        "unformatted fields keep the plain binding"
    );
    let files = export(&flow_formatted_ir(), "liquid", &ExportOptions::default()).unwrap();
    let liquid = find_file(&files, "report.liquid");
    assert!(liquid.contains("{{ formats[\"qtyField\"] }}"), "{liquid}");
    assert!(liquid.contains("{{item.sku}}"));
}

#[test]
fn vue_emits_the_format_call_for_formatted_fields() {
    let files = export(&formatted_ir(), "vue", &ExportOptions::default()).unwrap();
    let sfc = find_file(&files, "Report.vue");
    assert!(
        sfc.contains("{{ formats[\"qtyField\"] }}"),
        "the formatted field emits the engine call\n{sfc}"
    );
    assert!(
        sfc.contains("{{item.sku}}") && sfc.contains("{{item.note}}"),
        "unformatted fields keep the plain binding"
    );
    // The component declares the formats prop when the report formats fields.
    assert!(sfc.contains("formats: ReportFormats;"));
    assert!(sfc.contains("type ReportFormats = Record<string, string>;"));
    let files = export(&flow_formatted_ir(), "vue", &ExportOptions::default()).unwrap();
    let sfc = find_file(&files, "Report.vue");
    assert!(sfc.contains("{{ formats[\"qtyField\"] }}"), "{sfc}");
    assert!(sfc.contains("{{item.sku}}"));
}
