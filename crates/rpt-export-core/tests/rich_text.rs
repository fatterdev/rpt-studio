// Rich runs across the four exporters (D014 / WP9, docs/FORMAT.md §Runs): the
// shared `runs_to_html` generator emits the same inline HTML in every target —
// `"\n"` runs become `<br>`, styled runs get a `<span>`, plain runs stay
// escaped text. No engine call: the span/br constructs exist in the target.
use rpt_core::*;
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target.
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&ir_with_runs());
}

fn ir_with_runs() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: IR_SCHEMA_VERSION_FLOW.to_string(),
        meta: Meta {
            importer: None,
            name: "rich-text".to_string(),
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
        fields: Vec::new(),
        document: Node::section("root", Vec::new()).unwrap(),
        bindings: Vec::new(),
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    };
    let rich = Node::text("richTitle", "").unwrap().with_runs(vec![
        TextRun::styled(
            "Total: ",
            RunStyle {
                bold: Some(true),
                color: Some("#C00000".to_string()),
                ..RunStyle::default()
            },
        ),
        TextRun::plain("\n"),
        TextRun::plain("acme"),
    ]);
    ir.document.children = Some(vec![rich]);
    ir.validate().expect("runs fixture validates");
    ir
}

fn templates(target: &str) -> String {
    export(&ir_with_runs(), target, &ExportOptions::default())
        .expect("export succeeds")
        .iter()
        .map(|f| f.content.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn handlebars_renders_runs_inline() {
    let hbs = templates("handlebars");
    assert!(hbs.contains("<span style=\"font-weight: 700; color: #C00000\">Total: </span>"));
    assert!(hbs.contains("<br>"));
    assert!(hbs.contains(">acme</p>"), "{hbs}");
}

#[test]
fn razor_renders_runs_inline() {
    let cshtml = templates("razor");
    assert!(cshtml.contains("<span style=\"font-weight: 700; color: #C00000\">Total: </span>"));
    assert!(cshtml.contains("<br>"));
    assert!(cshtml.contains(">acme</p>"), "{cshtml}");
}

#[test]
fn liquid_renders_runs_inline() {
    let liquid = templates("liquid");
    assert!(liquid.contains("<span style=\"font-weight: 700; color: #C00000\">Total: </span>"));
    assert!(liquid.contains("<br>"));
    assert!(liquid.contains(">acme</p>"), "{liquid}");
}

#[test]
fn vue_renders_runs_inline() {
    let sfc = templates("vue");
    assert!(sfc.contains("<span style=\"font-weight: 700; color: #C00000\">Total: </span>"));
    assert!(sfc.contains("<br>"));
    assert!(sfc.contains(">acme</p>"), "{sfc}");
}
