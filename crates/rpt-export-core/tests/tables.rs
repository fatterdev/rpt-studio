// Tables across the four exporters (D014 / WP9, docs/FORMAT.md §Tables): the
// grid renders as a real `<table>` — `colgroup` pins the authored column
// widths, spans and cell styles ride the `td` attributes, and cell children
// speak the surrounding template's syntax (field paths, engine calls).
use rpt_core::*;
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target.
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&ir_with_table());
}

fn ir_with_table() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: IR_SCHEMA_VERSION_FLOW.to_string(),
        meta: Meta {
            importer: None,
            name: "tables".to_string(),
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
        layout: Layout::Flow,
        fields: vec![Field {
            path: "OrderLines.Sku".to_string(),
            kind: FieldType::String,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        }],
        document: Node::section("root", Vec::new()).unwrap(),
        bindings: vec![Binding {
            node_id: NodeId::new("skuField").unwrap(),
            field_path: "OrderLines.Sku".to_string(),
            expr: None,
        }],
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    };
    let table = Node::table(
        "grid",
        TableDef {
            columns: vec![Mm::from_f64(20.0).unwrap(), Mm::from_f64(40.0).unwrap()],
            rows: vec![
                TableRow {
                    cells: vec![TableCell {
                        children: vec![Node::text("headCell", "Sku").unwrap()],
                        col_span: Some(2),
                        row_span: None,
                        style_hints: Some(
                            serde_json::from_value(serde_json::json!({
                                "backgroundColor": "#eef", "bold": true
                            }))
                            .unwrap(),
                        ),
                    }],
                },
                TableRow {
                    cells: vec![
                        TableCell {
                            children: vec![Node::field("skuField").unwrap()],
                            col_span: None,
                            row_span: None,
                            style_hints: None,
                        },
                        TableCell {
                            children: vec![Node::text("noteCell", "note").unwrap()],
                            col_span: None,
                            row_span: None,
                            style_hints: None,
                        },
                    ],
                },
            ],
        },
    )
    .unwrap();
    ir.document.children = Some(vec![table]);
    ir.validate().expect("table fixture validates");
    ir
}

fn templates(target: &str) -> String {
    export(&ir_with_table(), target, &ExportOptions::default())
        .expect("export succeeds")
        .iter()
        .map(|f| f.content.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn handlebars_renders_the_grid_and_cell_content() {
    let hbs = templates("handlebars");
    assert!(
        hbs.contains("<table class=\"rs-table\" data-node-id=\"grid\">"),
        "{hbs}"
    );
    assert!(
        hbs.contains("<colgroup><col style=\"width:20mm\"><col style=\"width:40mm\"></colgroup>")
    );
    assert!(
        hbs.contains("<td colspan=\"2\" style=\"font-weight: 700; background-color: #eef\">"),
        "{hbs}"
    );
    assert!(
        hbs.contains("{{OrderLines.Sku}}"),
        "the cell field speaks the template syntax"
    );
}

#[test]
fn razor_renders_the_grid_and_cell_content() {
    let cshtml = templates("razor");
    assert!(
        cshtml.contains("<table class=\"rs-table\" data-node-id=\"grid\">"),
        "{cshtml}"
    );
    assert!(
        cshtml
            .contains("<colgroup><col style=\"width:20mm\"><col style=\"width:40mm\"></colgroup>")
    );
    assert!(
        cshtml.contains("<td colspan=\"2\" style=\"font-weight: 700; background-color: #eef\">")
    );
    assert!(
        cshtml.contains("@Model.Fields[\"skuField\"]") || cshtml.contains("Model."),
        "{cshtml}"
    );
}

#[test]
fn liquid_renders_the_grid_and_cell_content() {
    let liquid = templates("liquid");
    assert!(
        liquid.contains("<table class=\"rs-table\" data-node-id=\"grid\">"),
        "{liquid}"
    );
    assert!(
        liquid
            .contains("<colgroup><col style=\"width:20mm\"><col style=\"width:40mm\"></colgroup>")
    );
    assert!(
        liquid.contains("<td colspan=\"2\" style=\"font-weight: 700; background-color: #eef\">")
    );
}

#[test]
fn vue_renders_the_grid_and_cell_content() {
    let sfc = templates("vue");
    assert!(
        sfc.contains("<table class=\"rs-table\" data-node-id=\"grid\">"),
        "{sfc}"
    );
    assert!(
        sfc.contains("<colgroup><col style=\"width:20mm\"><col style=\"width:40mm\"></colgroup>")
    );
    assert!(sfc.contains("<td colspan=\"2\" style=\"font-weight: 700; background-color: #eef\">"));
}
