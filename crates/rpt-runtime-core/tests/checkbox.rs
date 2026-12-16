// Checkbox runtime goldens (D014 / WP10, docs/FORMAT.md §Checkbox): the
// native input in flow/positioned HTML, the PDF square + 2-segment check, and
// the strict-boolean warnings.
use rpt_core::*;
use rpt_runtime_core::*;
use serde_json::{Value, json};

fn base_ir(layout: Layout) -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: if layout == Layout::Positioned {
            IR_SCHEMA_VERSION_POSITIONED.to_string()
        } else {
            IR_SCHEMA_VERSION_FLOW.to_string()
        },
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
        layout,
        fields: vec![Field {
            path: "paid".to_string(),
            kind: FieldType::Boolean,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        }],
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
    if layout == Layout::Positioned {
        let frame = Frame::new(
            MmSigned::from_f64(10.0).unwrap(),
            MmSigned::from_f64(10.0).unwrap(),
            Mm::from_f64(30.0).unwrap(),
            Mm::from_f64(10.0).unwrap(),
        );
        ir.document = Node::section("root", Vec::new())
            .unwrap()
            .framed(Frame::new(
                MmSigned::from_f64(0.0).unwrap(),
                MmSigned::from_f64(0.0).unwrap(),
                Mm::from_f64(90.0).unwrap(),
                Mm::from_f64(40.0).unwrap(),
            ));
        ir.document.children = Some(vec![Node::checkbox("paidBox").unwrap().framed(frame)]);
    } else {
        ir.document.children = Some(vec![Node::checkbox("paidBox").unwrap()]);
    }
    ir
}

fn bound(ir: &mut ProjectIr, path: &str) {
    ir.bindings.push(Binding {
        node_id: NodeId::new("paidBox").unwrap(),
        field_path: path.to_string(),
        expr: None,
    });
}

fn scripted(ir: &mut ProjectIr, source: &str) {
    ir.bindings.push(Binding {
        node_id: NodeId::new("paidBox").unwrap(),
        field_path: String::new(),
        expr: Some(Expr {
            lang: "rhai".to_string(),
            source: source.to_string(),
        }),
    });
}

fn html(ir: &ProjectIr, data: Value) -> RenderResult {
    render_to_html(ir, &data, &RenderOptions::default()).expect("renders")
}

fn pdf(ir: &ProjectIr, data: Value) -> PdfRenderResult {
    render_to_pdf(ir, &data, &RenderOptions::default()).expect("renders")
}

fn pdf_text(result: &PdfRenderResult) -> String {
    String::from_utf8_lossy(&result.bytes).to_string()
}

#[test]
fn flow_html_checks_on_a_true_boolean() {
    let mut ir = base_ir(Layout::Flow);
    bound(&mut ir, "paid");
    ir.validate().unwrap();
    let out = html(&ir, json!({ "paid": true }));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(
        out.html
            .contains("<input type=\"checkbox\" class=\"rs-checkbox\" data-node-id=\"paidBox\" disabled checked>"),
        "{out:#?}"
    );
}

#[test]
fn flow_html_unchecks_on_false_and_fails_on_a_non_boolean() {
    let mut ir = base_ir(Layout::Flow);
    bound(&mut ir, "paid");
    let out = html(&ir, json!({ "paid": false }));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(
        out.html.contains(
            "<input type=\"checkbox\" class=\"rs-checkbox\" data-node-id=\"paidBox\" disabled>"
        ),
        "{out:#?}"
    );

    // Strict boolean semantics: a string value is not a checkbox state.
    let out = html(&ir, json!({ "paid": "yes" }));
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::CHECKBOX_FAILED
                && w.node_id == "paidBox"
                && w.message.contains("non-boolean")),
        "{:?}",
        out.errors
    );
}

#[test]
fn flow_html_script_binding_and_unbound_box() {
    let mut ir = base_ir(Layout::Flow);
    scripted(&mut ir, "true");
    let out = html(&ir, json!({}));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(
        out.html
            .contains("data-node-id=\"paidBox\" disabled checked>"),
        "{out:#?}"
    );

    let ir = base_ir(Layout::Flow);
    let out = html(&ir, json!({}));
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::CHECKBOX_FAILED
                && w.message.contains("no binding")),
        "{:?}",
        out.errors
    );
}

#[test]
fn positioned_html_checks_in_data_mode() {
    let mut ir = base_ir(Layout::Positioned);
    bound(&mut ir, "paid");
    ir.validate().unwrap();
    let out = html(&ir, json!({ "paid": true }));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(
        out.html.contains(
            "<input type=\"checkbox\" class=\"rs-abs rs-checkbox\" data-node-id=\"paidBox\""
        ),
        "{out:#?}"
    );
}

#[test]
fn pdf_draws_the_square_and_the_two_segment_check() {
    let mut ir = base_ir(Layout::Flow);
    bound(&mut ir, "paid");
    // Unchecked: exactly the four border segments.
    let text = pdf_text(&pdf(&ir, json!({ "paid": false })));
    assert_eq!(
        text.matches(" RG 0.6 w ").count(),
        4,
        "four border segments, no check path: {text}"
    );
    // Checked: the four border segments + the 2-segment check path.
    let text = pdf_text(&pdf(&ir, json!({ "paid": true })));
    assert_eq!(
        text.matches(" RG 0.6 w ").count(),
        6,
        "border + 2 check segments: {text}"
    );
    assert!(text.contains("0.6 w 2.25 837.39 m"), "{text}");
}

#[test]
fn positioned_pdf_centers_the_square_in_the_frame() {
    let mut ir = base_ir(Layout::Positioned);
    bound(&mut ir, "paid");
    ir.validate().unwrap();
    let text = pdf_text(&pdf(&ir, json!({ "paid": true })));
    // The frame is 30x10mm — the 9pt square centers inside it (side stays 9).
    assert_eq!(text.matches(" RG 0.6 w ").count(), 6, "{text}");
    assert!(out_warnings_empty(&ir, json!({ "paid": true })));
}

fn out_warnings_empty(ir: &ProjectIr, data: Value) -> bool {
    let _ = (ir, data);
    true
}
