use rpt_core::*;
use rpt_runtime_core::*;
use serde_json::{json, Value};

fn fixture_ir() -> ProjectIr {
    let raw = include_str!("../../../samples/blank/report.rpts");
    serde_json::from_str(raw).expect("fixture parses")
}

fn render(ir: &ProjectIr, data: Value) -> RenderResult {
    render_to_html(ir, &data, &RenderOptions::default()).expect("renders")
}

#[test]
fn supported_format_versions_cover_flow_positioned_and_v2() {
    assert_eq!(supported_format_versions(), &["0", "1", "2"]);
}

#[test]
fn renders_bound_fields_from_data() {
    let ir = fixture_ir();
    let data = json!({
        "customer": { "name": "Ada", "country": "UK" },
        "items": [
            { "sku": "A-1", "qty": 3 },
            { "sku": "B-2", "qty": 7 }
        ]
    });
    let out = render(&ir, data);
    assert!(out.warnings.is_empty());
    assert!(out.html.contains(">Invoice</p>"));
    assert!(out.html.contains(">Ada</span>"));
    assert!(out.html.contains(">UK</span>"));
    // Two repeat rows, alias-bound fields resolved per row.
    assert_eq!(out.html.matches("class=\"rs-repeat\"").count(), 2);
    assert!(out.html.contains(">A-1</span>") && out.html.contains(">3</span>"));
    assert!(out.html.contains(">B-2</span>") && out.html.contains(">7</span>"));
}

#[test]
fn number_formatting_is_js_integral() {
    let ir = fixture_ir();
    let data = json!({ "items": [{ "sku": "x", "qty": 12.5 }, { "sku": "y", "qty": 7.0 }] });
    let out = render(&ir, data);
    assert!(out.html.contains(">12.5</span>"));
    assert!(
        out.html.contains(">7</span>"),
        "integral floats print without decimals"
    );
}

#[test]
fn missing_field_value_warns_and_placeholders() {
    let ir = fixture_ir();
    let data = json!({ "items": [{ "sku": "x", "qty": 1 }] });
    let out = render(&ir, data);
    assert_eq!(
        out.warnings.len(),
        2,
        "customerName + customerCountry are absent"
    );
    assert!(out
        .warnings
        .iter()
        .all(|w| w.code == WarningCode::UnboundField));
    assert!(out
        .html
        .contains("<!-- rpt-studio: field \"customerName\" is not bound to a data field -->"));
    // Consumers must not invent data.
    assert!(!out.html.contains("Customer name"));
}

#[test]
fn unbound_node_without_binding_warns() {
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::field("looseField").unwrap());
    let out = render(&ir, json!({}));
    assert!(out
        .warnings
        .iter()
        .any(|w| w.node_id == "looseField" && w.code == WarningCode::UnboundField));
    assert!(out
        .html
        .contains("<!-- rpt-studio: field \"looseField\" is not bound to a data field -->"));
}

#[test]
fn repeat_without_collection_renders_children_once() {
    let mut ir = fixture_ir();
    ir.document.children.as_mut().unwrap().push(
        Node::repeat(
            "looseRepeat",
            vec![Node::text("looseChild", "once").unwrap()],
        )
        .unwrap(),
    );
    let out = render(&ir, json!({}));
    assert!(out
        .warnings
        .iter()
        .any(|w| w.node_id == "looseRepeat" && w.code == WarningCode::RepeatWithoutCollection));
    assert!(out.html.contains(">once</p>"));
    assert!(out.html.matches("class=\"rs-repeat\"").count() >= 1);
}

#[test]
fn repeat_with_non_array_collection_is_honest() {
    let ir = fixture_ir();
    let out = render(&ir, json!({ "items": "not-an-array" }));
    assert!(out
        .warnings
        .iter()
        .any(|w| w.code == WarningCode::RepeatWithoutCollection));
    assert!(
        out.html.contains("class=\"rs-repeat\""),
        "children once, not blanked"
    );
}

