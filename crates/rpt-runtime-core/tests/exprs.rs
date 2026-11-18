// WP5 (D014) acceptance: expressions evaluate identically in the runtime and
// in the preview path (the same engine via `eval_expr`), and money rides on
// Decimal end to end (`loss.numeric.f64` closed — no binary64 on money).
use rpt_core::{
    Binding, CustomSize, Expr, Field, FieldType, Layout, Margins, Meta, Mm, Node, NodeId, NodeKind,
    PageSetup, PageSize, ProjectIr, Repeat, TotalDef, TotalKind, TotalScope,
};
use rpt_runtime_core::{eval_expr, render_to_html, RenderOptions};
use serde_json::json;

fn ir_with_script(script: &str) -> ProjectIr {
    let mut ir = ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_FLOW.to_string(),
        meta: Meta {
            importer: None,
            name: "parity".to_string(),
            description: None,
        },
        page_setup: PageSetup {
            size: PageSize::Custom(CustomSize {
                width: Mm::from_i64(210).unwrap(),
                height: Mm::from_i64(297).unwrap(),
            }),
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
        fields: vec![Field {
            path: "name".to_string(),
            kind: FieldType::String,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        }],
        document: Node {
            id: NodeId::new("root").unwrap(),
            kind: NodeKind::Section,
            text: None,
            children: Some(vec![Node::field("fx").unwrap()]),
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
            
        },
        bindings: vec![Binding {
            node_id: NodeId::new("fx").unwrap(),
            field_path: String::new(),
            expr: Some(Expr {
                lang: "rhai".to_string(),
                source: script.to_string(),
            }),
        }],
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    };
    ir.validate().expect("fixture validates");
    ir
}

/// (a) The same formula gives the same value in the runtime and in the preview
/// path: `render_to_html` and `eval_expr` (the facade the designer preview
/// calls) share one engine, one cursor contract.
#[test]
fn formula_value_matches_runtime_and_preview() {
    let script = "to_upper(field(\"name\")) + \" (\" + len(field(\"name\")) + \")\"";
    let ir = ir_with_script(script);
    let data = json!({ "name": "Ada" });

    let rendered = render_to_html(&ir, &data, &RenderOptions::default()).expect("runtime renders");
    assert!(rendered.html.contains(">ADA (3)<"), "{:?}", rendered.html);

    let preview = eval_expr(&ir, &data, script, &[], None).expect("preview evaluates");
    assert_eq!(preview, json!("ADA (3)"));
}

/// (a) with loop scopes: the preview passes the active scopes the canvas
/// collects; the runtime resolves the same row.
#[test]
fn formula_value_matches_inside_a_repeat() {
    let script = "field(\"item.qty\") * 2";
    let mut ir = ir_with_script(script);
    // The field sits inside the repeat: the scope reaches it in both paths.
    ir.document.children = Some(vec![Node {
        id: NodeId::new("row").unwrap(),
        kind: NodeKind::Repeat,
        text: None,
        children: Some(vec![Node::field("fx").unwrap()]),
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
        
    }]);
    ir.repeats.push(Repeat {
        node_id: NodeId::new("row").unwrap(),
        collection_path: "lines".to_string(),
        alias: "item".to_string(),
        groups: Vec::new(),
        filter: None,
    });
    ir.validate().expect("fixture validates");
    let data = json!({ "lines": [ { "qty": 21 } ] });

    let rendered = render_to_html(&ir, &data, &RenderOptions::default()).expect("runtime renders");
    assert!(rendered.html.contains(">42<"), "{:?}", rendered.html);

    let scopes = json!([{ "alias": "item", "row": { "qty": 21 } }]);
    let preview =
        eval_expr(&ir, &data, script, scopes.as_array().unwrap(), None).expect("preview evaluates");
    assert_eq!(preview, json!(42));
}

/// (e) Decimal end to end: a money sum survives without binary64 rounding
/// (0.1 + 0.2 + 0.3 is exactly 0.6, not 0.6000000000000001).
#[test]
fn money_totals_accumulate_on_decimal() {
    let mut ir = ir_with_script("total(\"amountSum\")");
    ir.document.children = Some(vec![Node {
        id: NodeId::new("row").unwrap(),
        kind: NodeKind::Repeat,
        text: None,
        children: Some(vec![Node::field("fx").unwrap()]),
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
        
    }]);
    ir.repeats.push(Repeat {
        node_id: NodeId::new("row").unwrap(),
        collection_path: "lines".to_string(),
        alias: "item".to_string(),
        groups: Vec::new(),
        filter: None,
    });
    ir.totals.push(TotalDef {
        id: "amountSum".to_string(),
        node_ids: Vec::new(),
        kind: TotalKind::Sum,
        field_path: "item.amount".to_string(),
        scope: TotalScope::Report,
        reset_on: None,
    });
    ir.validate().expect("fixture validates");
    let data = json!({ "lines": [ { "amount": 0.1 }, { "amount": 0.2 }, { "amount": 0.3 } ] });

    let result = rpt_runtime_core::compute_totals(&ir, &data);
    let value = result.values.get("amountSum").expect("total resolves");
    // The exact decimal text (no f64 drift), and integral results stay plain.
    assert_eq!(value.to_string(), "0.6", "{value:?}");

    let preview = eval_expr(&ir, &data, "total(\"amountSum\")", &[], None).expect("script runs");
    assert_eq!(preview.to_string(), "0.6");
}

/// (e) Field values keep their literal text through the IR reader/writer
/// (serde_json arbitrary precision): no binary64 hop on money.
#[test]
fn numeric_field_values_round_trip_without_f64() {
    let ir = ir_with_script("field(\"price\")");
    let json = serde_json::to_value(&ir).unwrap();
    let back: ProjectIr = serde_json::from_value(json).unwrap();
    assert_eq!(back, ir);
    // The value domain check lives on the engine: fractional literals lower to
    // parse_decimal and money sums carry full precision (see rpt-expr tests).
    let data = json!({ "price": 1234.56 });
    let value = eval_expr(
        &ir,
        &data,
        "parse_decimal(c_str(field(\"price\")))",
        &[],
        None,
    )
    .expect("script runs");
    assert_eq!(value.to_string(), "1234.56");
}
