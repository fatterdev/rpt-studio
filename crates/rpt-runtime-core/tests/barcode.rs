// Barcode runtime goldens (D014 / WP10, docs/FORMAT.md §Barcode): the
// encoder module patterns (pinned against the canonical Code 128 / Code 39 /
// EAN-13 tables and the `qrcode` crate), the HTML SVG surfaces, and the PDF
// rect drawing — the bars ship in the same WP as the kind.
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
            name: "barcodes".to_string(),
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
            path: "code".to_string(),
            kind: FieldType::String,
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
            Mm::from_f64(60.0).unwrap(),
            Mm::from_f64(20.0).unwrap(),
        );
        ir.document = Node::section("root", Vec::new())
            .unwrap()
            .framed(Frame::new(
                MmSigned::from_f64(0.0).unwrap(),
                MmSigned::from_f64(0.0).unwrap(),
                Mm::from_f64(90.0).unwrap(),
                Mm::from_f64(40.0).unwrap(),
            ));
        ir.document.children = Some(vec![
            Node::barcode("codeBar", BarcodeSymbology::Code128)
                .unwrap()
                .framed(frame),
        ]);
    } else {
        ir.document.children = Some(vec![
            Node::barcode("codeBar", BarcodeSymbology::Code128).unwrap(),
        ]);
    }
    ir
}

fn bound(ir: &mut ProjectIr, path: &str) {
    ir.bindings.push(Binding {
        node_id: NodeId::new("codeBar").unwrap(),
        field_path: path.to_string(),
        expr: None,
    });
}

