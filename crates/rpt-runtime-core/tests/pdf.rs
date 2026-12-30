use rpt_core::*;
use rpt_runtime_core::*;
use serde_json::{Value, json};

fn fixture_ir() -> ProjectIr {
    let raw = include_str!("../../../samples/blank/report.rpts");
    serde_json::from_str(raw).expect("fixture parses")
}

fn pdf(ir: &ProjectIr, data: Value) -> PdfRenderResult {
    render_to_pdf(ir, &data, &RenderOptions::default()).expect("renders")
}

fn data() -> Value {
    json!({
        "customer": { "name": "Ada", "country": "UK" },
        "items": [{ "sku": "A-1", "qty": 3 }]
    })
}

fn stream_text(result: &PdfRenderResult) -> String {
    // Streams are uncompressed; the serialized ops are ASCII.
    String::from_utf8_lossy(&result.bytes).to_string()
}

fn page_count(result: &PdfRenderResult) -> usize {
    stream_text(result).matches("/Type /Page ").count()
}

#[test]
fn pdf_outline_and_metadata_are_deterministic() {
    // D020 / WP41: three labelled sections → three bookmarks; `meta.author`/
    // `meta.description` reach `/Info`; no timestamp, byte-stable.
    let raw = include_str!("../../../extension/templates/starters/invoice.rpts");
    let mut value: Value = serde_json::from_str(raw).expect("starter fixture parses");
    value["meta"]["author"] = json!("Ada Lovelace");
    value["meta"]["description"] = json!("Quarterly statement");
    value["document"]["children"] = json!([
        { "id": "s1", "kind": "section", "label": "Summary",
          "children": [{ "id": "t1", "kind": "text", "text": "Hello" }] },
        { "id": "s2", "kind": "section", "label": "Details",
          "children": [{ "id": "t2", "kind": "text", "text": "World" }] },
        { "id": "s3", "kind": "section", "label": "Totals",
          "children": [{ "id": "t3", "kind": "text", "text": "42" }] }
    ]);
    let template = RuntimeTemplate::from_json_value(value, &std::collections::BTreeMap::new())
        .expect("v2 template loads");
    let out =
        render_template_to_pdf(&template, &json!({}), &RenderOptions::default()).expect("renders");
    assert!(out.ok, "{:?}", out.errors);
    let text = stream_text(&out);
    assert!(text.contains("/Outlines"), "missing outline root");
    assert!(
        text.contains("/Title (Summary)"),
        "missing Summary bookmark"
    );
    assert!(
        text.contains("/Title (Details)"),
        "missing Details bookmark"
    );
    assert!(text.contains("/Title (Totals)"), "missing Totals bookmark");
    assert!(text.contains("/Author (Ada Lovelace)"), "missing author");
    assert!(
        text.contains("/Subject (Quarterly statement)"),
        "missing subject"
    );
    assert!(text.contains("/Keywords (rpt-studio)"), "missing keywords");
    assert!(!text.contains("/CreationDate"), "no timestamp");
    assert_eq!(page_count(&out), 1);
    let again = render_template_to_pdf(&template, &json!({}), &RenderOptions::default())
        .expect("renders again");
    assert_eq!(out.bytes, again.bytes, "the PDF is byte-stable");
}

#[test]
fn output_is_a_complete_pdf() {
    let out = pdf(&fixture_ir(), data());
    let text = stream_text(&out);
    assert!(text.starts_with("%PDF-1.4"));
    assert!(text.ends_with("%%EOF\n"));
    assert!(text.contains("/Type /Catalog"));
    assert!(text.contains("/Producer (rpt-studio runtime)"));
    // One page for the (mostly empty) blank fixture.
    assert!(page_count(&out) >= 1);
}

#[test]
fn rendering_is_deterministic() {
    let ir = fixture_ir();
    let data = json!({ "customer": { "name": "Ada" }, "items": [{ "sku": "a", "qty": 1 }] });
    let a = pdf(&ir, data.clone());
    let b = pdf(&ir, data);
    assert_eq!(a.bytes, b.bytes);
}

#[test]
fn a4_page_setup_becomes_a_mediabox_in_points() {
    let out = pdf(&fixture_ir(), data());
    assert!(
        stream_text(&out).contains("/MediaBox [ 0 0 595.28 841.89 ]"),
        "A4 = 210x297mm in points"
    );
}

#[test]
fn text_and_field_values_reach_the_content_stream() {
    let ir = fixture_ir();
    let data = json!({
        "customer": { "name": "Ada", "country": "UK" },
        "items": [{ "sku": "A-1", "qty": 3 }]
    });
    let out = pdf(&ir, data);
    let text = stream_text(&out);
    assert!(text.contains("(Invoice)"), "text node literal");
    assert!(text.contains("(Ada)"), "bound field value");
    assert!(text.contains("(A-1)"), "repeat row value");
}

#[test]
fn warnings_match_the_html_pipeline() {
    let ir = fixture_ir();
    let data = json!({ "items": [{ "sku": "x", "qty": 1 }] });
    let html = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    let pdf = pdf(&ir, data);
    assert_eq!(html.warnings, pdf.warnings);
    // The unbound field is not invented into the PDF either.
    assert!(!stream_text(&pdf).contains("(Customer name)"));
}

#[test]
fn missing_repeat_source_fails_the_render() {
    let out = pdf(&fixture_ir(), json!({}));
    assert!(!out.ok);
    assert!(out.bytes.is_empty());
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::REPEAT_SOURCE)
    );
}

