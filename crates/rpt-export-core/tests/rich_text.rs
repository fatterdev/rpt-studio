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

// PR2 (docs/FORMAT.md §Runs): paragraph line spacing/indents and inline field
// references keep the flow — one text node, block paragraph wrappers, and the
// target's engine call for every dynamic run keyed by `<nodeId>#<runIndex>`.
fn ir_with_paragraphs_and_inline_fields() -> ProjectIr {
    let mut ir = ir_with_runs();
    let rich = Node::rich(
        "richTitle",
        vec![
            TextRun::plain("Total: ")
                .with_paragraph(rpt_core::ParagraphStyle {
                    line_spacing: Some(rpt_core::LineSpacing {
                        multiple: Some(1.5),
                        exact: None,
                    }),
                    indent: Some(rpt_core::ParagraphIndent {
                        left: Some(Mm::from_i64(4).unwrap()),
                        right: None,
                        first_line: Some(rpt_core::MmSigned::from_i64(-2)),
                    }),
                })
                .with_style(RunStyle {
                    strike: Some(true),
                    letter_spacing: Some(0.3),
                    ..RunStyle::default()
                }),
            TextRun::field("order.total"),
            TextRun::plain("\n"),
            TextRun::script(rpt_core::Expr {
                lang: "rhai".to_string(),
                source: "field(\"order.qty\") * 2.0".to_string(),
            }),
        ],
    )
    .unwrap();
    ir.document.children = Some(vec![rich]);
    ir.validate().expect("the PR2 fixture validates");
    ir
}

fn paragraph_templates(target: &str) -> String {
    export(
        &ir_with_paragraphs_and_inline_fields(),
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
fn paragraphs_and_inline_fields_survive_v1_v2_migration() {
    common::assert_v1_v2_parity(&ir_with_paragraphs_and_inline_fields());
}

#[test]
fn paragraphs_and_inline_fields_emit_the_target_engine_calls() {
    let cases = [
        ("handlebars", "{{rs-run \"richTitle#1\"}}"),
        ("liquid", "{{ runs[\"richTitle#1\"] }}"),
        ("razor", "@Model.Runs[\"richTitle#1\"]"),
        ("vue", "{{ runs['richTitle#1'] }}"),
    ];
    for (target, call) in cases {
        let out = paragraph_templates(target);
        assert!(
            out.contains("<span class=\"rs-paragraph\" style=\"display: block; line-height: 1.5; margin-left: 4mm; text-indent: -2mm\">"),
            "{target}: paragraph wrapper missing\n{out}"
        );
        assert!(
            out.contains("<span style=\"text-decoration: line-through; letter-spacing: 0.3mm\">Total: </span>"),
            "{target}: run style missing\n{out}"
        );
        assert!(
            out.contains(call),
            "{target}: dynamic run call missing\n{out}"
        );
        // The literal/dynamic flow stays inside one paragraph: no `<br>` and
        // no separate node between "Total: " and the field slot.
        let paragraph = out
            .split("<span class=\"rs-paragraph\"")
            .nth(1)
            .expect("paragraph wrapper");
        assert!(paragraph.contains("Total: "), "{target}");
        assert!(paragraph.contains(call), "{target}");
    }
}

#[test]
fn dynamic_runs_are_documented_in_the_model_dictionaries() {
    let hbs = paragraph_templates("handlebars");
    assert!(hbs.contains("rs-run"), "{hbs}");
    let razor = paragraph_templates("razor");
    assert!(
        razor.contains("public Dictionary<string, object> Runs { get; set; } = new();"),
        "{razor}"
    );
    let vue = paragraph_templates("vue");
    assert!(
        vue.contains("type ReportRuns = Record<string, unknown>;"),
        "{vue}"
    );
    assert!(vue.contains("runs: ReportRuns;"), "{vue}");
}