fn scripted(ir: &mut ProjectIr, source: &str) {
    ir.bindings.push(Binding {
        node_id: NodeId::new("codeBar").unwrap(),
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

fn pdf_text(ir: &ProjectIr, data: Value) -> String {
    let result = render_to_pdf(ir, &data, &RenderOptions::default()).expect("renders");
    String::from_utf8_lossy(&result.bytes).to_string()
}

// ---------------------------------------------------------------------------
// Encoder unit goldens: the module patterns follow the canonical tables
// (Code 128 widths per ISO/IEC 15417; Code 39 encodings per ISO/IEC 16388,
// cross-checked against the zxing reference decoder; EAN-13 L/G/R codes).
// ---------------------------------------------------------------------------

fn bits(matrix: &BarcodeMatrix) -> String {
    matrix
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|d| if *d { '1' } else { '0' })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("|")
}

/// One Code 128 symbol from its six run widths (bar first): the bit expansion
/// the table pins.
fn code128_symbol(widths: &str) -> String {
    let mut out = String::new();
    for (i, d) in widths.chars().enumerate() {
        let dark = i % 2 == 0;
        for _ in 0..d.to_digit(10).unwrap() {
            out.push(if dark { '1' } else { '0' });
        }
    }
    out
}

#[test]
fn code128_b_encodes_a_with_the_canonical_patterns() {
    // Start B (211214) + 'A' (111323) + check (104 + 33 = 137 % 103 = 34 →
    // 131123) + stop (2331112): 11+11+11+13 = 46 modules.
    let m = barcode_modules(BarcodeSymbology::Code128, "A").expect("encodes");
    assert_eq!(m.rows.len(), 1);
    assert_eq!(m.cols(), 46);
    assert_eq!(m.quiet, 2);
    let expected = format!(
        "{}{}{}{}",
        code128_symbol("211214"),
        code128_symbol("111323"),
        code128_symbol("131123"),
        code128_symbol("2331112")
    );
    assert_eq!(bits(&m), expected);
}

#[test]
fn code128_c_encodes_digit_pairs() {
    // Start C (211232) + 12 (112232) + 34 (131123) + check
    // (105 + 12 + 68 = 185 % 103 = 82 → 121241) + stop: 68 modules.
    let m = barcode_modules(BarcodeSymbology::Code128, "1234").expect("encodes");
    let expected = format!(
        "{}{}{}{}{}",
        code128_symbol("211232"),
        code128_symbol("112232"),
        code128_symbol("131123"),
        code128_symbol("121241"),
        code128_symbol("2331112")
    );
    assert_eq!(bits(&m), expected);
}

#[test]
fn code128_rejects_out_of_charset_and_empty() {
    let err = barcode_modules(BarcodeSymbology::Code128, "café").expect_err("rejects é");
    assert!(err.contains("ASCII 32-126"), "{err}");
    assert!(
        barcode_modules(BarcodeSymbology::Code128, "")
            .err()
            .is_some()
    );
}

#[test]
fn code39_expands_the_iso_wide_narrow_elements() {
    // '*' (0x094: bar n, space w, bar n, space n, bar w, space n, bar w,
    // space n, bar n) — narrow 1 module, wide 3, plus the inter-character
    // gap; "A" = * + gap + A + gap + * = 15+1+15+1+15 = 47 modules.
    let m = barcode_modules(BarcodeSymbology::Code39, "A").expect("encodes");
    assert_eq!(m.cols(), 47);
    let asterisk = "1.000.1.0.111.0.111.0.1".replace('.', "");
    let letter_a = "111.0.1.0.1.000.1.0.111".replace('.', "");
    let gap = "0";
    let expected = format!("{asterisk}{gap}{letter_a}{gap}{asterisk}");
    assert_eq!(bits(&m), expected);
}

#[test]
fn code39_rejects_lowercase() {
    let err = barcode_modules(BarcodeSymbology::Code39, "abc").expect_err("rejects a-z");
    assert!(err.contains("0-9 A-Z"), "{err}");
}

#[test]
fn ean13_builds_the_95_module_symbol_and_validates_the_check_digit() {
    // The canonical example: 4006381333931 (first digit 4 → parity LGLLGG).
    let m = barcode_modules(BarcodeSymbology::Ean13, "4006381333931").expect("encodes");
    assert_eq!(m.cols(), 95);
    let b = bits(&m);
    assert!(b.starts_with("101"), "{b}"); // left guard
    assert_eq!(&b[3..10], "0001101"); // L0
    assert_eq!(&b[10..17], "0100111"); // G0
    assert_eq!(&b[45..50], "01010"); // center
    assert_eq!(&b[92..], "101"); // right guard
    // 12 digits: the check digit is computed, never guessed.
    let m12 = barcode_modules(BarcodeSymbology::Ean13, "400638133393").expect("encodes");
    assert_eq!(bits(&m12), b);
    // A wrong check digit is a producer lie, not a silent fix.
    assert!(barcode_modules(BarcodeSymbology::Ean13, "4006381333932").is_err());
}

#[test]
fn qr_encodes_a_square_matrix() {
    let m = barcode_modules(BarcodeSymbology::Qr, "hello").expect("encodes");
    assert!(m.rows.len() >= 21, "{}", m.rows.len());
    assert_eq!(m.rows.len(), m.cols());
    assert_eq!(m.quiet, 4);
    // Finder patterns: the top-left 7-module square corners are dark with a
    // white ring inside — spot-check the corner module and its guard ring.
    assert!(m.rows[0][0], "finder corner is dark");
    assert!(!m.rows[7][0], "finder separator stays white");
}

// ---------------------------------------------------------------------------
// Runtime surfaces
// ---------------------------------------------------------------------------

#[test]
fn flow_html_renders_the_natural_svg() {
    let mut ir = base_ir(Layout::Flow);
    bound(&mut ir, "code");
    ir.validate().unwrap();
    let out = html(&ir, json!({ "code": "A" }));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    // Natural extents: (46 + 2×2 quiet) × 0.5 mm wide, 12 mm bar height; the
    // viewBox height is the single row (the 1-D quiet zone is horizontal
    // only — the bars span the full height).
    assert!(
        out.html.contains(
            "<svg class=\"rs-barcode\" data-node-id=\"codeBar\" width=\"25mm\" height=\"12mm\" viewBox=\"0 0 50 1\""
        ),
        "{out:#?}"
    );
    // One rect per merged run of the 46-module symbol (3+3+3 runs + the
    // stop pattern's four bars).
    assert_eq!(out.html.matches("<rect ").count(), 13, "{out:#?}");
}

#[test]
fn flow_html_fails_on_a_non_text_value() {
    let mut ir = base_ir(Layout::Flow);
    bound(&mut ir, "code");
    let out = html(&ir, json!({ "code": true }));
    assert!(!out.ok);
    assert!(out.html.is_empty(), "no partial HTML");
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::BARCODE_FAILED
                && w.node_id == "codeBar"
                && w.message.contains("non-text"))
    );
}