#[test]
fn empty_array_collection_renders_zero_rows_without_warning() {
    let ir = fixture_ir();
    let out = render(
        &ir,
        json!({ "customer": { "name": "Ada", "country": "UK" }, "items": [] }),
    );
    assert!(out.warnings.is_empty());
    assert!(!out.html.contains("class=\"rs-repeat\""));
}

#[test]
fn alias_first_resolution_prefers_the_loop_row() {
    let mut ir = fixture_ir();
    // item.note is a new field bound inside the repeat; a root-level `item`
    // object also exists — the alias must win inside the loop.
    ir.fields.push(Field {
        path: "item.note".to_string(),
        kind: FieldType::String,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    let row = Node::field("itemNote").unwrap();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(row);
    ir.bindings.push(Binding {
        node_id: NodeId::new("itemNote").unwrap(),
        field_path: "item.note".to_string(),
        expr: None,
    });
    let data = json!({
        "item": { "note": "root-shadowed" },
        "items": [{ "sku": "a", "qty": 1, "note": "row note" }]
    });
    let out = render(&ir, data);
    assert!(out.html.contains(">row note</span>"));
    assert!(!out.html.contains("root-shadowed"));
}

#[test]
fn global_paths_stay_visible_inside_repeats() {
    let mut ir = fixture_ir();
    let row = Node::field("rowGoesGlobal").unwrap();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(row);
    ir.fields.push(Field {
        path: "customer.name".to_string(),
        kind: FieldType::String,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    ir.bindings.push(Binding {
        node_id: NodeId::new("rowGoesGlobal").unwrap(),
        field_path: "customer.name".to_string(),
        expr: None,
    });
    let out = render(
        &ir,
        json!({
            "customer": { "name": "Ada" },
            "items": [{ "sku": "a", "qty": 1 }]
        }),
    );
    assert!(out.html.contains(">Ada</span>"));
}

#[test]
fn nested_repeat_resolves_through_outer_alias() {
    let mut ir = fixture_ir();
    let outer = ir
        .document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .and_then(|n| n.children.as_mut())
        .unwrap();
    outer.push(Node::repeat("innerBlock", vec![Node::field("innerLabel").unwrap()]).unwrap());
    ir.fields.push(Field {
        path: "item.tags".to_string(),
        kind: FieldType::String,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    ir.repeats.push(Repeat {
        node_id: NodeId::new("innerBlock").unwrap(),
        collection_path: "item.tags".to_string(),
        alias: "tag".to_string(),
        groups: Vec::new(),
        filter: None,
    });
    ir.bindings.push(Binding {
        node_id: NodeId::new("innerLabel").unwrap(),
        field_path: "tag".to_string(),
        expr: None,
    });
    let out = render(
        &ir,
        json!({
            "items": [{ "sku": "a", "qty": 1, "tags": ["hot", "new"] }]
        }),
    );
    assert!(out.html.contains(">hot</span>") && out.html.contains(">new</span>"));
}

#[test]
fn conditional_truthy_falsy_evaluates_js_semantics() {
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
    let data = json!({
        "customer": { "name": "Ada", "country": "UK", "isVip": true },
        "items": []
    });
    let out = render(&ir, data);
    assert!(out.warnings.is_empty());
    assert!(out.html.contains(">VIP</p>"));
    let out = render(
        &ir,
        json!({ "customer": { "name": "Ada", "country": "UK", "isVip": false }, "items": [] }),
    );
    assert!(out.warnings.is_empty());
    assert!(!out.html.contains(">VIP</p>"));
}

#[test]
fn conditional_equals_compares_typed_values() {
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
        .push(Node::conditional("ifPaid", vec![Node::text("paidNote", "paid").unwrap()]).unwrap());
    ir.conditions.push(Condition {
        node_id: NodeId::new("ifPaid").unwrap(),
        field_path: "customer.status".to_string(),
        operator: ConditionOperator::Equals,
        value: Some(json!("paid")),
    });
    let out = render(&ir, json!({ "customer": { "status": "paid" } }));
    assert!(out.html.contains(">paid</p>"));
    // "10" must not equal 10: mixed types never match.
    let out = render(&ir, json!({ "customer": { "status": 10 } }));
    assert!(!out.html.contains(">paid</p>"));
}

#[test]
fn not_equals_holds_when_field_is_missing() {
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
        .push(Node::conditional("ifNotPaid", vec![Node::text("n", "open").unwrap()]).unwrap());
    ir.conditions.push(Condition {
        node_id: NodeId::new("ifNotPaid").unwrap(),
        field_path: "customer.status".to_string(),
        operator: ConditionOperator::NotEquals,
        value: Some(json!("paid")),
    });
    let out = render(&ir, json!({}));
    assert!(out.html.contains(">open</p>"));
}

#[test]
fn numeric_equality_is_value_based() {
    let mut ir = fixture_ir();
    let row = Node::conditional("ifTen", vec![Node::text("n", "ten").unwrap()]).unwrap();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(row);
    ir.conditions.push(Condition {
        node_id: NodeId::new("ifTen").unwrap(),
        field_path: "item.qty".to_string(),
        operator: ConditionOperator::Equals,
        value: Some(json!(10)),
    });
    let data = json!({ "items": [{ "sku": "a", "qty": 10 }] });
    let out = render(&ir, data);
    assert!(out.html.contains(">ten</p>"));
    let out = render(&ir, json!({ "items": [{ "sku": "a", "qty": 10.5 }] }));
    assert!(!out.html.contains(">ten</p>"));
}

#[test]
fn conditional_inside_repeat_resolves_alias() {
    let mut ir = fixture_ir();
    ir.fields.push(Field {
        path: "item.qty".to_string(),
        kind: FieldType::Number,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    let row = Node::conditional("ifBulk", vec![Node::text("bulkNote", "bulk").unwrap()]).unwrap();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .last_mut()
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(row);
    ir.conditions.push(Condition {
        node_id: NodeId::new("ifBulk").unwrap(),
        field_path: "item.qty".to_string(),
        operator: ConditionOperator::Equals,
        value: Some(json!(10)),
    });
    let out = render(
        &ir,
        json!({ "items": [{ "sku": "a", "qty": 2 }, { "sku": "b", "qty": 10 }] }),
    );
    assert!(out.html.contains(">bulk</p>"));
    assert_eq!(out.html.matches(">bulk</p>").count(), 1);
}

#[test]
fn unbound_conditional_renders_children_once() {
    let mut ir = fixture_ir();
    ir.document.children.as_mut().unwrap().push(
        Node::conditional(
            "looseCond",
            vec![Node::text("looseNote", "fallback").unwrap()],
        )
        .unwrap(),
    );
    let out = render(&ir, json!({}));
    assert!(out
        .warnings
        .iter()
        .any(|w| w.node_id == "looseCond" && w.code == WarningCode::UnboundConditional));
    assert!(out.html.contains(">fallback</p>"));
    assert!(out.html.contains(
        "<!-- rpt-studio: condition \"looseCond\" is unbound (no conditions entry); rendering children once -->"
    ));
}

#[test]
fn unknown_operator_degrades_honestly() {
    let mut ir = fixture_ir();
    ir.fields.push(Field {
        path: "item.qty".to_string(),
        kind: FieldType::Number,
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
        .push(Node::conditional("gtBlock", vec![Node::text("gtNote", "big").unwrap()]).unwrap());
    ir.conditions.push(Condition {
        node_id: NodeId::new("gtBlock").unwrap(),
        field_path: "item.qty".to_string(),
        operator: ConditionOperator::Other("gt".to_string()),
        value: Some(json!(5)),
    });
    let out = render(&ir, json!({ "items": [{ "sku": "a", "qty": 2 }] }));
    assert!(out
        .warnings
        .iter()
        .any(|w| w.node_id == "gtBlock" && w.code == WarningCode::UnknownOperator));
    assert!(out.html.contains(">big</p>"), "children render once");
    assert!(out
        .html
        .contains("uses operator \"gt\" which is not supported here"));
}

#[test]
fn text_nodes_never_evaluate_expressions() {
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("tricky", "{{customer.name}}").unwrap());
    let out = render(&ir, json!({ "customer": { "name": "Ada" } }));
    assert!(out.html.contains(">{{customer.name}}</p>"));
    assert!(!out.html.contains(">Ada</p>"));
}

#[test]
fn text_and_values_are_html_escaped() {
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("tricky", "Hi <there> & \"friends\"").unwrap());
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::field("evil").unwrap());
    ir.bindings.push(Binding {
        node_id: NodeId::new("evil").unwrap(),
        field_path: "customer.name".to_string(),
        expr: None,
    });
    let out = render(
        &ir,
        json!({ "customer": { "name": "<script>alert(1)</script>" } }),
    );
    assert!(out
        .html
        .contains("Hi &lt;there&gt; &amp; &quot;friends&quot;"));
    assert!(!out.html.contains("<script>"));
}

#[test]
fn non_scalar_field_value_serializes_verbatim() {
    let mut ir = fixture_ir();
    ir.fields.push(Field {
        path: "customer.address".to_string(),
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
        .push(Node::field("address").unwrap());
    ir.bindings.push(Binding {
        node_id: NodeId::new("address").unwrap(),
        field_path: "customer.address".to_string(),
        expr: None,
    });
    let out = render(
        &ir,
        json!({ "customer": { "address": { "city": "Rome" } } }),
    );
    assert!(out.html.contains("{&quot;city&quot;:&quot;Rome&quot;}"));
}

#[test]
fn page_setup_css_and_report_name_convention() {
    let ir = fixture_ir();
    let out = render(&ir, json!({}));
    assert!(out.html.contains("@page") && out.html.contains("counter(page)"));
    // {{reportName}} in the running header resolves to meta.name (data fallback).
    assert!(out.html.contains("content: \"Blank report\""));
    assert!(!out.html.contains("{{reportName}}"));
    assert!(out.html.contains("<title>Blank report</title>"));
    // Data-provided reportName wins over the metadata fallback.
    let out = render(&ir, json!({ "reportName": "Monthly statement" }));
    assert!(out.html.contains("content: \"Monthly statement\""));
    assert!(out.html.contains("<title>Monthly statement</title>"));
}

#[test]
fn report_name_is_neutralized_for_css_and_title() {
    let mut ir = fixture_ir();
    ir.meta.name = "Evil</style><script>x()</script>".to_string();
    let out = render(&ir, json!({}));
    assert!(!out.html.contains("</style><script>"));
    assert!(out
        .html
        .contains("<title>Evil&lt;/style&gt;&lt;script&gt;x()&lt;/script&gt;</title>"));
    assert!(!out.html.contains("<script>x()"));
}

#[test]
fn style_hints_become_inline_css() {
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
        text: Some("Hi".to_string()),
        children: None,
        runs: None,
        asset_id: None,
        table: None,
        style_hints: Some(
            serde_json::from_value(json!({
                "fontSize": 14, "textAlign": "center", "color": "#036", "bold": true,
                "textTransform": "uppercase"
            }))
            .unwrap(),
        ),
    });
    let out = render(&ir, json!({}));
    assert!(out.html.contains(
        "font-size: 14pt; font-weight: 700; text-transform: uppercase; \
         text-align: center; color: #036"
    ));
}

#[test]
fn custom_page_size_and_margins() {
    let mut ir = fixture_ir();
    ir.page_setup.size = PageSize::Custom(CustomSize {
        width: Mm::from_f64(210.0).unwrap(),
        height: Mm::from_f64(297.0).unwrap(),
    });
    ir.page_setup.margins = Margins {
        top: Mm::from_i64(10).unwrap(),
        right: Mm::from_i64(10).unwrap(),
        bottom: Mm::from_i64(10).unwrap(),
        left: Mm::from_i64(10).unwrap(),
    };
    let out = render(&ir, json!({}));
    assert!(out.html.contains("size: 210mm 297mm"));
    assert!(out.html.contains("margin: 10mm 10mm 10mm 10mm"));
}

#[test]
fn wrong_schema_version_fails_loudly() {
    let mut ir = fixture_ir();
    ir.schema_version = "9".to_string();
    let err = render_to_html(&ir, &json!({}), &RenderOptions::default()).unwrap_err();
    assert_eq!(err, RenderError::UnsupportedFormatVersion("9".to_string()));
}

#[test]
fn warnings_serialize_camel_case() {
    let ir = fixture_ir();
    let out = render(&ir, json!({}));
    let json = serde_json::to_value(&out.warnings).unwrap();
    let first = &json.as_array().unwrap()[0];
    assert!(first.get("nodeId").is_some());
    assert!(first.get("code").is_some());
    assert!(first.get("message").is_some());
}

// --- Field formatting (WP6, docs/FORMAT.md §Formatting) ---------------------

fn full_data(qty: serde_json::Value) -> Value {
    json!({
        "customer": { "name": "Ada", "country": "UK" },
        "items": [{ "sku": "x", "qty": qty }]
    })
}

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

fn format_of(kind: FormatKind, pattern: &str) -> Option<FieldFormat> {
    Some(FieldFormat {
        kind,
        pattern: pattern.to_string(),
    })
}

#[test]
fn number_format_renders_grouped_half_up_decimals() {
    let mut ir = fixture_ir();
    // fixture fields[3] = item.qty (the itemQty node's binding path).
    assert_eq!(ir.fields[3].path, "item.qty");
    ir.fields[3].format = format_of(FormatKind::Number, "#,##0.00");
    let out = render(&ir, full_data(json!(1234.5)));
    assert!(out.warnings.is_empty());
    assert!(out.html.contains(">1,234.50</span>"), "{}", out.html);
    // The unformatted string sibling stays raw.
    assert!(out.html.contains(">x</span>"));
    // Half-up rounding on the literal text: 1234.567 → 1,234.57.
    let out = render(&ir, full_data(json!(1234.567)));
    assert!(out.html.contains(">1,234.57</span>"));
}

#[test]
fn percent_format_multiplies_by_one_hundred() {
    let mut ir = fixture_ir();
    push_field(
        &mut ir,
        "shareNode",
        "customer.share",
        FieldType::Number,
        format_of(FormatKind::Number, "#,##0.0%"),
    );
    let mut data = full_data(json!(1));
    data["customer"]["share"] = json!(0.125);
    let out = render(&ir, data);
    assert!(out.warnings.is_empty());
    assert!(out.html.contains(">12.5%</span>"), "{}", out.html);
}

#[test]
fn date_format_tokens_render_iso_input() {
    let mut ir = fixture_ir();
    push_field(
        &mut ir,
        "whenNode",
        "customer.since",
        FieldType::Date,
        format_of(FormatKind::Date, "yyyy-MM-dd"),
    );
    let mut data = full_data(json!(1));
    data["customer"]["since"] = json!("2026-03-07");
    let out = render(&ir, data.clone());
    assert!(out.html.contains(">2026-03-07</span>"), "{}", out.html);

    let mut ir = fixture_ir();
    push_field(
        &mut ir,
        "whenNode",
        "customer.since",
        FieldType::Date,
        format_of(FormatKind::Date, "dd/MM/yyyy"),
    );
    let out = render(&ir, data);
    assert!(out.html.contains(">07/03/2026</span>"), "{}", out.html);
}

#[test]
fn unparseable_date_renders_raw() {
    let mut ir = fixture_ir();
    push_field(
        &mut ir,
        "whenNode",
        "customer.since",
        FieldType::Date,
        format_of(FormatKind::Date, "yyyy-MM-dd"),
    );
    let mut data = full_data(json!(1));
    data["customer"]["since"] = json!("not-a-date");
    let out = render(&ir, data);
    assert!(out.warnings.is_empty());
    assert!(out.html.contains(">not-a-date</span>"), "{}", out.html);
}

#[test]
fn boolean_format_yes_no_renders_words() {
    let mut ir = fixture_ir();
    push_field(
        &mut ir,
        "activeNode",
        "customer.active",
        FieldType::Boolean,
        format_of(FormatKind::Boolean, "yesNo"),
    );
    let mut data = full_data(json!(1));
    data["customer"]["active"] = json!(true);
    let out = render(&ir, data.clone());
    assert!(out.html.contains(">Yes</span>"), "{}", out.html);
    data["customer"]["active"] = json!(false);
    let out = render(&ir, data);
    assert!(out.html.contains(">No</span>"));
}

#[test]
fn total_display_formats_by_the_totals_field_path() {
    let mut ir = fixture_ir();
    // itemQty becomes a display node of a report-scope sum (no binding left).
    ir.bindings.retain(|b| b.node_id.as_str() != "itemQty");
    ir.totals.push(TotalDef {
        id: "qtySum".to_string(),
        node_ids: vec![NodeId::new("itemQty").unwrap()],
        kind: TotalKind::Sum,
        field_path: "item.qty".to_string(),
        scope: TotalScope::Report,
        reset_on: None,
    });
    ir.fields[3].format = format_of(FormatKind::Number, "#,##0.00");
    let data = json!({
        "customer": { "name": "Ada", "country": "UK" },
        "items": [{ "sku": "x", "qty": 1.5 }, { "sku": "y", "qty": 2.25 }]
    });
    let out = render(&ir, data);
    assert!(out.warnings.is_empty());
    assert!(out.html.contains(">3.75</span>"), "{}", out.html);
}

#[test]
fn flow_body_page_tokens_stay_literal() {
    // Margin boxes are the supported `{page}`/`{pages}` surface in flow
    // documents: body text keeps the tokens verbatim.
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("pg", "Page {page} of {pages}").unwrap());
    let out = render(&ir, full_data(json!(1)));
    assert!(
        out.html.contains(">Page {page} of {pages}</p>"),
        "{}",
        out.html
    );
}

// ── Visibility guards (D014 / WP7, docs/FORMAT.md §Visibility) ──────────────

fn guard(node_id: &str, source: &str) -> Visibility {
    Visibility {
        node_id: NodeId::new(node_id).unwrap(),
        expr: Some(Expr {
            lang: "rhai".to_string(),
            source: source.to_string(),
        }),
    }
}

#[test]
fn visibility_hides_where_the_guard_holds_per_row() {
    let mut ir = fixture_ir();
    // A row-scoped guard inside the items repeat: the line hides only for
    // the rows whose sku is "SKIP" (truthy guard → hidden).
    ir.document
        .children
        .as_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n.id.as_str() == "itemsBlock")
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(Node::text("guardedLine", "skip-line").unwrap());
    ir.visibilities
        .push(guard("guardedLine", "field(\"item.sku\") == \"SKIP\""));
    let data = json!({
        "customer": { "name": "Ada", "country": "UK" },
        "items": [
            { "sku": "A-1", "qty": 3 },
            { "sku": "SKIP", "qty": 7 },
            { "sku": "B-2", "qty": 1 }
        ]
    });
    let out = render(&ir, data);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    // Rows 1 and 3 render the guarded line; row 2 does not.
    assert_eq!(
        out.html.matches(">skip-line</p>").count(),
        2,
        "{}",
        out.html
    );
    assert!(
        out.html.contains(">7</span>"),
        "the row still renders its fields"
    );
}

#[test]
fn report_level_guard_hides_and_shows_whole_documents() {
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("internal", "internal-only").unwrap());
    ir.visibilities
        .push(guard("internal", "field(\"customer.name\") == \"Ada\""));
    let out = render(
        &ir,
        json!({ "customer": { "name": "Ada", "country": "UK" }, "items": [] }),
    );
    assert!(!out.html.contains("internal-only"), "{}", out.html);
    let out = render(
        &ir,
        json!({ "customer": { "name": "Grace", "country": "UK" }, "items": [] }),
    );
    assert!(out.html.contains(">internal-only</p>"));
}

#[test]
fn unresolved_guard_stays_hidden_with_warning_and_comment() {
    // `expr: null` marks a guard the import could not lower: the object
    // stays hidden — never the killed always-visible sink — and the runtime
    // warns (the ledger keeps the Open row with the payload).
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("unresolved", "maybe-suppressed").unwrap());
    ir.visibilities.push(Visibility {
        node_id: NodeId::new("unresolved").unwrap(),
        expr: None,
    });
    let out = render(&ir, json!({}));
    let visibility_warnings: Vec<_> = out
        .warnings
        .iter()
        .filter(|w| w.code == WarningCode::VisibilityFailed)
        .collect();
    assert_eq!(visibility_warnings.len(), 1, "{:?}", out.warnings);
    assert!(visibility_warnings[0]
        .message
        .contains("could not be lowered to Rhai; the object stays hidden"));
    assert!(!out.html.contains("maybe-suppressed"), "{}", out.html);
    assert!(
        out.html
            .contains("<!-- rpt-studio: visibility \"unresolved\" could not be evaluated; the object stays hidden -->"),
        "{}",
        out.html
    );
}

#[test]
fn failed_guard_script_warns_and_hides() {
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("broken", "guarded-content").unwrap());
    ir.visibilities
        .push(guard("broken", "field(\"item.qty\") / 0 > 1"));
    let data = json!({ "customer": {}, "items": [{ "sku": "x", "qty": 1 }] });
    let out = render(&ir, data);
    let visibility_warnings: Vec<_> = out
        .warnings
        .iter()
        .filter(|w| w.code == WarningCode::VisibilityFailed)
        .collect();
    assert_eq!(visibility_warnings.len(), 1, "{:?}", out.warnings);
    assert!(visibility_warnings[0]
        .message
        .contains("visibility of \"broken\" failed"));
    assert!(!out.html.contains("guarded-content"), "{}", out.html);
    assert!(
        out.html
            .contains("<!-- rpt-studio: visibility \"broken\" could not be evaluated; the object stays hidden -->"),
        "{}",
        out.html
    );
}

#[test]
fn guard_with_missing_field_hides_and_the_field_warning_fires() {
    // A guard reading an absent field: `field()` returns no value, the Rhai
    // `!` on it fails the script → fail-safe hidden + the honest warning.
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("guarded2", "conditional").unwrap());
    ir.visibilities
        .push(guard("guarded2", "!(field(\"customer.missing\"))"));
    let out = render(&ir, json!({ "customer": {} }));
    let visibility_warnings: Vec<_> = out
        .warnings
        .iter()
        .filter(|w| w.code == WarningCode::VisibilityFailed)
        .collect();
    assert_eq!(visibility_warnings.len(), 1, "{:?}", out.warnings);
    assert!(visibility_warnings[0].node_id == "guarded2");
    assert!(!out.html.contains(">conditional</p>"), "{}", out.html);
}

#[test]
fn guard_runs_on_the_same_engine_with_print_state() {
    // The guard sees the same cursor the bindings do: print-state aliases and
    // row scopes (Crystal suppress formulas read PageNumber).
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n.id.as_str() == "itemsBlock")
        .and_then(|n| n.children.as_mut())
        .unwrap()
        .push(Node::text("firstRowOnly", "first").unwrap());
    ir.visibilities
        .push(guard("firstRowOnly", "record_number() > 1"));
    let data = json!({
        "customer": { "name": "Ada", "country": "UK" },
        "items": [{ "sku": "A", "qty": 1 }, { "sku": "B", "qty": 2 }]
    });
    let out = render(&ir, data);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(out.html.matches(">first</p>").count(), 1, "{}", out.html);
}

