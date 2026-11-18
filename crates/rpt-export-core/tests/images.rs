// Images across the four exporters (D014 / WP9, docs/FORMAT.md §Images): the
// data URI embeds the media inline from `assets[]` — a static template stays
// self-contained; a placement without data emits the honest comment + empty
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
    let without_data = Node::image("emptyPic", None).unwrap();
    ir.document.children = Some(vec![with_data, without_data]);
    ir.validate().expect("images fixture validates");
    ir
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
fn handlebars_embeds_data_uris_and_honest_empty_boxes() {
    let hbs = templates("handlebars");
    assert!(
        hbs.contains(
            "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,aGVsbG8=\">"
        ),
        "{hbs}"
    );
    assert!(hbs.contains(
        "<!-- rpt-studio: image \"emptyPic\" carries no asset data; the box renders empty -->"
    ));
    assert!(hbs.contains("<img class=\"rs-image\" data-node-id=\"emptyPic\">"));
}

#[test]
fn razor_embeds_data_uris_and_honest_empty_boxes() {
    let cshtml = templates("razor");
    assert!(
        cshtml.contains(
            "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,aGVsbG8=\">"
        ),
        "{cshtml}"
    );
    assert!(cshtml.contains("<img class=\"rs-image\" data-node-id=\"emptyPic\">"));
}

#[test]
fn liquid_embeds_data_uris_and_honest_empty_boxes() {
    let liquid = templates("liquid");
    assert!(
        liquid.contains(
            "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,aGVsbG8=\">"
        ),
        "{liquid}"
    );
    assert!(liquid.contains("<img class=\"rs-image\" data-node-id=\"emptyPic\">"));
}

#[test]
fn vue_embeds_data_uris_and_honest_empty_boxes() {
    let sfc = templates("vue");
    assert!(
        sfc.contains(
            "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,aGVsbG8=\">"
        ),
        "{sfc}"
    );
    assert!(sfc.contains("<img class=\"rs-image\" data-node-id=\"emptyPic\">"));
}