#[test]
fn flow_html_fails_on_an_encoder_rejection_and_on_missing_data() {
    let mut ir = base_ir(Layout::Flow);
    // The symbology is Code 128; an out-of-charset value is an encoder
    // rejection (structured error), never a guessed symbol.
    bound(&mut ir, "code");
    let out = html(&ir, json!({ "code": "café" }));
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::BARCODE_FAILED
                && w.message.contains("could not be encoded"))
    );
    let out = html(&ir, json!({}));
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::BARCODE_FAILED
                && w.message.contains("no value there"))
    );
    // A fresh unbound node: the structured "no binding" error.
    let ir = base_ir(Layout::Flow);
    let out = html(&ir, json!({}));
    assert!(!out.ok);
    assert!(
        out.errors
            .iter()
            .any(|w| w.code == rpt_runtime_core::codes::BARCODE_FAILED
                && w.message.contains("no binding"))
    );
}

#[test]
fn flow_html_script_binding_and_positioned_fill() {
    let mut ir = base_ir(Layout::Flow);
    scripted(&mut ir, r#""1234""#);
    let out = html(&ir, json!({}));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(out.html.contains("data-node-id=\"codeBar\""), "{out:#?}");

    let mut ir = base_ir(Layout::Positioned);
    bound(&mut ir, "code");
    ir.validate().unwrap();
    let out = html(&ir, json!({ "code": "A" }));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    // The wrapper box carries the frame geometry; the inner SVG stretches
    // over it (module-unit viewBox, no aspect lock).
    assert!(
        out.html.contains("<div class=\"rs-abs rs-barcode\" data-node-id=\"codeBar\" style=\"left:10mm;top:10mm;width:60mm;height:20mm;\">"),
        "{out:#?}"
    );
    assert!(
        out.html.contains(
            "<svg width=\"100%\" height=\"100%\" viewBox=\"0 0 50 1\" preserveAspectRatio=\"none\""
        ),
        "{out:#?}"
    );
}

#[test]
fn pdf_draws_one_rect_per_merged_run() {
    let mut ir = base_ir(Layout::Flow);
    bound(&mut ir, "code");
    ir.validate().unwrap();
    let text = pdf_text(&ir, json!({ "code": "A" }));
    // 11 runs → 11 `re f` fills, all black (0 0 0 rg), sized to the module
    // grid: total width (46+4)×0.5mm = 25mm = 70.87pt.
    assert_eq!(text.matches(" re f").count(), 13, "{text}");
    assert_eq!(text.matches("0 0 0 rg ").count(), 13, "{text}");
    assert!(text.contains("2.83 807.87 2.83 34.02 re f"), "{text}");
}

#[test]
fn positioned_pdf_fills_the_frame_box() {
    let mut ir = base_ir(Layout::Positioned);
    bound(&mut ir, "code");
    ir.validate().unwrap();
    let text = pdf_text(&ir, json!({ "code": "A" }));
    // The frame is 60×20mm; the module grid scales to it (first run starts
    // at the quiet margin: x = 10mm + 2×(60/50)mm = 12.4mm ≈ 35.15pt).
    assert_eq!(text.matches(" re f").count(), 13, "{text}");
    assert!(text.contains("35.15 "), "{text}");
}
