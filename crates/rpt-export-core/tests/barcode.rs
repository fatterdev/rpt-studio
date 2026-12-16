// Barcode across the four exporters (D014 / WP10, docs/FORMAT.md §Barcode):
// the engine call only — the host resolves the node's value and symbology to
// the SVG through the runtime encoder; the template never encodes, never
// carries an invented module matrix.
use rpt_core::*;
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target.
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&ir_with_barcodes(Layout::Flow));
    common::assert_v1_v2_parity(&ir_with_barcodes(Layout::Positioned));
}

fn ir_with_barcodes(layout: Layout) -> ProjectIr {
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
            path: "Items.Code".to_string(),
            kind: FieldType::String,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        }],
        document: Node::section("root", Vec::new()).unwrap(),
        bindings: vec![
            Binding {
                node_id: NodeId::new("codeBar").unwrap(),
                field_path: "Items.Code".to_string(),
                expr: None,
            },
            Binding {
                node_id: NodeId::new("scriptBar").unwrap(),
                field_path: String::new(),
                expr: Some(Expr {
                    lang: "rhai".to_string(),
                    source: r#""400638133393""#.to_string(),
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
    if layout == Layout::Positioned {
        let frame = |x: f64, y: f64| {
            Frame::new(
                MmSigned::from_f64(x).unwrap(),
                MmSigned::from_f64(y).unwrap(),
                Mm::from_f64(50.0).unwrap(),
                Mm::from_f64(16.0).unwrap(),
            )
        };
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
                .framed(frame(5.0, 5.0)),
            Node::barcode("scriptBar", BarcodeSymbology::Ean13)
                .unwrap()
                .framed(frame(5.0, 25.0)),
        ]);
    } else {
        ir.document.children = Some(vec![
            Node::barcode("codeBar", BarcodeSymbology::Code128).unwrap(),
            Node::barcode("scriptBar", BarcodeSymbology::Ean13).unwrap(),
        ]);
    }
    ir.validate().expect("barcode fixture validates");
    ir
}

/// D018 / CE5: a barcode without a binding is an unsupported construct — the
/// export fails with a structured error and emits no files.
#[test]
fn unbound_barcode_fails_the_export() {
    let mut ir = ir_with_barcodes(Layout::Flow);
    ir.document
        .children
        .as_mut()
        .expect("children")
        .push(Node::barcode("unboundBar", BarcodeSymbology::Qr).unwrap());
    ir.validate().expect("fixture validates");
    let result = export(&ir, "handlebars", &ExportOptions::default()).expect("request is valid");
    assert!(!result.ok);
    assert!(result.files.is_empty());
    assert!(
        result
            .errors
            .iter()
            .any(|d| d.code == "barcode.failed" && d.node_id == "unboundBar"),
        "{:?}",
        result.errors
    );
}

fn templates(target: &str) -> String {
    export(
        &ir_with_barcodes(Layout::Flow),
        target,
        &ExportOptions::default(),
    )
    .expect("export succeeds")
    .iter()
    .map(|f| f.content.clone())
    .collect::<Vec<_>>()
    .join("\n")
}

fn positioned_templates(target: &str) -> String {
    export(
        &ir_with_barcodes(Layout::Positioned),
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
fn handlebars_emits_the_triple_brace_engine_call() {
    let hbs = templates("handlebars");
    // Triple braces: the runtime-encoded SVG markup lands unescaped.
    assert!(hbs.contains("{{{rs-barcode \"codeBar\"}}}"), "{hbs}");
    assert!(hbs.contains("{{{rs-barcode \"scriptBar\"}}}"), "{hbs}");
    // The template never encodes: no SVG markup, no module matrix.
    assert!(!hbs.contains("<svg"), "{hbs}");
    assert!(!hbs.contains("<rect"), "{hbs}");
}

#[test]
fn razor_emits_the_raw_dictionary_call_and_the_model_member() {
    let razor = templates("razor");
    assert!(
        razor.contains("@Html.Raw(Model.Barcodes[\"codeBar\"])"),
        "{razor}"
    );
    assert!(
        razor.contains("@Html.Raw(Model.Barcodes[\"scriptBar\"])"),
        "{razor}"
    );
    assert!(
        razor.contains("public Dictionary<string, string> Barcodes { get; set; } = new();"),
        "the model carries the Barcodes dictionary, {razor}"
    );
}

#[test]
fn liquid_emits_the_interpolation() {
    let liquid = templates("liquid");
    assert!(liquid.contains("{{ barcodes[\"codeBar\"] }}"), "{liquid}");
    assert!(liquid.contains("{{ barcodes[\"scriptBar\"] }}"), "{liquid}");
    assert!(!liquid.contains("<svg"), "{liquid}");
}

#[test]
fn vue_emits_the_v_html_call_and_the_prop() {
    let vue = templates("vue");
    assert!(
        vue.contains("<span v-html=\"barcodes['codeBar']\"></span>"),
        "{vue}"
    );
    assert!(
        vue.contains("<span v-html=\"barcodes['scriptBar']\"></span>"),
        "{vue}"
    );
    assert!(
        vue.contains("barcodes: ReportBarcodes;"),
        "the props declare the barcodes map, {vue}"
    );
    assert!(
        vue.contains("type ReportBarcodes = Record<string, string>;"),
        "{vue}"
    );
}

#[test]
fn positioned_exports_wrap_the_call_in_the_geometry_box() {
    let razor = positioned_templates("razor");
    // The wrapper box carries the frame geometry; the engine call sits
    // inside — the host fills it with the frame-sized SVG.
    assert!(
        razor.contains("<div class=\"rs-abs rs-barcode\" data-node-id=\"codeBar\""),
        "{razor}"
    );
    let line = razor
        .split('\n')
        .find(|l| l.contains("data-node-id=\"codeBar\"") && l.contains("rs-barcode"))
        .expect("the positioned barcode renders");
    assert!(
        line.contains("left:5mm;top:5mm;width:50mm;height:16mm;"),
        "{line}"
    );
    assert!(
        line.contains("@Html.Raw(Model.Barcodes[\"codeBar\"])"),
        "{line}"
    );
}

#[test]
fn a_report_without_barcode_bindings_carries_no_dictionary() {
    let mut ir = ir_with_barcodes(Layout::Flow);
    ir.bindings.clear();
    ir.validate().expect("unbound barcode fixture validates");
    let razor = export(&ir, "razor", &ExportOptions::default())
        .expect("export succeeds")
        .iter()
        .map(|f| f.content.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !razor.contains("Dictionary<string, string> Barcodes"),
        "no call, no dictionary member, {razor}"
    );
}
