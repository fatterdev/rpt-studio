// Checkbox across the four exporters (D014 / WP10, docs/FORMAT.md §Checkbox):
// the native `<input type="checkbox">` with the target's truthiness conditional
// over the value binding — never a rendered "true"/"false" string, never an
// invented SVG.
use rpt_core::*;
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target.
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&ir_with_checkboxes());
}

fn ir_with_checkboxes() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: IR_SCHEMA_VERSION_FLOW.to_string(),
        meta: Meta {
            importer: None,
            name: "checkboxes".to_string(),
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
            path: "OrderLines.Paid".to_string(),
            kind: FieldType::Boolean,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        }],
        document: Node::section("root", Vec::new()).unwrap(),
        bindings: vec![
            Binding {
                node_id: NodeId::new("paidBox").unwrap(),
                field_path: "OrderLines.Paid".to_string(),
                expr: None,
            },
            Binding {
                node_id: NodeId::new("flagBox").unwrap(),
                field_path: String::new(),
                expr: Some(Expr {
                    lang: "rhai".to_string(),
                    source: "true".to_string(),
                }),
            },
        ],
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    };
    ir.document.children = Some(vec![
        Node::checkbox("paidBox").unwrap(),
        Node::checkbox("flagBox").unwrap(),
        Node::checkbox("unboundBox").unwrap(),
    ]);
    ir.validate().expect("checkbox fixture validates");
    ir
}

fn templates(target: &str) -> String {
    export(&ir_with_checkboxes(), target, &ExportOptions::default())
        .expect("export succeeds")
        .iter()
        .map(|f| f.content.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

fn checkbox_input<'a>(html: &'a str, id: &str) -> &'a str {
    html.split('\n')
        .find(|l| l.contains(&format!("data-node-id=\"{id}\"")) && l.contains("type=\"checkbox\""))
        .expect("the checkbox input renders")
}

#[test]
fn handlebars_emits_the_truthiness_conditional() {
    let hbs = templates("handlebars");
    assert!(
        checkbox_input(&hbs, "paidBox").contains("{{#if OrderLines.Paid}}checked{{/if}}"),
        "{hbs}"
    );
    assert!(
        checkbox_input(&hbs, "flagBox").contains("{{#if (rs-expr \"flagBox\")}}checked{{/if}}"),
        "the script binding speaks the engine call, {hbs}"
    );
    assert!(
        hbs.contains("<!-- rpt-studio: checkbox \"unboundBox\" is not bound to a data field -->"),
        "{hbs}"
    );
    assert!(
        !checkbox_input(&hbs, "unboundBox").contains("checked"),
        "an unbound box is honest unchecked, {hbs}"
    );
}

#[test]
fn razor_emits_the_truthiness_ternary() {
    let razor = templates("razor");
    assert!(
        checkbox_input(&razor, "paidBox")
            .contains("@(Model.OrderLines.Paid is true ? \" checked\" : \"\")"),
        "{razor}"
    );
    assert!(
        checkbox_input(&razor, "flagBox")
            .contains("@(Model.Expressions[\"flagBox\"] is true ? \" checked\" : \"\")"),
        "{razor}"
    );
    assert!(
        razor.contains("@* rpt-studio: checkbox \"unboundBox\" is not bound to a data field *@"),
        "{razor}"
    );
}

#[test]
fn liquid_emits_the_if_tag() {
    let liquid = templates("liquid");
    assert!(
        checkbox_input(&liquid, "paidBox").contains("{% if OrderLines.Paid %} checked{% endif %}"),
        "{liquid}"
    );
    assert!(
        checkbox_input(&liquid, "flagBox")
            .contains("{% if expressions[\"flagBox\"] %} checked{% endif %}"),
        "{liquid}"
    );
    assert!(
        liquid
            .contains("<!-- rpt-studio: checkbox \"unboundBox\" is not bound to a data field -->"),
        "{liquid}"
    );
}

#[test]
fn vue_emits_the_checked_binding() {
    let vue = templates("vue");
    assert!(
        checkbox_input(&vue, "paidBox").contains(":checked=\"model.OrderLines.Paid\""),
        "{vue}"
    );
    assert!(
        checkbox_input(&vue, "flagBox").contains(":checked=\"expressions['flagBox']\""),
        "{vue}"
    );
    assert!(
        vue.contains("<!-- rpt-studio: checkbox \"unboundBox\" is not bound to a data field -->"),
        "{vue}"
    );
}
