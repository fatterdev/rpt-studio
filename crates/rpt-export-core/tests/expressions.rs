// WP5 (D014) acceptance (b): exported HTML contains no source formula string
// for lowered bindings — the four exporters emit the engine call, never a
// shortened formula.
use rpt_core::{
    Binding, CustomSize, Expr, Field, FieldType, Layout, Margins, Meta, Mm, Node, NodeId, NodeKind,
    PageSetup, PageSize, ProjectIr,
};
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target.
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&ir_with_script());
}

const SCRIPT: &str = "to_upper(field(\"name\")) + \" (\" + len(field(\"name\")) + \")\"";

fn ir_with_script() -> ProjectIr {
    let ir = ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_FLOW.to_string(),
        meta: Meta {
            importer: None,
            name: "export-expressions".to_string(),
            description: None,
        },
        page_setup: PageSetup {
            size: PageSize::Custom(CustomSize {
                width: Mm::from_i64(210).unwrap(),
                height: Mm::from_i64(297).unwrap(),
            }),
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
            path: "name".to_string(),
            kind: FieldType::String,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        }],
        document: Node {
            id: NodeId::new("root").unwrap(),
            kind: NodeKind::Section,
            text: None,
            children: Some(vec![Node::field("fx").unwrap()]),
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
        },
        bindings: vec![Binding {
            node_id: NodeId::new("fx").unwrap(),
            field_path: String::new(),
            expr: Some(Expr {
                lang: "rhai".to_string(),
                source: SCRIPT.to_string(),
            }),
        }],
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    };
    ir.validate().expect("fixture validates");
    ir
}

fn exported(target: &str) -> String {
    let ir = ir_with_script();
    let files = export(&ir, target, &ExportOptions::default()).expect("export succeeds");
    files
        .iter()
        .filter(|f| {
            f.path.ends_with(".hbs")
                || f.path.ends_with(".cshtml")
                || f.path.ends_with(".liquid")
                || f.path.ends_with(".vue")
        })
        .map(|f| f.content.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn exported_templates_never_carry_the_source_formula() {
    for target in ["handlebars", "razor", "liquid", "vue"] {
        let out = exported(target);
        // The source formula string never appears (no shortened formula, no
        // verbatim script).
        assert!(
            !out.contains("to_upper("),
            "{target}: the source formula leaked into the template\n{out}"
        );
        assert!(
            !out.contains("len(field"),
            "{target}: the source formula leaked into the template\n{out}"
        );
        // The engine call is there instead (one per exporter idiom).
        let expected = match target {
            "handlebars" => "{{rs-expr \"fx\"}}",
            "razor" => "@Model.Expressions[\"fx\"]",
            "liquid" => "{{ expressions[\"fx\"] }}",
            _ => "{{ expressions[\"fx\"] }}",
        };
        assert!(
            out.contains(expected),
            "{target}: missing {expected}\n{out}"
        );
    }
}