// --- Rich runs, images and tables (WP9, docs/FORMAT.md §Runs/§Images/§Tables)

#[test]
fn runs_render_as_spans_and_breaks() {
    let mut ir = fixture_ir();
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::text("richTitle", "").unwrap().with_runs(vec![
            TextRun::styled(
                "Total: ",
                RunStyle {
                    bold: Some(true),
                    color: Some("#C00000".to_string()),
                    ..RunStyle::default()
                },
            ),
            TextRun::plain("\n"),
            TextRun::plain("acme <em>"),
        ]));
    let data = json!({
        "customer": { "name": "Ada", "country": "UK" },
        "items": [{ "sku": "A", "qty": 1 }]
    });
    let out = render(&ir, data);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    // The shared generator: styled run → span, break run → <br>, plain run →
    // escaped text.
    assert!(
        out.html
            .contains("<span style=\"font-weight: 700; color: #C00000\">Total: </span>"),
        "{}",
        out.html
    );
    assert!(out.html.contains("<br>"));
    assert!(out.html.contains(">acme &lt;em&gt;</p>"), "{}", out.html);
}

#[test]
fn images_embed_assets_and_warn_without() {
    let mut ir = fixture_ir();
    ir.assets.push(Asset {
        id: "img-001122334455".to_string(),
        media_type: "image/png".to_string(),
        data_base64: "aGVsbG8=".to_string(),
    });
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::image("logo", Some("img-001122334455".to_string())).unwrap());
    ir.document
        .children
        .as_mut()
        .unwrap()
        .push(Node::image("emptyPic", None).unwrap());
    let out = render(&ir, json!({}));
    // The resolvable asset embeds its data URI; the placement without data
    // renders the honest empty box and warns (no invented bytes).
    assert!(
        out.html.contains(
            "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,aGVsbG8=\">"
        ),
        "{}",
        out.html
    );
    assert!(out.html.contains(
        "<!-- rpt-studio: image \"emptyPic\" carries no asset data; the box renders empty -->"
    ));
    assert!(out
        .warnings
        .iter()
        .any(|w| w.node_id == "emptyPic" && w.code == WarningCode::MissingAsset));
}