#[test]
fn positioned_empty_array_repeat_renders_zero_rows_without_error() {
    let value = json!({
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "empty-repeat" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "document": {
            "id": "root", "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
            "children": [{
                "id": "rows", "kind": "repeat",
                "frame": { "x": 0, "y": 0, "width": 100, "height": 10 },
                "repeat": { "collectionPath": "items", "alias": "item" },
                "children": [{
                    "id": "row-text", "kind": "text", "text": "ROW",
                    "frame": { "x": 0, "y": 0, "width": 50, "height": 5 }
                }]
            }]
        },
        "fields": [], "dataSources": [], "totals": [], "losses": [], "decisions": []
    });
    let template = RuntimeTemplate::from_json_value(value, &std::collections::BTreeMap::new())
        .expect("template loads");
    let out = render_template_to_pdf(
        &template,
        &json!({ "items": [] }),
        &RenderOptions::default(),
    )
    .expect("renders");
    assert!(out.ok, "{:?}", out.errors);
    assert!(
        !out.errors
            .iter()
            .any(|error| error.code == codes::REPEAT_SOURCE),
        "an empty array is a valid collection, not a missing source"
    );
    assert!(
        !stream_text(&out).contains("(ROW)"),
        "zero rows render nothing"
    );
}

#[test]
fn report_header_prints_above_the_page_header_on_the_first_page() {
    let value = json!({
        "schemaVersion": "2",
        "layout": "positioned",
        "meta": { "name": "report-header-order" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "document": {
            "id": "root", "kind": "section",
            "frame": { "x": 0, "y": 0, "width": 190, "height": 277 },
            "children": [
                {
                    "id": "report-header", "kind": "section", "role": "reportHeader",
                    "frame": { "x": 0, "y": 0, "width": 190, "height": 10 },
                    "children": [{
                        "id": "title", "kind": "text", "text": "TITLE",
                        "frame": { "x": 0, "y": 2, "width": 100, "height": 5 }
                    }]
                },
                {
                    "id": "page-header", "kind": "section", "role": "pageHeader",
                    "frame": { "x": 0, "y": 0, "width": 190, "height": 10 },
                    "children": [{
                        "id": "header", "kind": "text", "text": "HEADER",
                        "frame": { "x": 0, "y": 2, "width": 100, "height": 5 }
                    }]
                }
            ]
        },
        "fields": [], "dataSources": [], "totals": [], "losses": [], "decisions": []
    });
    let template = RuntimeTemplate::from_json_value(value, &std::collections::BTreeMap::new())
        .expect("template loads");
    let out =
        render_template_to_pdf(&template, &json!({}), &RenderOptions::default()).expect("renders");
    assert!(out.ok, "{:?}", out.errors);
    let text = stream_text(&out);
    let title_y = tm_of(&text, "TITLE").1;
    let header_y = tm_of(&text, "HEADER").1;
    assert!(
        title_y > header_y,
        "the report header (PDF y {title_y}) sits above the page header (PDF y {header_y})"
    );
}

// PR2 (docs/FORMAT.md §Runs): the PDF applies the paragraph line spacing and
// indents and resolves inline dynamic runs. `Tm` is the text matrix line the
// PDF writer emits (`1 0 0 1 <x> <pageH-y> Tm`).
fn tm_of(stream: &str, text: &str) -> (f64, f64) {
    let needle = format!("Tm ({text}) Tj");
    let line = stream
        .lines()
        .find(|line| line.contains(&needle))
        .unwrap_or_else(|| panic!("no text op for {text:?}"));
    let before = line.split(" Tm ").next().expect("matrix prefix");
    let mut parts = before.rsplit(' ');
    let y: f64 = parts.next().unwrap().parse().expect("y");
    let x: f64 = parts.next().unwrap().parse().expect("x");
    (x, y)
}

#[test]
fn rich_paragraph_metrics_and_inline_fields_reach_the_pdf() {
    // A positioned text frame is narrow (18 mm): every word takes its own
    // line, so the baseline deltas expose the paragraph pitch exactly.
    let mut ir = ProjectIr {
        schema_version: IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            importer: None,
            name: "rich-pdf".to_string(),
            description: None,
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
        document: Node::section("root", Vec::new())
            .unwrap()
            .framed(Frame::new(
                MmSigned::from_i64(0),
                MmSigned::from_i64(0),
                Mm::from_i64(100).unwrap(),
                Mm::from_i64(100).unwrap(),
            )),
        bindings: Vec::new(),
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    };
    let rich = Node::rich(
        "rich",
        vec![
            TextRun::plain("alpha").with_paragraph(rpt_core::ParagraphStyle {
                line_spacing: Some(rpt_core::LineSpacing {
                    multiple: Some(1.5),
                    exact: None,
                }),
                indent: Some(rpt_core::ParagraphIndent {
                    left: Some(Mm::from_i64(5).unwrap()),
                    right: None,
                    first_line: Some(rpt_core::MmSigned::from_i64(3)),
                }),
            }),
            TextRun::plain(" beta gamma delta"),
            TextRun::plain("\n"),
            TextRun::plain("Second"),
            TextRun::plain("\n"),
            TextRun::plain("exact").with_paragraph(rpt_core::ParagraphStyle {
                line_spacing: Some(rpt_core::LineSpacing {
                    multiple: None,
                    exact: Some(Mm::from_i64(6).unwrap()),
                }),
                indent: None,
            }),
            TextRun::plain(" pitch words"),
            TextRun::plain("\n"),
            TextRun::plain("Total "),
            TextRun::field("customer.name"),
        ],
    )
    .unwrap()
    .framed(Frame::new(
        MmSigned::from_i64(10),
        MmSigned::from_i64(10),
        Mm::from_i64(18).unwrap(),
        Mm::from_i64(70).unwrap(),
    ));
    ir.document.children = Some(vec![rich]);
    let out = pdf(&ir, data());
    assert!(out.ok, "{:?}", out.errors);
    let text = stream_text(&out);
    // The inline field resolves in the run's slot.
    assert!(text.contains("(Ada)"), "{text}");
    let pt = 72.0 / 25.4;
    // First line: box (10mm margin + 10mm frame x) + left indent 5mm +
    // first-line 3mm = 28mm; continuation lines carry the left indent only.
    let (x1, y1) = tm_of(&text, "alpha");
    let (x2, y2) = tm_of(&text, "beta");
    assert!((x1 - 28.0 * pt).abs() < 0.1, "first line x = {x1}");
    assert!((x2 - 25.0 * pt).abs() < 0.1, "continuation x = {x2}");
    // Same paragraph → same line box metrics: the delta is the 1.5 × 12pt
    // line advance exactly.
    assert!(
        (y1 - y2 - 18.0).abs() < 0.1,
        "multiple spacing: {}",
        y1 - y2
    );
    // The exact paragraph uses the fixed 6mm pitch.
    let (_, y3) = tm_of(&text, "exact");
    let (_, y4) = tm_of(&text, "pitch");
    assert!(
        (y3 - y4 - 6.0 * pt).abs() < 0.1,
        "exact spacing: {}",
        y3 - y4
    );
    // The paragraph after the exact one carries no indent.
    let (x5, _) = tm_of(&text, "Second");
    assert!((x5 - 20.0 * pt).abs() < 0.1, "paragraph x = {x5}");
}

#[test]
fn conditionals_show_and_hide_children() {
    let mut ir = fixture_ir();
    ir.fields.push(Field {
        path: "customer.isVip".to_string(),
        kind: FieldType::Boolean,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::conditional("ifVip", vec![Node::text("vipNote", "VIP").unwrap()]).unwrap());
    ir.conditions.push(Condition {
        node_id: NodeId::new("ifVip").unwrap(),
        field_path: "customer.isVip".to_string(),
        operator: ConditionOperator::Truthy,
        value: None,
    });
    let vip = pdf(&ir, json!({ "customer": { "isVip": true }, "items": [] }));
    assert!(stream_text(&vip).contains("(VIP)"));
    let plain = pdf(&ir, json!({ "customer": { "isVip": false }, "items": [] }));
    assert!(!stream_text(&plain).contains("(VIP)"));
}

#[test]
fn long_content_flows_across_pages_with_page_numbers() {
    let mut ir = fixture_ir();
    let children: Vec<Node> = (0..120)
        .map(|i| Node::text(format!("line{i}"), format!("Line {i}")).unwrap())
        .collect();
    ir.document.children.as_mut().unwrap().extend(children);
    let out = pdf(&ir, data());
    let pages = page_count(&out);
    assert!(pages > 1, "content must paginate");
    let text = stream_text(&out);
    // The page counter follows the `@page` convention (`counter(page) / pages`).
    assert!(text.contains("(1 / "), "first page counter");
    assert!(text.contains(&format!("({pages} / {pages})")));
}

#[test]
fn accented_text_is_winansi_encoded() {
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("ita", "àèéù").unwrap());
    let out = pdf(
        &ir,
        json!({ "customer": { "name": "Ada", "country": "UK" }, "items": [] }),
    );
    let text = stream_text(&out);
    assert!(
        text.contains("\\340\\350\\351\\371"),
        "WinAnsi octal escapes"
    );
    assert!(
        !out.warnings
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::PDF_GLYPHS)
    );
}

