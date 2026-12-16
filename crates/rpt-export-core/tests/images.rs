// Images across the four exporters (D014 / WP9, docs/FORMAT.md §Images): the
// data URI embeds the media inline from `assets[]` — a static template stays
// self-contained; a placement without data emits the comment + empty
// box (`<img>` without `src`).
use rpt_core::*;
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target.
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&ir_with_images());
}

fn ir_with_images() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: IR_SCHEMA_VERSION_FLOW.to_string(),
        meta: Meta {
            importer: None,
            name: "images".to_string(),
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
        assets: vec![Asset {
            id: "img-001122334455".to_string(),
            media_type: "image/png".to_string(),
            data_base64: "aGVsbG8=".to_string(),
        }],
    };
    let with_data = Node::image("logo", Some("img-001122334455".to_string())).unwrap();
    ir.document.children = Some(vec![with_data]);
    ir.validate().expect("images fixture validates");
    ir
}

/// D018 / CE5: an image without a source is a missing optional value — the
/// export succeeds and keeps the placement as an empty box (no invented bytes).
#[test]
fn image_without_source_renders_empty() {
    let mut ir = ir_with_images();
    ir.document
        .children
        .as_mut()
        .expect("children")
        .push(Node::image("emptyPic", None).unwrap());
    ir.validate().expect("fixture validates");
    let result = export(&ir, "handlebars", &ExportOptions::default()).expect("request is valid");
    assert!(result.ok, "{:?}", result.errors);
    let hbs = result
        .iter()
        .find(|f| f.path == "report.hbs")
        .expect("template")
        .content
        .clone();
    assert!(hbs.contains("data-node-id=\"emptyPic\""));
    assert!(hbs.contains("rs-image--empty"));
    assert!(result.warnings.iter().all(|d| d.code != "image.asset"));
}

fn templates(target: &str) -> String {
    export(&ir_with_images(), target, &ExportOptions::default())
        .expect("export succeeds")
        .iter()
        .map(|f| f.content.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn handlebars_embeds_data_uris() {
    let hbs = templates("handlebars");
    assert!(
        hbs.contains(
            "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,aGVsbG8=\">"
        ),
        "{hbs}"
    );
}

#[test]
fn razor_embeds_data_uris() {
    let cshtml = templates("razor");
    assert!(
        cshtml.contains(
            "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,aGVsbG8=\">"
        ),
        "{cshtml}"
    );
}

#[test]
fn liquid_embeds_data_uris() {
    let liquid = templates("liquid");
    assert!(
        liquid.contains(
            "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,aGVsbG8=\">"
        ),
        "{liquid}"
    );
}

#[test]
fn vue_embeds_data_uris() {
    let sfc = templates("vue");
    assert!(
        sfc.contains(
            "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,aGVsbG8=\">"
        ),
        "{sfc}"
    );
}
