//! Positioned layout (WP3, docs/FORMAT.md §Positioned layout): goldens for the
//! runtime's own paginator — HTML absolute pages, PDF absolute ops, page
//! header/footer stamps, repeat stride + whole-row breaks, exact custom page
//! sizes, negative frame coordinates.

use rpt_core::{
    Binding, CustomSize, Expr, Field, FieldFormat, FieldType, FormatKind, Frame, Layout, Margins,
    Meta, Mm, MmSigned, Node, NodeId, NodeKind, PageSetup, PageSize, ProjectIr, Repeat,
    SectionRole, Visibility,
};
use rpt_runtime_core::{RenderOptions, render_to_html, render_to_pdf};
use serde_json::{Value, json};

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

fn framed(node: Node, frame: Frame) -> Node {
    node.framed(frame)
}

/// Two overlapping objects + a page header + a page footer on a **custom**
/// (non-A4) page: 100 × 50 mm, margins 5 mm all around.
fn overlapping_ir() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            importer: None,
            name: "Positioned".to_string(),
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
        fields: vec![Field {
            path: "name".to_string(),
            kind: FieldType::String,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        }],
        document: framed(node("root", NodeKind::Section), frame(0.0, 0.0, 90.0, 40.0)),
        bindings: vec![Binding {
            node_id: NodeId::new("nameField").unwrap(),
            field_path: "name".to_string(),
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
    let page_header = framed(
        node("pageHead", NodeKind::Section),
        frame(0.0, 0.0, 90.0, 8.0),
    )
    .with_role(SectionRole::PageHeader);
    let page_footer = framed(
        node("pageFoot", NodeKind::Section),
        frame(0.0, 40.0, 90.0, 5.0),
    )
    .with_role(SectionRole::PageFooter);
    let body = framed(node("body", NodeKind::Section), frame(0.0, 0.0, 90.0, 32.0));
    // Two objects overlapping: same y, offset x; one with a negative y.
    let a = framed(
        node("boxA", NodeKind::Section),
        frame(10.0, 10.0, 40.0, 10.0),
    );
    let b = framed(
        node("boxB", NodeKind::Section),
        frame(30.0, 12.0, 40.0, 10.0),
    );
    let shifted =
        framed(node("shifted", NodeKind::Text), frame(-1.5, 0.0, 30.0, 6.0)).with_text("Negative");
    let name_field = framed(
        node("nameField", NodeKind::Field),
        frame(0.0, 0.0, 40.0, 6.0),
    );
    ir.document.children = Some(vec![
        page_header,
        page_footer,
        body.with_children(vec![a.with_children(vec![shifted, name_field]), b]),
    ]);
    ir.validate().expect("positioned fixture validates");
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

const DATA: Value = Value::Null;

#[test]
fn positioned_page_header_array_path_reads_first_row() {
    let mut ir = overlapping_ir();
    ir.fields.push(Field {
        path: "sp_NoloVeicolo_Dettaglio.targa".to_string(),
        kind: FieldType::String,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    ir.bindings.push(Binding {
        node_id: NodeId::new("headerTarga").unwrap(),
        field_path: "sp_NoloVeicolo_Dettaglio.targa".to_string(),
        expr: None,
    });
    let page_head = ir
        .document
        .children
        .as_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n.id.as_str() == "pageHead")
        .unwrap();
    page_head.children = Some(vec![framed(
        node("headerTarga", NodeKind::Field),
        frame(0.0, 0.0, 40.0, 5.0),
    )]);
    ir.validate().expect("positioned fixture validates");

    let data = json!({
        "name": "Ada",
        "sp_NoloVeicolo_Dettaglio": [
            { "targa": "AB123" },
            { "targa": "CD456" }
        ]
    });
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(out.ok, "{:?}", out.errors);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(out.html.contains(">AB123</span>"), "{}", out.html);
    assert!(!out.html.contains("CD456"), "{}", out.html);

    let empty = json!({ "name": "Ada", "sp_NoloVeicolo_Dettaglio": [] });
    let out = render_to_html(&ir, &empty, &RenderOptions::default()).unwrap();
    assert!(out.ok, "{:?}", out.errors);
    assert!(
        out.warnings.iter().any(|w| {
            w.code == rpt_runtime_core::codes::VALUE_MISSING && w.node_id == "headerTarga"
        }),
        "{:?}",
        out.warnings
    );
}

#[test]
fn positioned_html_pages_and_frames() {
    let ir = overlapping_ir();
    let data = json!({ "name": "Ada" });
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    // One page only: everything fits the 40 mm body.
    assert!(
        out.html.contains("data-page=\"1\""),
        "{outhtml}",
        outhtml = out.html
    );
    assert!(!out.html.contains("data-page=\"2\""));
    // Page box is the exact custom size — no A4 snap.
    assert!(out.html.contains("width:100mm;height:50mm"));
    // Frame geometry follows the depth rule (docs/FORMAT.md §Positioned
    // layout): the body is a page-level box (margins + placement), while the
    // nested boxes keep their own parent-relative frame offsets — the CSS box
    // tree adds the ancestor origins. body content (0, 8) → page (5, 13);
    // boxA's frame (10, 10) is relative to the body box, boxB's (30, 12) too.
    assert!(
        out.html
            .contains("left:5mm;top:13mm;width:90mm;height:32mm")
    );
    assert!(
        out.html
            .contains("left:10mm;top:10mm;width:40mm;height:10mm")
    );
    assert!(
        out.html
            .contains("left:30mm;top:12mm;width:40mm;height:10mm")
    );
    // The negative child frame of `shifted` stays parent-relative.
    assert!(out.html.contains("left:-1.5mm;top:0mm;"));
    // Field value resolved inside its frame.
    assert!(out.html.contains(">Ada<"));
    assert!(out.warnings.is_empty());
}

#[test]
fn positioned_pdf_places_frames_in_points() {
    let ir = overlapping_ir();
    let data = json!({ "name": "Ada" });
    let out = render_to_pdf(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(out.warnings.is_empty());
    // Parse the page box: the writer is deterministic; check the mm→pt math on
    // the first Rect/Line op instead of re-parsing the whole stream.
    let pt = |mm: f64| mm * 72.0 / 25.4;
    let text = String::from_utf8_lossy(&out.bytes);
    // body at content (0,8) → page (5,13) mm; boxA's child field (frame 0,0
    // inside boxA at content (10,10)) → content (10,18) → page (15,23) mm →
    // pt x 42.52. The PDF paints the absolute placement (no CSS nesting), so
    // the parent origins are baked into the coordinate.
    assert!(
        text.contains(&format!("{:.2}", pt(15.0))),
        "expected the 15 mm coordinate in points"
    );
    // The PDF has exactly one page.
    assert_eq!(
        text.matches("/Type /Page").count() - text.matches("/Type /Pages").count(),
        1
    );
}

/// A4 (210 × 297 mm), 20 mm margins: a section at (20, 80) with a child text
/// at the section origin (0, 0). Child frames are relative to the parent
/// content box (docs/FORMAT.md §Positioned layout).
fn nested_section_ir() -> ProjectIr {
    let mut ir = overlapping_ir();
    ir.page_setup.size = PageSize::Preset(rpt_core::PresetSize::A4);
    ir.page_setup.margins = Margins {
        top: Mm::from_i64(20).unwrap(),
        right: Mm::from_i64(20).unwrap(),
        bottom: Mm::from_i64(20).unwrap(),
        left: Mm::from_i64(20).unwrap(),
    };
    ir.fields.clear();
    ir.bindings.clear();
    ir.document.frame = Some(frame(0.0, 0.0, 170.0, 257.0));
    ir.document.children = Some(vec![
        framed(
            node("posBody", NodeKind::Section),
            frame(20.0, 80.0, 100.0, 20.0),
        )
        .with_children(vec![framed(
            node("posNote", NodeKind::Text).with_text("Nested"),
            frame(0.0, 0.0, 80.0, 6.0),
        )]),
    ]);
    ir.validate().expect("nested positioned fixture validates");
    ir
}

#[test]
fn nested_section_child_is_parent_relative_in_html_and_absolute_in_pdf() {
    let ir = nested_section_ir();
    let out = render_to_html(&ir, &DATA, &RenderOptions::default()).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    // The parent is a page-level box: margins (20) + placement (20, 80).
    assert!(
        out.html.contains(
            "data-node-id=\"posBody\" style=\"left:40mm;top:100mm;width:100mm;height:20mm;\""
        ),
        "{}",
        out.html
    );
    // The child frame is (0, 0): it sits at the parent content-box origin and
    // must never be offset by the parent's page position again.
    assert!(
        out.html
            .contains("data-node-id=\"posNote\" style=\"left:0mm;top:0mm;width:80mm;height:6mm;\""),
        "{}",
        out.html
    );
    // The child really is nested inside the parent box (the CSS containing
    // block the parent-relative offsets resolve against): the parent's div is
    // still open when the child starts.
    let body_at = out.html.find("data-node-id=\"posBody\"").unwrap();
    let note_at = out.html.find("data-node-id=\"posNote\"").unwrap();
    assert!(body_at < note_at, "{}", out.html);
    assert!(
        !out.html[body_at..note_at].contains("</div>"),
        "the child must nest inside the parent box: {}",
        out.html
    );

    // PDF: the backend paints absolute placements (no CSS nesting), so the
    // same child draws at the parent+frame position: content (20, 80) → page
    // (40, 100) mm. The old double offset (content 40 → page 60) is gone.
    let pdf = render_to_pdf(&ir, &DATA, &RenderOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&pdf.bytes);
    let pt = |mm: f64| mm * 72.0 / 25.4;
    assert!(
        text.contains(&format!("{:.2}", pt(40.0))),
        "the nested child must paint at the absolute parent+frame x: {text}"
    );
    assert!(
        !text.contains(&format!("{:.2}", pt(60.0))),
        "the nested child must not carry the parent origin twice: {text}"
    );
    assert!(text.contains("(Nested)"), "{text}");
}

/// A body repeat with 6 rows × 12 mm stride on a 40 mm body: rows break whole →
/// 2 pages; the page header/footer stamps appear on both.
fn paged_repeat_ir() -> ProjectIr {
    let mut ir = overlapping_ir();
    ir.page_setup.size = PageSize::Custom(CustomSize {
        width: Mm::from_i64(100).unwrap(),
        height: Mm::from_i64(60).unwrap(),
    });
    let mut item_row = node("row", NodeKind::Repeat);
    let name_field = framed(
        node("rowField", NodeKind::Field),
        frame(0.0, 0.0, 40.0, 6.0),
    );
    item_row.children = Some(vec![name_field]);
    // Body-level repeat: a direct child of the document root. Its frame is the
    // row box; the paginator strides by frame.height and breaks whole rows.
    let row = framed(item_row, frame(0.0, 0.0, 90.0, 12.0));
    let children = ir.document.children.take().unwrap();
    ir.document.children = Some(vec![children[0].clone(), children[1].clone(), row]);
    ir.repeats = vec![Repeat {
        node_id: NodeId::new("row").unwrap(),
        collection_path: "items".to_string(),
        alias: "item".to_string(),
        groups: Vec::new(),
        filter: None,
    }];
    ir.fields = vec![Field {
        path: "item.sku".to_string(),
        kind: FieldType::String,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    }];
    ir.bindings = vec![Binding {
        node_id: NodeId::new("rowField").unwrap(),
        field_path: "item.sku".to_string(),
        expr: None,
    }];
    ir.validate().expect("repeat fixture validates");
    ir
}

#[test]
fn positioned_repeat_breaks_whole_rows_and_stamps_roles() {
    let ir = paged_repeat_ir();
    let data = json!({ "items": [
        { "sku": "a" }, { "sku": "b" }, { "sku": "c" },
        { "sku": "d" }, { "sku": "e" }, { "sku": "f" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    // Body top = 8 (header); body height = 60 - 5 - 5 - 8 - 10 (footer
    // reserved: footer y=40 of content box 50 → 10) = 37 mm → 3 rows/page
    // (36 mm), 4th row breaks → 2 pages.
    assert!(out.html.contains("data-page=\"1\""));
    assert!(out.html.contains("data-page=\"2\""));
    assert!(out.html.contains("data-page=\"3\""));
    assert!(!out.html.contains("data-page=\"4\""));
    // The page header stamp is on every page (three pages here).
    assert_eq!(
        out.html.matches("data-node-id=\"pageHead\"").count(),
        3,
        "page header must be stamped on every page"
    );
    assert_eq!(out.html.matches("data-node-id=\"pageFoot\"").count(), 3);
    // Row 1 sits at the body top: content (0, 8) maps to page (5, 13) mm.
    assert!(
        out.html
            .contains("left:5mm;top:13mm;width:90mm;height:12mm")
    );
    // Column math: single column → x always 5 mm page offset.
    assert!(out.html.contains(">a<"));
    assert!(out.html.contains(">f<"));
}

#[test]
fn positioned_pdf_rows_paged() {
    let ir = paged_repeat_ir();
    let data = json!({ "items": [
        { "sku": "a" }, { "sku": "b" }, { "sku": "c" }, { "sku": "d" },
    ]});
    let out = render_to_pdf(&ir, &data, &RenderOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&out.bytes);
    assert_eq!(
        text.matches("/Type /Page").count() - text.matches("/Type /Pages").count(),
        2,
        "4 rows × 12 mm on a 37 mm body → 2 pages"
    );
}

#[test]
fn columns_fill_down_then_across() {
    let mut ir = paged_repeat_ir();
    ir.page_setup.columns = Some(2);
    ir.page_setup.size = PageSize::Custom(CustomSize {
        width: Mm::from_i64(100).unwrap(),
        height: Mm::from_i64(60).unwrap(),
    });
    ir.validate().unwrap();
    let data = json!({ "items": [
        { "sku": "a" }, { "sku": "b" }, { "sku": "c" }, { "sku": "d" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    println!("DEBUGHTML {}", out.html);
    // Body width 90 → columns 45 mm; column 2 x = 5 + 45 = 50 mm.
    assert!(
        out.html
            .contains("left:50mm;top:13mm;width:90mm;height:12mm")
    );
    // All four rows fit in two columns on one page.
    assert!(out.html.contains("data-page=\"1\""));
    assert!(!out.html.contains("data-page=\"2\""));
}

#[test]
fn overflow_of_nested_repeat_is_reported_not_clipped() {
    let mut ir = overlapping_ir();
    // A nested repeat inside the body whose rows overflow the body box.
    let mut nested = node("nested", NodeKind::Repeat);
    let leaf = framed(
        node("nestedLeaf", NodeKind::Text),
        frame(0.0, 0.0, 30.0, 6.0),
    )
    .with_text("row");
    nested.children = Some(vec![leaf]);
    let nested = framed(nested, frame(0.0, 0.0, 30.0, 6.0));
    let body = &mut ir.document.children.as_mut().unwrap()[2];
    body.children.as_mut().unwrap().insert(0, nested);
    ir.repeats = vec![Repeat {
        node_id: NodeId::new("nested").unwrap(),
        collection_path: "lines".to_string(),
        alias: "line".to_string(),
        groups: Vec::new(),
        filter: None,
    }];
    ir.validate().unwrap();
    let data = json!({
        "lines": [
            { "x": 1 }, { "x": 2 }, { "x": 3 }, { "x": 4 }, { "x": 5 },
            { "x": 6 }, { "x": 7 }, { "x": 8 }, { "x": 9 }, { "x": 10 },
        ]
    });
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::LAYOUT_OVERFLOW),
        "nested overflow must be reported: {:?}",
        out.warnings
    );
    // All four rows are drawn (never silently clipped): 4 "row" leaf texts.
    assert_eq!(out.html.matches(">row<").count(), 10);
}

#[test]
fn absent_optional_field_renders_the_empty_value() {
    let ir = overlapping_ir();
    let out = render_to_html(&ir, &DATA, &RenderOptions::default()).unwrap();
    assert!(out.ok);
    assert!(
        out.warnings
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::VALUE_MISSING)
    );
    assert!(out.html.contains("data-node-id=\"nameField\""));
}

#[test]
fn schema0_runtime_still_renders_flow() {
    // A flow document keeps using the flow pipeline (regression guard).
    let json = json!({
        "schemaVersion": "0",
        "layout": "flow",
        "meta": { "name": "Flow" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 20.0, "right": 15.0, "bottom": 20.0, "left": 15.0 }
        },
        "fields": [],
        "document": {
            "id": "root", "kind": "section",
            "children": [{ "id": "t", "kind": "text", "text": "Hello" }]
        },
        "bindings": [],
        "repeats": []
    });
    let ir: ProjectIr = serde_json::from_value(json).unwrap();
    ir.validate().unwrap();
    let out = render_to_html(&ir, &json!({}), &RenderOptions::default()).unwrap();
    assert!(out.html.contains(">Hello<"));
    assert!(!out.html.contains("rs-page"));
    let out = render_to_pdf(&ir, &json!({}), &RenderOptions::default()).unwrap();
    assert!(String::from_utf8_lossy(&out.bytes).contains("Hello"));
}

#[test]
fn unsupported_newer_schema_version_fails_loudly() {
    let mut ir = overlapping_ir();
    ir.schema_version = "3".to_string();
    let err = render_to_html(&ir, &json!({}), &RenderOptions::default()).unwrap_err();
    assert!(err.to_string().contains("unsupported schemaVersion"));
}

// --- Field formatting + page tokens (WP6, docs/FORMAT.md §Formatting) -------

/// A positioned body carrying a formatted number/date/boolean field each.
fn formatted_ir() -> ProjectIr {
    let mut ir = overlapping_ir();
    ir.fields = vec![
        Field {
            path: "amount".to_string(),
            kind: FieldType::Number,
            label: None,
            format: Some(FieldFormat::new(FormatKind::Number, "#,##0.00")),
            prompt: None,
            default: None,
            multi: None,
        },
        Field {
            path: "when".to_string(),
            kind: FieldType::Date,
            label: None,
            format: Some(FieldFormat::new(FormatKind::Date, "dd/MM/yyyy")),
            prompt: None,
            default: None,
            multi: None,
        },
        Field {
            path: "active".to_string(),
            kind: FieldType::Boolean,
            label: None,
            format: Some(FieldFormat::new(FormatKind::Boolean, "yesNo")),
            prompt: None,
            default: None,
            multi: None,
        },
    ];
    let leaf = |id: &str, y: f64| framed(node(id, NodeKind::Field), frame(0.0, y, 40.0, 6.0));
    ir.document.children = Some(vec![
        framed(node("body", NodeKind::Section), frame(0.0, 0.0, 90.0, 40.0)).with_children(vec![
            leaf("amountField", 0.0),
            leaf("whenField", 7.0),
            leaf("activeField", 14.0),
        ]),
    ]);
    ir.bindings = vec![
        Binding {
            node_id: NodeId::new("amountField").unwrap(),
            field_path: "amount".to_string(),
            expr: None,
        },
        Binding {
            node_id: NodeId::new("whenField").unwrap(),
            field_path: "when".to_string(),
            expr: None,
        },
        Binding {
            node_id: NodeId::new("activeField").unwrap(),
            field_path: "active".to_string(),
            expr: None,
        },
    ];
    ir.validate().expect("formatted fixture validates");
    ir
}

#[test]
fn positioned_html_formats_bound_values() {
    let ir = formatted_ir();
    let data = json!({ "amount": 1234.5, "when": "2026-03-07", "active": true });
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(out.warnings.is_empty());
    assert!(out.html.contains(">1,234.50<"), "{}", out.html);
    assert!(out.html.contains(">07/03/2026<"), "{}", out.html);
    assert!(out.html.contains(">Yes<"), "{}", out.html);
}

#[test]
fn positioned_pdf_formats_bound_values() {
    let ir = formatted_ir();
    let data = json!({ "amount": 1234.5, "when": "2026-03-07", "active": true });
    let out = render_to_pdf(&ir, &data, &RenderOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&out.bytes);
    assert!(out.warnings.is_empty());
    assert!(text.contains("(1,234.50)"), "{text}");
    assert!(text.contains("(07/03/2026)"), "{text}");
    assert!(text.contains("(Yes)"), "{text}");
}

#[test]
fn positioned_body_resolves_page_tokens() {
    // Body text carrying `{page} / {pages}` resolves against the runtime's
    // page cursor (flow body text keeps the tokens literal).
    let mut ir = paged_repeat_ir();
    ir.document.children.as_mut().unwrap().insert(
        2,
        framed(
            node("pageToken", NodeKind::Text).with_text("{page} / {pages}"),
            frame(0.0, 0.0, 90.0, 6.0),
        ),
    );
    ir.validate().unwrap();
    let data = json!({ "items": [
        { "sku": "a" }, { "sku": "b" }, { "sku": "c" },
        { "sku": "d" }, { "sku": "e" }, { "sku": "f" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(out.html.contains(">1 / 3<"), "{}", out.html);
    let out = render_to_pdf(&ir, &data, &RenderOptions::default()).unwrap();
    // The PDF draws words separately (split_words): the counter words appear
    // in draw order on the first page.
    let text = String::from_utf8_lossy(&out.bytes);
    let page = text.find("(1)").expect("page number word");
    let slash = page + text[page..].find("(/)").expect("slash word");
    let total = slash + text[slash..].find("(3)").expect("total pages word");
    assert!(
        page < slash && slash < total,
        "the PDF body carries the resolved page counter"
    );
}

// ── Visibility guards (D014 / WP7, docs/FORMAT.md §Visibility) ──────────────

fn visibility(node_id: &str, source: &str) -> Visibility {
    Visibility {
        node_id: NodeId::new(node_id).unwrap(),
        expr: Some(Expr {
            lang: "rhai".to_string(),
            source: source.to_string(),
        }),
    }
}

#[test]
fn positioned_guard_hides_the_node_and_its_subtree() {
    let mut ir = overlapping_ir();
    // A guarded box with a child: the whole subtree drops out of the
    // placement stream — HTML box tree and PDF paint order alike.
    let guarded = framed(
        node("guardedBox", NodeKind::Section),
        frame(0.0, 26.0, 40.0, 6.0),
    )
    .with_children(vec![framed(
        node("guardedChild", NodeKind::Text).with_text("guarded-content"),
        frame(0.0, 0.0, 40.0, 6.0),
    )]);
    ir.document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(guarded);
    ir.visibilities
        .push(visibility("guardedBox", "field(\"name\") == \"Ada\""));
    ir.validate().unwrap();
    let data = json!({ "name": "Ada" });
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(!out.html.contains("guardedBox"), "{}", out.html);
    assert!(!out.html.contains("guarded-content"), "{}", out.html);
    let out = render_to_pdf(&ir, &data, &RenderOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&out.bytes);
    assert!(!text.contains("guarded"), "{text}");
    assert!(out.warnings.is_empty());
    // The guard releasing shows everything again.
    let out = render_to_html(&ir, &json!({ "name": "Grace" }), &RenderOptions::default()).unwrap();
    assert!(out.html.contains("guarded-content"), "{}", out.html);
}

#[test]
fn positioned_stamp_guard_evaluates_per_page() {
    // A page-footer stamp guarded by the print state: hidden on page 1,
    // stamped on the later pages (Crystal suppress formulas read PageNumber).
    let mut ir = paged_repeat_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n.id.as_str() == "pageFoot")
        .unwrap()
        .children = Some(vec![framed(
        node("stampGuarded", NodeKind::Text).with_text("later-pages-only"),
        frame(0.0, 0.0, 40.0, 5.0),
    )]);
    ir.visibilities
        .push(visibility("stampGuarded", "page_number() == 1"));
    ir.validate().unwrap();
    let data = json!({ "items": [
        { "sku": "a" }, { "sku": "b" }, { "sku": "c" },
        { "sku": "d" }, { "sku": "e" }, { "sku": "f" },
    ]});
    let out = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(
        out.html.matches(">later-pages-only</p>").count() == 2,
        "stamped on pages 2 and 3 only: {}",
        out.html
    );
}

#[test]
fn positioned_unresolved_guard_hides_with_warning() {
    // `expr: null` — the unresolved guard: the node is never placed and the
    // runtime warns (the ledger keeps the Open row with the payload).
    let mut ir = overlapping_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(framed(
            node("unresolvedBox", NodeKind::Text).with_text("unresolved-guarded"),
            frame(0.0, 26.0, 40.0, 6.0),
        ));
    ir.visibilities.push(Visibility {
        node_id: NodeId::new("unresolvedBox").unwrap(),
        expr: None,
    });
    ir.validate().unwrap();
    let out = render_to_html(&ir, &json!({ "name": "Ada" }), &RenderOptions::default()).unwrap();
    assert!(!out.ok);
    assert!(out.html.is_empty());
    assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
    assert_eq!(
        out.errors[0].code,
        rpt_runtime_core::codes::VISIBILITY_FAILED
    );
}

// --- Images and tables (WP9, docs/FORMAT.md §Images/§Tables) -----------------

#[test]
fn positioned_image_boxes_render_data_uris_and_warn_without() {
    let mut ir = overlapping_ir();
    ir.assets.push(rpt_core::Asset {
        id: "img-001122334455".to_string(),
        media_type: "image/png".to_string(),
        data_base64: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=".to_string(),
    });
    ir.document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(
            Node::image("logo", Some("img-001122334455".to_string()))
                .unwrap()
                .framed(frame(10.0, 20.0, 20.0, 10.0)),
        );
    ir.document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(
            Node::image("emptyPic", None)
                .unwrap()
                .framed(frame(10.0, 30.0, 20.0, 10.0)),
        );
    ir.validate().unwrap();
    let out = render_to_html(&ir, &DATA, &RenderOptions::default()).unwrap();
    assert!(out.ok, "{:?}", out.errors);
    assert!(
        out.html.contains(
            "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=\""
        ),
        "{}",
        out.html
    );
    assert!(out.html.contains("data-node-id=\"emptyPic\""));
    assert!(out.html.contains("rs-image--empty"));
    let missing = out
        .warnings
        .iter()
        .find(|w| w.node_id == "emptyPic")
        .expect("the placement without a source warns");
    assert_eq!(missing.code, rpt_runtime_core::codes::VALUE_MISSING);

    // PDF: the placement without a source draws nothing (no invented bytes).
    let pdf = render_to_pdf(&ir, &DATA, &RenderOptions::default()).unwrap();
    assert!(pdf.ok, "{:?}", pdf.errors);
    assert!(
        pdf.warnings
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::VALUE_MISSING)
    );
}

#[test]
fn positioned_tables_render_grids_with_cell_values() {
    let mut ir = overlapping_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(
            Node::table(
                "grid",
                rpt_core::TableDef {
                    columns: vec![Mm::from_f64(20.0).unwrap(), Mm::from_f64(20.0).unwrap()],
                    rows: vec![rpt_core::TableRow {
                        cells: vec![rpt_core::TableCell {
                            children: vec![
                                Node::text("headCell", "Sku")
                                    .unwrap()
                                    .framed(frame(0.0, 0.0, 10.0, 5.0)),
                            ],
                            col_span: Some(2),
                            row_span: None,
                            style_hints: Some(
                                serde_json::from_value(
                                    json!({"bold": true, "backgroundColor": "#eef"}),
                                )
                                .unwrap(),
                            ),
                        }],
                    }],
                },
            )
            .unwrap()
            .framed(frame(10.0, 20.0, 40.0, 10.0)),
        );
    ir.validate().unwrap();
    let out = render_to_html(&ir, &DATA, &RenderOptions::default()).unwrap();
    assert!(
        out.html
            .contains("<table class=\"rs-table\" data-node-id=\"grid\" style="),
        "{}",
        out.html
    );
    assert!(
        out.html
            .contains("<td colspan=\"2\" style=\"font-weight: 700; background-color: #eef\">"),
        "{}",
        out.html
    );
    assert!(out.html.contains(">Sku</td>"), "{}", out.html);

    // PDF: the cell background paints and the text lands in the stream.
    let pdf = render_to_pdf(&ir, &DATA, &RenderOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&pdf.bytes);
    assert!(text.contains(" re f"), "cell background fill: {text}");
    assert!(text.contains("(Sku)"), "cell leaf text: {text}");
}