#[test]
fn unsupported_glyphs_become_question_marks_with_a_warning() {
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("cjk", "中").unwrap());
    let out = pdf(&ir, data());
    assert!(stream_text(&out).contains("(?)"));
    assert!(
        out.warnings
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::PDF_GLYPHS && w.node_id == "cjk")
    );
}

#[test]
fn style_hints_shape_the_output() {
    let mut ir = fixture_ir();
    ir.document.children.as_mut().unwrap().push(Node {
        id: NodeId::new("styledTitle").unwrap(),
        frame: None,
        role: None,
        checkbox: None,
        barcode: None,
        crosstab: None,
        chart: None,

        kind: NodeKind::Text,
        text: Some("Hello".to_string()),
        children: None,
        runs: None,
        asset_id: None,
        table: None,
        style_hints: Some(
            serde_json::from_value(json!({
                "fontFamily": "sans-serif", "fontWeight": "bold",
                "fontSize": 14, "color": "#036",
                "backgroundColor": "#eef", "textAlign": "center",
                "textDecoration": "underline"
            }))
            .unwrap(),
        ),
    });
    let out = pdf(&ir, data());
    let text = stream_text(&out);
    assert!(
        text.contains("/BaseFont /Helvetica-Bold"),
        "sans + bold face"
    );
    assert!(text.contains("0 0.2 0.4 rg"), "#036 → rgb(0,51,102)");
    assert!(text.contains(" re f"), "background fill rect");
    assert!(text.contains(" S"), "underline stroke");
}

#[test]
fn running_header_resolves_the_report_name_convention() {
    let out = pdf(&fixture_ir(), data());
    assert!(stream_text(&out).contains("(Blank report)"));
    let out = pdf(
        &fixture_ir(),
        json!({
            "reportName": "Monthly statement",
            "items": [{ "sku": "A-1", "qty": 3 }]
        }),
    );
    assert!(stream_text(&out).contains("(Monthly statement)"));
}

#[test]
fn wrong_schema_version_fails_loudly() {
    let mut ir = fixture_ir();
    ir.schema_version = "9".to_string();
    let err = render_to_pdf(&ir, &data(), &RenderOptions::default()).unwrap_err();
    assert_eq!(err, RenderError::UnsupportedFormatVersion("9".to_string()));
}