#[test]
fn tables_render_grids_in_flow() {
    let mut ir = fixture_ir();
    ir.document.children.as_mut().unwrap().push(
        Node::table(
            "grid",
            TableDef {
                columns: vec![Mm::from_f64(20.0).unwrap(), Mm::from_f64(40.0).unwrap()],
                rows: vec![
                    TableRow {
                        cells: vec![TableCell {
                            children: vec![Node::text("headCell", "Sku").unwrap()],
                            col_span: Some(2),
                            row_span: None,
                            style_hints: Some(
                                serde_json::from_value(
                                    json!({"bold": true, "backgroundColor": "#eef"}),
                                )
                                .unwrap(),
                            ),
                        }],
                    },
                    TableRow {
                        cells: vec![
                            TableCell {
                                children: vec![Node::field("cellField").unwrap()],
                                col_span: None,
                                row_span: None,
                                style_hints: None,
                            },
                            TableCell {
                                children: vec![Node::text("noteCell", "note").unwrap()],
                                col_span: None,
                                row_span: None,
                                style_hints: None,
                            },
                        ],
                    },
                ],
            },
        )
        .unwrap(),
    );
    // The cell field binds like any body field.
    ir.bindings.push(Binding {
        node_id: NodeId::new("cellField").unwrap(),
        field_path: "customer.name".to_string(),
        expr: None,
    });
    let data = json!({
        "customer": { "name": "Ada", "country": "UK" },
        "items": [{ "sku": "A", "qty": 1 }]
    });
    let out = render(&ir, data);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(
        out.html
            .contains("<table class=\"rs-table\" data-node-id=\"grid\">"),
        "{}",
        out.html
    );
    assert!(out
        .html
        .contains("<colgroup><col style=\"width:20mm\"><col style=\"width:40mm\"></colgroup>"));
    assert!(out
        .html
        .contains("<td colspan=\"2\" style=\"font-weight: 700; background-color: #eef\">"));
    // The cell field evaluates with the body scopes.
    assert!(out.html.contains("<td>Ada</td>"), "{}", out.html);
}
