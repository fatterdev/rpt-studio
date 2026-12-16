//! PR3 layout behavior tokens in the exporters (docs/FORMAT.md §Layout
//! behavior tokens): the shared CSS generator emits the closed drop-shadow and
//! corner-radius declarations; the positioned export carries the rotation, the
//! grow-to-fit leaf height and the statically grown container height.

use rpt_core::{
    Binding, Frame, Layout, Margins, Meta, Mm, MmSigned, Node, NodeId, NodeKind, NodeStyle,
    PageSetup, PageSize, PresetSize, ProjectIr,
};
use rpt_export_core::css::{SHADOW_ALPHA, SHADOW_OFFSET_MM, rotation_css, style_hints_to_css};
use rpt_export_core::{ExportOptions, export};

fn frame(x: f64, y: f64, w: f64, h: f64) -> Frame {
    Frame::new(
        MmSigned::from_f64(x).unwrap(),
        MmSigned::from_f64(y).unwrap(),
        Mm::from_f64(w).unwrap(),
        Mm::from_f64(h).unwrap(),
    )
}

fn style(value: serde_json::Value) -> Option<NodeStyle> {
    Some(serde_json::from_value(value).expect("style reads"))
}

fn node(id: &str, kind: NodeKind) -> Node {
    Node {
        id: NodeId::new(id).expect("node id"),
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
    fn with_text(self, text: &str) -> Self;
}

impl NodeEdit for Node {
    fn with_text(mut self, text: &str) -> Self {
        self.text = Some(text.to_string());
        self
    }
}

fn token_ir() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            name: "Layout tokens".to_string(),
            description: None,
            importer: None,
        },
        page_setup: PageSetup {
            size: PageSize::Preset(PresetSize::A4),
            margins: Margins {
                top: Mm::from_i64(10).unwrap(),
                right: Mm::from_i64(10).unwrap(),
                bottom: Mm::from_i64(10).unwrap(),
                left: Mm::from_i64(10).unwrap(),
            },
            columns: None,
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
        },
        layout: Layout::Positioned,
        fields: Vec::new(),
        document: node("root", NodeKind::Section).framed(frame(0.0, 0.0, 190.0, 100.0)),
        bindings: vec![Binding {
            node_id: NodeId::new("growField").unwrap(),
            field_path: "customer.name".to_string(),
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
    let mut grow = node("growField", NodeKind::Field).framed(frame(0.0, 0.0, 60.0, 6.0));
    grow.style_hints = style(serde_json::json!({ "canGrow": true }));
    let mut rotated = node("rotated", NodeKind::Text).framed(frame(70.0, 0.0, 10.0, 30.0));
    rotated.text = Some("SIDE".to_string());
    rotated.style_hints = style(serde_json::json!({ "textRotation": 90 }));
    let mut boxed = node("boxed", NodeKind::Text).framed(frame(0.0, 10.0, 40.0, 8.0));
    boxed.text = Some("BOX".to_string());
    boxed.style_hints = style(serde_json::json!({
        "dropShadow": true,
        "cornerRadius": 3
    }));
    // A growable container: the child extends to y 10 + 20 = 30 mm, beyond the
    // authored 10 mm frame — the export carries the grown height.
    let mut grow_section =
        node("growSection", NodeKind::Section).framed(frame(0.0, 20.0, 90.0, 10.0));
    grow_section.style_hints = style(serde_json::json!({ "canGrow": true }));
    let child = node("inner", NodeKind::Text)
        .framed(frame(0.0, 10.0, 40.0, 20.0))
        .with_text("inner");
    grow_section.children = Some(vec![child]);
    ir.document.children = Some(vec![grow, rotated, boxed, grow_section]);
    ir
}

fn find_file(files: &[rpt_export_core::ExportedFile], path: &str) -> String {
    files
        .iter()
        .find(|file| file.path == path)
        .unwrap_or_else(|| panic!("missing {path}"))
        .content
        .clone()
}

fn tag_of<'a>(html: &'a str, id: &str) -> &'a str {
    let marker = format!("data-node-id=\"{id}\"");
    let at = html.find(&marker).unwrap_or_else(|| panic!("no {id}"));
    let start = html[..at].rfind('<').unwrap_or(at);
    let end = html[start..].find('>').map(|i| start + i + 1).unwrap();
    &html[start..end]
}

#[test]
fn css_generator_emits_the_closed_tokens() {
    let style: NodeStyle = serde_json::from_value(serde_json::json!({
        "dropShadow": true,
        "cornerRadius": 2.5
    }))
    .expect("tokens read");
    let css = style_hints_to_css(Some(&style));
    assert!(
        css.contains("box-shadow: 1.5mm 1.5mm 0 rgba(0,0,0,0.35)"),
        "{css}"
    );
    assert!(css.contains("border-radius: 2.5mm"), "{css}");
    assert_eq!(SHADOW_OFFSET_MM, 1.5);
    assert_eq!(SHADOW_ALPHA, 0.35);

    assert_eq!(rotation_css(0, 10.0, 40.0), "");
    let ccw = rotation_css(90, 10.0, 40.0);
    assert!(ccw.contains("width:40mm;height:10mm"), "{ccw}");
    assert!(ccw.contains("rotate(-90deg)"), "{ccw}");
    let cw = rotation_css(270, 10.0, 40.0);
    assert!(cw.contains("width:40mm;height:10mm"), "{cw}");
    assert!(cw.contains("rotate(90deg)"), "{cw}");
    assert!(rotation_css(180, 10.0, 40.0).contains("rotate(180deg)"));
}

#[test]
fn positioned_export_carries_the_tokens() {
    let ir = token_ir();
    ir.validate().expect("the token fixture validates");
    let files = export(&ir, "handlebars", &ExportOptions::default()).expect("exports");
    let html = find_file(&files, "report.hbs");

    let grow = tag_of(&html, "growField");
    assert!(grow.contains("height:auto"), "{grow}");
    assert!(!grow.contains("height:6mm"), "{grow}");

    let rotated = tag_of(&html, "rotated");
    assert!(rotated.contains("rotate(-90deg)"), "{rotated}");
    assert!(rotated.contains("width:30mm"), "{rotated}");

    let boxed = tag_of(&html, "boxed");
    assert!(
        boxed.contains("box-shadow: 1.5mm 1.5mm 0 rgba(0,0,0,0.35)"),
        "{boxed}"
    );
    assert!(boxed.contains("border-radius: 3mm"), "{boxed}");

    let grow_section = tag_of(&html, "growSection");
    assert!(grow_section.contains("height:30mm"), "{grow_section}");
}