#[test]
fn custom_page_sizes_are_honored() {
    let mut ir = fixture_ir();
    ir.page_setup.size = PageSize::Custom(CustomSize {
        width: Mm::from_f64(100.0).unwrap(),
        height: Mm::from_f64(50.0).unwrap(),
    });
    let out = pdf(&ir, data());
    assert!(stream_text(&out).contains("/MediaBox [ 0 0 283.46 141.73 ]"));
}

#[test]
fn empty_document_still_produces_one_page() {
    let mut ir = fixture_ir();
    ir.document.children = Some(Vec::new());
    let out = pdf(&ir, data());
    assert_eq!(page_count(&out), 1);
}

// --- Field formatting + margin-box tokens (WP6, docs/FORMAT.md) -------------

fn push_field(
    ir: &mut ProjectIr,
    node_id: &str,
    path: &str,
    kind: FieldType,
    format: Option<FieldFormat>,
) {
    ir.fields.push(Field {
        path: path.to_string(),
        kind,
        label: None,
        format,
        prompt: None,
        default: None,
        multi: None,
    });
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::field(node_id).unwrap());
    ir.bindings.push(Binding {
        node_id: NodeId::new(node_id).unwrap(),
        field_path: path.to_string(),
        expr: None,
    });
}

#[test]
fn formatted_fields_reach_the_pdf_stream() {
    let mut ir = fixture_ir();
    // fixture fields[3] = item.qty (the itemQty node's binding path).
    assert_eq!(ir.fields[3].path, "item.qty");
    ir.fields[3].format = Some(FieldFormat::new(FormatKind::Number, "#,##0.00"));
    let out = pdf(
        &ir,
        json!({
            "customer": { "name": "Ada", "country": "UK" },
            "items": [{ "sku": "x", "qty": 1234.5 }]
        }),
    );
    let text = stream_text(&out);
    assert!(text.contains("(1,234.50)"), "{text}");
    // The unformatted string sibling stays raw.
    assert!(text.contains("(x)"), "{text}");
}

#[test]
fn date_and_boolean_formats_reach_the_pdf_stream() {
    let mut ir = fixture_ir();
    push_field(
        &mut ir,
        "whenNode",
        "customer.since",
        FieldType::Date,
        Some(FieldFormat::new(FormatKind::Date, "dd/MM/yyyy")),
    );
    push_field(
        &mut ir,
        "activeNode",
        "customer.active",
        FieldType::Boolean,
        Some(FieldFormat::new(FormatKind::Boolean, "yesNo")),
    );
    let out = pdf(
        &ir,
        json!({
            "customer": { "name": "Ada", "country": "UK", "since": "2026-03-07", "active": true },
            "items": []
        }),
    );
    let text = stream_text(&out);
    assert!(text.contains("(07/03/2026)"), "{text}");
    assert!(text.contains("(Yes)"), "{text}");
}

#[test]
fn running_footer_resolves_the_page_token_template() {
    let mut ir = fixture_ir();
    ir.page_setup.running_footer = Some("{page} / {pages}".to_string());
    ir.page_setup.show_page_numbers = Some(false);
    let children: Vec<Node> = (0..120)
        .map(|i| Node::text(format!("line{i}"), format!("Line {i}")).unwrap())
        .collect();
    ir.document.children.as_mut().unwrap().extend(children);
    let out = pdf(&ir, data());
    let pages = page_count(&out);
    let text = stream_text(&out);
    // The footer template renders the same counter text as the page-number
    // convention (`counter(page) / counter(pages)` in the @page CSS).
    assert!(text.contains("(1 / "), "first page footer");
    assert!(text.contains(&format!("({pages} / {pages})")));
}

// ── Visibility guards (D014 / WP7, docs/FORMAT.md §Visibility) ──────────────

#[test]
fn flow_pdf_hides_where_the_guard_holds() {
    let mut ir = fixture_ir();
    ir.fields.push(Field {
        path: "customer.status".to_string(),
        kind: FieldType::String,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("guardedPdf", "suppressed-line").unwrap());
    ir.visibilities.push(Visibility {
        node_id: NodeId::new("guardedPdf").unwrap(),
        expr: Some(Expr {
            lang: "rhai".to_string(),
            source: "field(\"customer.status\") == \"hidden\"".to_string(),
        }),
    });
    // The guard holds: the line contributes no PDF ops — and no visibility warning.
    let out = pdf(
        &ir,
        json!({ "customer": { "status": "hidden" }, "items": [] }),
    );
    assert!(
        !out.warnings
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::VISIBILITY_FAILED),
        "{:?}",
        out.warnings
    );
    assert!(
        !stream_text(&out).contains("(suppressed"),
        "{}",
        stream_text(&out)
    );
    // The guard releases: the line paints.
    let out = pdf(
        &ir,
        json!({ "customer": { "status": "shown" }, "items": [] }),
    );
    assert!(
        stream_text(&out).contains("(suppressed"),
        "{}",
        stream_text(&out)
    );
}

// ── Flow body page tokens (D014 / WP14, docs/FORMAT.md §Page tokens) ────────

/// One uncompressed content stream per page, in page order (the writer emits
/// `stream\n…\nendstream` per page object; fonts are not streams).
fn page_streams(result: &PdfRenderResult) -> Vec<String> {
    let text = String::from_utf8_lossy(&result.bytes).to_string();
    let mut streams = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("stream\n") {
        let after = &rest[start + "stream\n".len()..];
        let Some(end) = after.find("\nendstream") else {
            break;
        };
        streams.push(after[..end].to_string());
        rest = &after[end + "\nendstream".len()..];
    }
    streams
}

