//! Parity gate (D015 / WP16, docs/formats/rpts-v2.md §10): a legacy document
//! and its in-memory migrated v2 form produce the same HTML, the same warning
//! list and byte-identical PDF. The fixtures are programmatic v1 documents
//! covering every closed construct plus `samples/blank/report.rpts`.

#![recursion_limit = "256"]

use std::collections::BTreeMap;

use rpt_core::{
    Asset, BarcodeSymbology, Binding, ChartDef, ChartKind, ChartSeries, Condition,
    ConditionOperator, CrosstabDef, Expr, Field, FieldFormat, FieldType, FormatKind, Frame,
    GroupDef, Layout, Margins, Meta, Mm, MmSigned, Node, NodeId, NodeKind, PageSetup, PageSize,
    ProjectIr, Repeat, SectionRole, SortDir, TableCell, TableDef, TableRow, TextRun, TotalDef,
    TotalKind, TotalScope, Visibility,
};
use rpt_runtime_core::{
    RenderOptions, RuntimeTemplate, render_template_to_html, render_template_to_pdf,
    render_to_html, render_to_pdf,
};
use serde_json::{Value, json};

const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn png_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    let mut input = PNG_BASE64.as_bytes();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    while let [first, rest @ ..] = input {
        input = rest;
        let digit = match *first {
            b'A'..=b'Z' => *first - b'A',
            b'a'..=b'z' => *first - b'a' + 26,
            b'0'..=b'9' => *first - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        buffer = (buffer << 6) | u32::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    out
}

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

fn field(id: &str) -> Node {
    node(id, NodeKind::Field)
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

fn text(id: &str, content: &str) -> Node {
    node(id, NodeKind::Text).with_text(content)
}

fn binding(node_id: &str, path: &str) -> Binding {
    Binding {
        node_id: NodeId::new(node_id).unwrap(),
        field_path: path.to_string(),
        expr: None,
    }
}

fn expr_binding(node_id: &str, source: &str) -> Binding {
    Binding {
        node_id: NodeId::new(node_id).unwrap(),
        field_path: String::new(),
        expr: Some(Expr {
            lang: "rhai".to_string(),
            source: source.to_string(),
        }),
    }
}

fn field_def(path: &str, kind: FieldType) -> Field {
    Field::new(path, kind)
}

fn a4_page() -> PageSetup {
    PageSetup {
        size: PageSize::Preset(rpt_core::PresetSize::A4),
        margins: Margins {
            top: Mm::from_i64(20).unwrap(),
            right: Mm::from_i64(15).unwrap(),
            bottom: Mm::from_i64(20).unwrap(),
            left: Mm::from_i64(15).unwrap(),
        },
        columns: None,
        running_header: Some("{{reportName}} {page} / {pages}".to_string()),
        running_footer: None,
        show_page_numbers: Some(true),
    }
}

/// Flow fixture: data path + script, repeat with filter, conditional,
/// visibility (lowered + unresolved), totals, runs, table, checkbox, barcode,
/// crosstab, chart and the three image states (asset, placement without data).
fn flow_v1() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_FLOW.to_string(),
        meta: Meta {
            name: "Parity flow".to_string(),
            description: Some("v1/v2 parity fixture".to_string()),
            importer: Some("test".to_string()),
        },
        page_setup: a4_page(),
        layout: Layout::Flow,
        fields: vec![
            field_def("customer.name", FieldType::String),
            field_def("customer.vip", FieldType::Boolean),
            field_def("item.region", FieldType::String),
            field_def("item.quarter", FieldType::String),
            field_def("item.sku", FieldType::String),
            Field {
                format: Some(FieldFormat::new(FormatKind::Number, "#,##0")),
                ..field_def("item.qty", FieldType::Number)
            },
        ],
        document: node("root", NodeKind::Section),
        bindings: vec![
            binding("name", "customer.name"),
            binding("sku", "item.sku"),
            binding("qty", "item.qty"),
            expr_binding("gross", "field(\"item.qty\") * 2"),
            binding("cellField", "customer.name"),
            binding("check", "customer.vip"),
            binding("code", "customer.name"),
        ],
        repeats: vec![Repeat {
            node_id: NodeId::new("lines").unwrap(),
            collection_path: "items".to_string(),
            alias: "item".to_string(),
            groups: Vec::new(),
            filter: Some(Expr {
                lang: "rhai".to_string(),
                source: "field(\"item.qty\") > 0".to_string(),
            }),
        }],
        conditions: vec![Condition {
            node_id: NodeId::new("cond").unwrap(),
            field_path: "item.qty".to_string(),
            operator: ConditionOperator::Truthy,
            value: None,
        }],
        visibilities: vec![
            Visibility {
                node_id: NodeId::new("hidden").unwrap(),
                expr: Some(Expr {
                    lang: "rhai".to_string(),
                    source: "field(\"item.qty\") > 1".to_string(),
                }),
            },
            Visibility {
                node_id: NodeId::new("unresolved").unwrap(),
                expr: None,
            },
        ],
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: vec![TotalDef {
            id: "tQty".to_string(),
            node_ids: vec![NodeId::new("totalQty").unwrap()],
            kind: TotalKind::Sum,
            field_path: "item.qty".to_string(),
            scope: TotalScope::Report,
            reset_on: None,
        }],
        assets: vec![
            Asset {
                id: "img-logo".to_string(),
                media_type: "image/png".to_string(),
                data_base64: PNG_BASE64.to_string(),
            },
            Asset {
                id: "img-cell".to_string(),
                media_type: "image/png".to_string(),
                data_base64: PNG_BASE64.to_string(),
            },
        ],
    };

    let mut lines = node("lines", NodeKind::Repeat);
    lines.children = Some(vec![
        field("sku"),
        field("qty"),
        field("gross"),
        {
            let mut conditional = node("cond", NodeKind::Conditional);
            conditional.children = Some(vec![text("positive", "positive")]);
            conditional
        },
        text("hidden", "hidden when qty > 1"),
        text("unresolved", "unresolved guard"),
    ]);

    let table = TableDef {
        columns: vec![Mm::from_i64(30).unwrap(), Mm::from_i64(30).unwrap()],
        rows: vec![TableRow {
            cells: vec![
                TableCell {
                    children: vec![text("cellText", "Cell")],
                    col_span: None,
                    row_span: None,
                    style_hints: None,
                },
                TableCell {
                    children: vec![
                        field("cellField"),
                        Node {
                            asset_id: Some("img-cell".to_string()),
                            ..node("cellImage", NodeKind::Image)
                        },
                    ],
                    col_span: None,
                    row_span: None,
                    style_hints: None,
                },
            ],
        }],
    };

    let mut pivot = node("pivot", NodeKind::Crosstab);
    pivot.crosstab = Some(CrosstabDef {
        row_key_path: "item.region".to_string(),
        col_key_path: "item.quarter".to_string(),
        measure_path: "item.qty".to_string(),
        agg: TotalKind::Sum,
        totals: None,
        grid: false,
        suppress_empty_rows: false,
        suppress_empty_columns: false,
        row_keys: Vec::new(),
        col_keys: Vec::new(),
    });

    let mut chart = node("chart", NodeKind::Chart);
    chart.chart = Some(ChartDef {
        kind: ChartKind::Bar,
        category_path: "item.region".to_string(),
        series: vec![ChartSeries {
            path: "item.qty".to_string(),
            agg: TotalKind::Sum,
        }],
        empty: false,
    });

    let mut barcode = node("code", NodeKind::Barcode);
    barcode.barcode = Some(rpt_core::BarcodeDef {
        symbology: BarcodeSymbology::Code128,
    });

    let mut checkbox = node("check", NodeKind::Checkbox);
    checkbox.checkbox = Some(rpt_core::CheckboxDef::default());

    let mut logo = node("logo", NodeKind::Image);
    logo.asset_id = Some("img-logo".to_string());

    ir.document.children = Some(vec![
        text("title", "Invoice"),
        Node {
            runs: Some(vec![
                TextRun {
                    text: "Hello".to_string(),
                    style: Some(rpt_core::RunStyle {
                        bold: Some(true),
                        ..Default::default()
                    }),
                    ..TextRun::plain("")
                },
                TextRun {
                    text: "\n".to_string(),
                    style: None,
                    ..TextRun::plain("")
                },
                TextRun {
                    text: "world".to_string(),
                    style: None,
                    ..TextRun::plain("")
                },
            ]),
            ..node("rich", NodeKind::Text)
        },
        field("name"),
        field("totalQty"),
        lines,
        Node {
            table: Some(table),
            ..node("grid", NodeKind::Table)
        },
        checkbox,
        barcode,
        pivot,
        chart,
        logo,
        node("noData", NodeKind::Image),
    ]);
    ir.validate().expect("flow fixture validates");
    ir
}