fn token_ir() -> ProjectIr {
    let mut ir = fixture_ir();
    // Isolate the stream: body = one adjacent-token text + a repeat whose rows
    // carry the template; no margin boxes, no other digits.
    ir.document.children = Some(Vec::new());
    ir.fields.clear();
    ir.bindings.clear();
    ir.repeats.clear();
    ir.conditions.clear();
    ir.visibilities.clear();
    ir.totals.clear();
    ir.page_setup.running_header = None;
    ir.page_setup.running_footer = None;
    ir.page_setup.show_page_numbers = None;
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("adjacent", "P{page}X").unwrap());
    ir.document.children.as_mut().unwrap().push(
        Node::repeat(
            "counterRows",
            vec![Node::text("counter", "Pagina {page} di {pages}").unwrap()],
        )
        .unwrap(),
    );
    ir.repeats.push(Repeat {
        node_id: NodeId::new("counterRows").unwrap(),
        collection_path: "rows".to_string(),
        alias: "item".to_string(),
        groups: Vec::new(),
        filter: None,
    });
    ir
}

#[test]
fn flow_body_page_tokens_resolve_per_page_after_layout() {
    let ir = token_ir();
    let data = json!({ "rows": (0..120).map(|i| json!({ "n": i })).collect::<Vec<_>>() });
    let out = pdf(&ir, data.clone());
    let pages = page_count(&out);
    assert!(pages > 1, "the repeat must paginate");
    let streams = page_streams(&out);
    assert_eq!(streams.len(), pages);
    // Per-page text: the laid-out bytes resolve against each page's cursor.
    for (index, stream) in streams.iter().enumerate() {
        assert!(
            stream.contains("(Pagina)"),
            "page {} keeps the label",
            index + 1
        );
        assert!(
            stream.contains(&format!("({})", index + 1)),
            "page {} shows its own number",
            index + 1
        );
        assert!(
            stream.contains(&format!("({})", pages)),
            "page {} shows the total",
            index + 1
        );
    }
    // Width invariant: a token inside a longer word resolves in place
    // ("P{page}X" laid out as one word — never reflowed, never split).
    assert!(streams[0].contains("(P1X)"), "{}", streams[0]);
    // Zero residuals in any content stream.
    let text = stream_text(&out);
    assert!(!text.contains("{page"), "{text}");
    // The flow HTML keeps the template literal — the Paged.js handler owns the
    // HTML surface (docs/FORMAT.md §Page tokens, WP14).
    let html = render_to_html(&ir, &data, &RenderOptions::default()).unwrap();
    assert!(html.html.contains("Pagina {page} di {pages}"));
}

#[test]
fn flow_body_tokens_stay_literal_in_a_single_page_document() {
    // One page: the cursor is still known — the tokens resolve to "1 / 1".
    let ir = token_ir();
    let out = pdf(&ir, json!({ "rows": [ { "n": 1 }] }));
    let text = stream_text(&out);
    assert_eq!(page_count(&out), 1);
    assert!(text.contains("(Pagina)"), "{text}");
    assert!(text.matches("(1)").count() >= 2, "{text}");
    assert!(text.contains("(P1X)"), "{text}");
    assert!(!text.contains("{page"), "{text}");
}

// --- Images, rich runs and tables (WP9, docs/FORMAT.md §Runs/§Images/§Tables)

/// A JPEG that only carries the markers the writer reads (SOF0 geometry); the
/// bytes pass through the XObject verbatim with /DCTDecode.
fn tiny_jpeg() -> Vec<u8> {
    let mut jpeg = vec![0xFF, 0xD8, 0xFF];
    // APP0 (length 16).
    jpeg.extend_from_slice(&[0xE0, 0x00, 0x10]);
    jpeg.extend_from_slice(&[0u8; 14]);
    // SOF0: FF, len 17, precision 8, height 12, width 34, components 3.
    jpeg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
    jpeg.extend_from_slice(&12u16.to_be_bytes());
    jpeg.extend_from_slice(&34u16.to_be_bytes());
    jpeg.push(3);
    jpeg
}

/// A minimal valid 2×2 RGBA PNG (signature + IHDR + one stored-deflate IDAT +
/// IEND); the writer decodes it to raw samples.
fn tiny_png() -> Vec<u8> {
    let chunk = |kind: &[u8; 4], body: &[u8]| {
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out.extend_from_slice(&[0, 0, 0, 0]); // CRC placeholder
        out
    };
    let ihdr_body: Vec<u8> = [0, 0, 0, 2, 0, 0, 0, 2, 8, 6, 0, 0, 0].to_vec();
    let raw: Vec<u8> = [
        0, 255, 0, 0, 255, 0, 255, 0, 255, // filter 0: red, green
        0, 0, 0, 255, 255, 0, 0, 255, 128, // filter 0: blue@128a
    ]
    .to_vec();
    let mut z: Vec<u8> = vec![0x78, 0x01];
    z.push(0x01);
    let len = raw.len() as u16;
    z.extend_from_slice(&len.to_le_bytes());
    z.extend_from_slice(&(!len).to_le_bytes());
    z.extend_from_slice(&raw);
    let (mut a, mut b): (u32, u32) = (1, 0);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend_from_slice(&chunk(b"IHDR", &ihdr_body));
    png.extend_from_slice(&chunk(b"IDAT", &z));
    png.extend_from_slice(&chunk(b"IEND", &[]));
    png
}

fn positioned_image_ir(jpeg: &[u8], png: &[u8]) -> ProjectIr {
    use rpt_core::{
        CustomSize, Field, FieldType, Frame, Layout, Margins, Meta, Mm, MmSigned, Node, PageSetup,
        PageSize,
    };
    let frame = |x: f64, y: f64, w: f64, h: f64| {
        Frame::new(
            MmSigned::from_f64(x).unwrap(),
            MmSigned::from_f64(y).unwrap(),
            Mm::from_f64(w).unwrap(),
            Mm::from_f64(h).unwrap(),
        )
    };
    let mut ir = ProjectIr {
        schema_version: IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            importer: None,
            name: "Images".to_string(),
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
        document: Node::section("root", Vec::new())
            .unwrap()
            .framed(frame(0.0, 0.0, 90.0, 40.0)),
        bindings: Vec::new(),
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: vec![
            Asset {
                id: "img-jpeg0000ff".to_string(),
                media_type: "image/jpeg".to_string(),
                data_base64: b64::encode(jpeg),
            },
            Asset {
                id: "img-png0000aa".to_string(),
                media_type: "image/png".to_string(),
                data_base64: b64::encode(png),
            },
        ],
    };
    ir.document.children = Some(vec![
        Node::image("jpegBox", Some("img-jpeg0000ff".to_string()))
            .unwrap()
            .framed(frame(5.0, 5.0, 30.0, 12.0)),
        Node::image("pngBox", Some("img-png0000aa".to_string()))
            .unwrap()
            .framed(frame(5.0, 20.0, 30.0, 12.0)),
    ]);
    ir.validate().expect("image fixture validates");
    ir
}

#[test]
fn images_embed_as_xobjects() {
    let ir = positioned_image_ir(&tiny_jpeg(), &tiny_png());
    let out = pdf(&ir, data());
    let text = stream_text(&out);
    // First-use order: the JPEG is /Im1, the PNG /Im2.
    assert!(text.contains("/Im1 "), "{text}");
    assert!(text.contains("/Im2 "), "{text}");
    assert!(text.contains("/Subtype /Image"));
    assert!(text.contains("/Filter /DCTDecode"), "JPEG passes verbatim");
    assert!(
        text.contains("/Width 34") && text.contains("/Height 12"),
        "JPEG geometry from the SOF: {text}"
    );
    // The JPEG bytes survive byte-exact inside the PDF.
    let jpeg = tiny_jpeg();
    assert!(
        out.bytes.windows(jpeg.len()).any(|w| w == jpeg.as_slice()),
        "JPEG bytes embedded verbatim"
    );
    // The PNG decodes to raw samples (no DCT filter for it) with an /SMask
    // carrying its alpha.
    assert!(text.contains("/ColorSpace /DeviceRGB"));
    assert!(text.contains("/SMask"), "PNG alpha rides the mask: {text}");
}

/// `(object number, dictionary)` for every image XObject — the ASCII header
/// before `stream`, enough to check how the mask is wired.
fn image_object_headers(text: &str) -> Vec<(u32, String)> {
    const MARK: &str = " 0 obj\n<< /Type /XObject";
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(pos) = rest.find(MARK) {
        let number = rest[..pos]
            .rsplit(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|n| n.parse::<u32>().ok());
        let body_start = pos + " 0 obj\n".len();
        let body_end = rest[body_start..]
            .find("stream\n")
            .map(|i| body_start + i)
            .unwrap_or(rest.len());
        if let Some(number) = number {
            out.push((number, rest[body_start..body_end].to_string()));
        }
        rest = &rest[body_end..];
    }
    out
}

/// `textTransform` is a live style hint: the PDF layouter cases the rendered
/// words in both pipelines (flow blocks and positioned frame leaves).
#[test]
fn text_transform_cases_the_rendered_words() {
    let style: NodeStyle = serde_json::from_value(json!({ "textTransform": "uppercase" }))
        .expect("textTransform parses");

    let mut flow = fixture_ir();
    let mut block = Node::text("shout", "quiet words").unwrap();
    block.style_hints = Some(style.clone());
    flow.document.children.as_mut().unwrap().push(block);
    let out = pdf(&flow, data());
    let text = stream_text(&out);
    assert!(
        text.contains("(QUIET)") && text.contains("(WORDS)"),
        "flow text is cased: {text}"
    );
    assert!(
        !text.contains("(quiet)") && !text.contains("(words)"),
        "the source casing never reaches the page: {text}"
    );

    let mut positioned = positioned_image_ir(&tiny_jpeg(), &tiny_png());
    let mut leaf = Node::text("posShout", "shout here").unwrap();
    leaf.style_hints = Some(style);
    leaf.frame = Some(Frame::new(
        MmSigned::from_f64(5.0).unwrap(),
        MmSigned::from_f64(35.0).unwrap(),
        Mm::from_f64(30.0).unwrap(),
        Mm::from_f64(10.0).unwrap(),
    ));
    positioned.document.children.as_mut().unwrap().push(leaf);
    positioned.validate().expect("positioned fixture validates");
    let out = pdf(&positioned, data());
    let text = stream_text(&out);
    assert!(
        text.contains("(SHOUT)") && text.contains("(HERE)"),
        "positioned text is cased: {text}"
    );
    assert!(
        !text.contains("(shout)") && !text.contains("(here)"),
        "the source casing never reaches the page: {text}"
    );
}