/// Positioned fixture: page header/footer roles, grouped repeat with filter,
/// group-scope total in the footer band, group header reprint, image asset.
fn positioned_v1() -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            name: "Parity positioned".to_string(),
            description: None,
            importer: Some("test".to_string()),
        },
        page_setup: PageSetup {
            size: PageSize::Custom(rpt_core::CustomSize {
                width: Mm::from_i64(100).unwrap(),
                height: Mm::from_i64(60).unwrap(),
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
        fields: vec![
            field_def("item.region", FieldType::String),
            field_def("item.sku", FieldType::String),
            field_def("item.qty", FieldType::Number),
        ],
        document: node("root", NodeKind::Section).framed(frame(0.0, 0.0, 90.0, 50.0)),
        bindings: vec![binding("sku", "item.sku"), binding("qty", "item.qty")],
        repeats: vec![Repeat {
            node_id: NodeId::new("lines").unwrap(),
            collection_path: "items".to_string(),
            alias: "item".to_string(),
            groups: vec![GroupDef {
                id: "byRegion".to_string(),
                key_path: "item.region".to_string(),
                period: None,
                sort_dir: SortDir::Asc,
                repeat_header: true,
                keep_together: None,
                visible_groups_per_page: None,
                start_new_page: None,
                union: None,
                min_height_to_start_new_page: None,
                reset_page_number: None,
                header: Some(
                    node("groupHead", NodeKind::Section)
                        .framed(frame(0.0, 0.0, 90.0, 4.0))
                        .with_children(vec![
                            text("groupHeadText", "Region").framed(frame(0.0, 0.0, 90.0, 4.0)),
                        ]),
                ),
                footer: Some(
                    node("groupFoot", NodeKind::Section)
                        .framed(frame(0.0, 0.0, 90.0, 4.0))
                        .with_children(vec![
                            text("groupFootText", "Group total").framed(frame(0.0, 0.0, 45.0, 4.0)),
                            field("groupQty").framed(frame(45.0, 0.0, 45.0, 4.0)),
                        ]),
                ),
            }],
            filter: Some(Expr {
                lang: "rhai".to_string(),
                source: "field(\"item.qty\") > 0".to_string(),
            }),
        }],
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: vec![TotalDef {
            id: "tGroupQty".to_string(),
            node_ids: vec![NodeId::new("groupQty").unwrap()],
            kind: TotalKind::Sum,
            field_path: "item.qty".to_string(),
            scope: TotalScope::Group,
            reset_on: Some("item.region".to_string()),
        }],
        assets: vec![Asset {
            id: "img-logo".to_string(),
            media_type: "image/png".to_string(),
            data_base64: PNG_BASE64.to_string(),
        }],
    };

    let mut lines = node("lines", NodeKind::Repeat).framed(frame(0.0, 0.0, 90.0, 10.0));
    lines.children = Some(vec![
        field("sku").framed(frame(0.0, 0.0, 45.0, 5.0)),
        field("qty").framed(frame(45.0, 0.0, 45.0, 5.0)),
    ]);

    let mut detail = node("detailBand", NodeKind::Section).framed(frame(0.0, 0.0, 90.0, 5.0));
    detail.children = Some(vec![
        text("detailText", "inert detail").framed(frame(0.0, 0.0, 90.0, 5.0)),
    ]);

    let mut logo = node("logo", NodeKind::Image).framed(frame(0.0, 0.0, 20.0, 10.0));
    logo.asset_id = Some("img-logo".to_string());

    ir.document.children = Some(vec![
        node("pageHead", NodeKind::Section)
            .framed(frame(0.0, 0.0, 90.0, 8.0))
            .with_role(SectionRole::PageHeader)
            .with_children(vec![
                text("headText", "Header").framed(frame(0.0, 0.0, 90.0, 4.0)),
            ]),
        node("pageFoot", NodeKind::Section)
            .framed(frame(0.0, 45.0, 90.0, 5.0))
            .with_role(SectionRole::PageFooter)
            .with_children(vec![
                text("footText", "Footer").framed(frame(0.0, 0.0, 90.0, 4.0)),
            ]),
        lines,
        detail,
        logo,
    ]);
    ir.validate().expect("positioned fixture validates");
    ir
}

fn flow_data() -> Value {
    json!({
        "customer": { "name": "Ada", "vip": true },
        "items": [
            { "region": "West", "quarter": "Q1", "sku": "A-1", "qty": 3 },
            { "region": "East", "quarter": "Q1", "sku": "B-2", "qty": 0 },
            { "region": "West", "quarter": "Q1", "sku": "C-3", "qty": 5 }
        ]
    })
}

fn positioned_data() -> Value {
    let items: Vec<Value> = (0..7)
        .map(|index| {
            json!({
                "region": if index < 4 { "West" } else { "East" },
                "sku": format!("S-{index}"),
                "qty": index + 1
            })
        })
        .collect();
    json!({ "items": items })
}

fn assert_parity(ir: &ProjectIr, data: &Value) {
    let options = RenderOptions::default();
    let direct_html = render_to_html(ir, data, &options).expect("v1 html renders");
    let direct_pdf = render_to_pdf(ir, data, &options).expect("v1 pdf renders");

    let migrated = rpt_core::v2::migrate(ir).expect("v1 migrates");
    let v2_json = migrated.ir.to_json_string(false).expect("v2 serializes");
    let v2 = RuntimeTemplate::from_json_str(&v2_json, &migrated.assets).expect("v2 loads");
    let v2_html = render_template_to_html(&v2, data, &options).expect("v2 html renders");
    let v2_pdf = render_template_to_pdf(&v2, data, &options).expect("v2 pdf renders");

    assert_eq!(direct_html.html, v2_html.html, "HTML parity");
    assert_eq!(
        direct_html.warnings, v2_html.warnings,
        "HTML warning parity"
    );
    assert_eq!(direct_pdf.bytes, v2_pdf.bytes, "PDF byte parity");
    assert_eq!(direct_pdf.warnings, v2_pdf.warnings, "PDF warning parity");

    // The v1 reader path migrates through the same adapter.
    let v1_json = serde_json::to_string(ir).expect("v1 serializes");
    let v1 = RuntimeTemplate::from_json_str(&v1_json, &BTreeMap::new()).expect("v1 loads");
    let v1_html = render_template_to_html(&v1, data, &options).expect("v1 html renders");
    assert_eq!(direct_html.html, v1_html.html, "v1 JSON reader HTML parity");
    assert_eq!(
        direct_html.warnings, v1_html.warnings,
        "v1 JSON reader warning parity"
    );
    let v1_pdf = render_template_to_pdf(&v1, data, &options).expect("v1 pdf renders");
    assert_eq!(direct_pdf.bytes, v1_pdf.bytes, "v1 JSON reader PDF parity");

    // Determinism: a second render is byte-identical.
    let again = render_template_to_pdf(&v2, data, &options).expect("v2 pdf renders again");
    assert_eq!(v2_pdf.bytes, again.bytes, "PDF is deterministic");
}

#[test]
fn flow_v1_and_migrated_v2_render_identically() {
    assert_parity(&flow_v1(), &flow_data());
}

#[test]
fn positioned_v1_and_migrated_v2_render_identically() {
    assert_parity(&positioned_v1(), &positioned_data());
}

#[test]
fn blank_sample_v1_and_migrated_v2_render_identically() {
    let raw = include_str!("../../../samples/blank/report.rpts");
    let ir: ProjectIr = serde_json::from_str(raw).expect("blank sample parses");
    let data = json!({
        "customer": { "name": "Ada", "country": "UK" },
        "items": [
            { "sku": "A-1", "qty": 3 },
            { "sku": "B-2", "qty": 7 }
        ]
    });
    assert_parity(&ir, &data);
}

#[test]
fn png_fixture_is_a_valid_image() {
    // Guard the parity fixture: a corrupt payload would silently change both
    // sides of the parity and hide an asset regression.
    assert_eq!(&png_bytes()[..8], b"\x89PNG\r\n\x1a\n");
}