/// WP9 images: a PNG with alpha writes `/SMask N 0 R` and `N` really is the
/// mask stream — a DeviceGray XObject of one byte per pixel, holding the alpha
/// plane. Guards the object numbering the writer derives from push order.
#[test]
fn png_alpha_smask_reference_points_at_the_mask_object() {
    let ir = positioned_image_ir(&tiny_jpeg(), &tiny_png());
    let out = pdf(&ir, data());
    let objects = image_object_headers(&stream_text(&out));
    let (image_num, image_header) = objects
        .iter()
        .find(|(_, header)| header.contains("/DeviceRGB") && header.contains("/SMask"))
        .expect("the PNG image object carries an /SMask reference");
    let mask_num: u32 = image_header
        .split("/SMask ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .expect("the /SMask reference parses");
    assert_ne!(*image_num, mask_num, "the mask is its own object");

    let (_, mask_header) = objects
        .iter()
        .find(|(number, _)| *number == mask_num)
        .expect("the /SMask reference resolves to an object");
    assert!(
        mask_header.contains("/ColorSpace /DeviceGray"),
        "the mask is a grayscale image: {mask_header}"
    );
    assert!(
        mask_header.contains("/Width 2") && mask_header.contains("/Height 2"),
        "the mask keeps the image geometry: {mask_header}"
    );
    assert!(
        mask_header.contains("/Length 4"),
        "one alpha byte per pixel: {mask_header}"
    );

    // The stream payload is the alpha plane: pixels 1-3 opaque, pixel 4 at 50%.
    let needle = format!("\n{mask_num} 0 obj\n");
    let start = out
        .bytes
        .windows(needle.len())
        .position(|w| w == needle.as_bytes())
        .expect("the mask object is serialized");
    let body = &out.bytes[start..];
    let payload_at = body
        .windows(b"stream\n".len())
        .position(|w| w == b"stream\n")
        .expect("the mask object carries a stream")
        + b"stream\n".len();
    assert_eq!(&body[payload_at..payload_at + 4], &[255, 255, 255, 128]);
}

#[test]
fn rich_runs_switch_faces_in_the_pdf() {
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("richTitle", "").unwrap().with_runs(vec![
            TextRun::styled(
                "Bold ",
                RunStyle {
                    bold: Some(true),
                    ..RunStyle::default()
                },
            ),
            TextRun::plain("and plain"),
        ]));
    let out = pdf(&ir, data());
    let text = stream_text(&out);
    // Both faces are embedded: the run's style switches the face inside one
    // text node (the default body face is Times-Roman; bold → Times-Bold).
    assert!(text.contains("/BaseFont /Times-Roman"), "{text}");
    assert!(text.contains("/BaseFont /Times-Bold"), "{text}");
    assert!(text.contains("(Bold)"), "the bold run's bytes");
    assert!(
        text.contains("(and)") && text.contains("(plain)"),
        "the plain run's bytes (split into words): {text}"
    );
}

// PR3 (docs/FORMAT.md §Layout behavior tokens): the PDF executes grow-to-fit
// (the following baseline shifts), the rotation matrix, the shadow preset and
// the rounded path.
fn token_layout_ir() -> ProjectIr {
    use rpt_core::{Frame, Layout, Margins, Meta, Mm, MmSigned, PageSetup, PageSize, PresetSize};
    let frame = |x: f64, y: f64, w: f64, h: f64| {
        Frame::new(
            MmSigned::from_f64(x).unwrap(),
            MmSigned::from_f64(y).unwrap(),
            Mm::from_f64(w).unwrap(),
            Mm::from_f64(h).unwrap(),
        )
    };
    let style = |value: serde_json::Value| Some(serde_json::from_value(value).unwrap());
    let mut grow = Node::text(
        "grow",
        "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu",
    )
    .unwrap()
    .framed(frame(10.0, 10.0, 30.0, 8.0));
    grow.style_hints = style(json!({ "fontSize": 10, "canGrow": true }));
    let mut after = Node::text("after", "AFTER")
        .unwrap()
        .framed(frame(10.0, 50.0, 30.0, 8.0));
    after.style_hints = style(json!({ "fontSize": 10 }));
    let mut rotated = Node::text("rotated", "SIDE")
        .unwrap()
        .framed(frame(100.0, 10.0, 10.0, 40.0));
    rotated.style_hints = style(json!({ "fontSize": 10, "textRotation": 90 }));
    let mut shadow = Node::text("shadow", "SHADOW")
        .unwrap()
        .framed(frame(10.0, 120.0, 40.0, 10.0));
    shadow.style_hints = style(json!({
        "fontSize": 10,
        "background": "#eef",
        "dropShadow": true,
        "cornerRadius": 3
    }));
    let root = Node::section("root", vec![grow, after, rotated, shadow])
        .unwrap()
        .framed(frame(0.0, 0.0, 190.0, 277.0));
    ProjectIr {
        schema_version: IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            name: "tokens".to_string(),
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
        document: root,
        bindings: Vec::new(),
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    }
}

#[test]
fn layout_behavior_tokens_render_in_the_pdf() {
    let out = pdf(&token_layout_ir(), json!({}));
    let text = stream_text(&out);
    assert!(out.ok, "{:?}", out.errors);

    // Grow-to-fit: the following "AFTER" baseline sits lower than in the
    // control render (PDF y grows upward, so a larger top means a smaller y).
    let mut control = token_layout_ir();
    control.document.children.as_mut().unwrap()[0]
        .style_hints
        .as_mut()
        .unwrap()
        .can_grow = None;
    let control = pdf(&control, json!({}));
    let (_, grown_y) = tm_of(&text, "AFTER");
    let (_, control_y) = tm_of(&stream_text(&control), "AFTER");
    assert!(
        grown_y < control_y - 1.0,
        "grown {grown_y} vs authored {control_y}"
    );

    // Rotation: the 90° CCW text matrix (baseline up, glyph up left).
    assert!(text.contains("0 1 -1 0"), "rotation matrix: {text}");
    assert!(text.contains("(SIDE)"));

    // Drop shadow: the translucent ExtGState fill behind the box.
    assert!(
        text.contains("/ExtGState << /GS1 << /ca 0.35 >> >>"),
        "{text}"
    );
    assert!(text.contains("q /GS1 gs"), "{text}");

    // Corner radius: the rounded path (cubic curves) and the leaf's own
    // background fill (a text leaf paints its box in the positioned PDF).
    assert!(text.contains(" c "), "rounded path: {text}");
    assert!(text.contains("0.93 0.93 1 rg"), "leaf background: {text}");
}

#[test]
fn can_grow_grows_repeat_rows_in_the_pdf() {
    use rpt_core::{
        Binding, Frame, Layout, Margins, Meta, Mm, MmSigned, Node, NodeId, PageSetup, PageSize,
        PresetSize, Repeat,
    };
    let frame = |x: f64, y: f64, w: f64, h: f64| {
        Frame::new(
            MmSigned::from_f64(x).unwrap(),
            MmSigned::from_f64(y).unwrap(),
            Mm::from_f64(w).unwrap(),
            Mm::from_f64(h).unwrap(),
        )
    };
    let mut child = Node::field("note")
        .unwrap()
        .framed(frame(0.0, 0.0, 20.0, 4.0));
    child.style_hints =
        Some(serde_json::from_value(json!({ "fontSize": 10, "canGrow": true })).unwrap());
    let repeat = Node::repeat("rows", vec![child])
        .unwrap()
        .framed(frame(0.0, 0.0, 60.0, 10.0));
    let root = Node::section("root", vec![repeat])
        .unwrap()
        .framed(frame(0.0, 0.0, 190.0, 277.0));
    let ir = ProjectIr {
        schema_version: IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            name: "row-grow".to_string(),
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
        document: root,
        bindings: vec![Binding {
            node_id: NodeId::new("note").unwrap(),
            field_path: "item.note".to_string(),
            expr: None,
        }],
        repeats: vec![Repeat {
            node_id: NodeId::new("rows").unwrap(),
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
    let out = pdf(
        &ir,
        json!({
            "items": [
                { "note": "alpha beta gamma delta epsilon zeta eta theta iota kappa" },
                { "note": "second" },
                { "note": "third" }
            ]
        }),
    );
    assert!(out.ok, "{:?}", out.errors);
    let text = stream_text(&out);
    let (_, alpha) = tm_of(&text, "alpha");
    let (_, second) = tm_of(&text, "second");
    let (_, third) = tm_of(&text, "third");
    let ten_mm = 10.0 * 72.0 / 25.4;
    // PDF y grows upward: the later row is lower (smaller y). The first row's
    // long note grew past the authored 10 mm, so the second row sits below it
    // by the grown height; the short rows keep the authored stride.
    assert!(
        alpha - second > ten_mm,
        "the grown row shifts the next one: {} vs {ten_mm}",
        alpha - second
    );
    assert!(
        ((second - third) - ten_mm).abs() < 0.5,
        "a short row keeps the authored stride: {}",
        second - third
    );
}

#[test]
fn positioned_tables_draw_borders_and_backgrounds() {
    use rpt_core::{
        Binding, CustomSize, Field, FieldType, Frame, Layout, Margins, Meta, Mm, MmSigned, Node,
        NodeId, PageSetup, PageSize,
    };
    let frame = |x: f64, y: f64, w: f64, h: f64| {
        Frame::new(
            MmSigned::from_f64(x).unwrap(),
            MmSigned::from_f64(y).unwrap(),
            Mm::from_f64(w).unwrap(),
            Mm::from_f64(h).unwrap(),
        )
    };
    let mut ir = ProjectIr {
        schema_version: IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            importer: None,
            name: "Tables".to_string(),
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
        document: Node::section("root", Vec::new())
            .unwrap()
            .framed(frame(0.0, 0.0, 90.0, 40.0)),
        bindings: vec![Binding {
            node_id: NodeId::new("cellField").unwrap(),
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
    ir.document.children = Some(vec![
        Node::table(
            "grid",
            TableDef {
                columns: vec![Mm::from_f64(30.0).unwrap(), Mm::from_f64(30.0).unwrap()],
                rows: vec![TableRow {
                    cells: vec![
                        TableCell {
                            children: vec![
                                Node::field("cellField")
                                    .unwrap()
                                    .framed(frame(0.0, 0.0, 10.0, 5.0)),
                            ],
                            col_span: None,
                            row_span: None,
                            style_hints: Some(
                                serde_json::from_value(json!({
                                    "backgroundColor": "#eef",
                                    "borderTop": {"style": "solid", "width": 1.0}
                                }))
                                .unwrap(),
                            ),
                        },
                        TableCell {
                            children: vec![
                                Node::text("noteCell", "note")
                                    .unwrap()
                                    .framed(frame(0.0, 0.0, 10.0, 5.0)),
                            ],
                            col_span: None,
                            row_span: None,
                            style_hints: None,
                        },
                    ],
                }],
            },
        )
        .unwrap()
        .framed(frame(10.0, 10.0, 60.0, 10.0)),
    ]);
    ir.validate().expect("table fixture validates");
    let out = pdf(&ir, json!({ "name": "Ada" }));
    let text = stream_text(&out);
    // The cell background paints and the border line strokes.
    assert!(text.contains(" re f"), "cell background fill: {text}");
    assert!(text.contains(" RG "), "border stroke: {text}");
    // Cell leaf content reaches the stream with the row data.
    assert!(text.contains("(Ada)"), "cell field value: {text}");
    assert!(text.contains("(note)"), "cell text leaf: {text}");
}
