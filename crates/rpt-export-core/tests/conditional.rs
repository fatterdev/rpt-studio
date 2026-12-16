//! Conditional emission goldens across the four exporters (Handlebars, Razor,
//! Liquid, Vue). Builds a conditional IR directly and asserts the emitted syntax,
//! strict construct errors, and the documented helper requirement.

use rpt_core::{Condition, ConditionOperator, FieldType, Node, NodeId, ProjectIr, Repeat};
use rpt_export_core::{ExportOptions, export};

mod common;

// WP19 parity: the v1 registry path and the migrated v2 inline path must emit
// byte-identical templates for every target.
#[test]
fn v1_and_migrated_v2_export_identical_templates() {
    common::assert_v1_v2_parity(&conditional_ir());
}

fn text(id: &str, s: &str) -> Node {
    Node::text(id, s).unwrap()
}

fn conditional(id: &str, children: Vec<Node>) -> Node {
    Node::conditional(id, children).unwrap()
}

fn condition(
    node_id: &str,
    path: &str,
    op: ConditionOperator,
    value: Option<serde_json::Value>,
) -> Condition {
    Condition {
        node_id: NodeId::new(node_id).unwrap(),
        field_path: path.to_string(),
        operator: op,
        value,
    }
}

fn field_def(path: &str, kind: FieldType) -> rpt_core::Field {
    rpt_core::Field {
        path: path.to_string(),
        kind,
        label: None,
        format: None,
        prompt: None,
        default: None,
        multi: None,
    }
}

fn conditional_ir() -> ProjectIr {
    ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION.to_string(),
        layout: rpt_core::Layout::Flow,
        meta: rpt_core::Meta {
            importer: None,
            name: "Conditional test".to_string(),
            description: None,
        },
        page_setup: rpt_core::PageSetup {
            size: rpt_core::PageSize::Preset(rpt_core::PresetSize::A4),
            margins: rpt_core::Margins {
                top: rpt_core::Mm::from_i64(20).unwrap(),
                right: rpt_core::Mm::from_i64(15).unwrap(),
                bottom: rpt_core::Mm::from_i64(20).unwrap(),
                left: rpt_core::Mm::from_i64(15).unwrap(),
            },
            columns: None,
            running_header: Some("{{reportName}}".to_string()),
            running_footer: None,
            show_page_numbers: Some(true),
        },
        fields: vec![
            field_def("customer.name", FieldType::String),
            field_def("customer.isVip", FieldType::Boolean),
            field_def("customer.status", FieldType::String),
            field_def("customer.total", FieldType::Number),
            field_def("item.qty", FieldType::Number),
        ],
        document: Node::section(
            "root",
            vec![
                {
                    let mut f = Node::field("customerName").unwrap();
                    f.style_hints = None;
                    f
                },
                conditional("ifVip", vec![text("ifVipNote", "VIP")]),
                conditional("ifPaid", vec![text("ifPaidNote", "paid")]),
                conditional("ifNotPaid", vec![text("ifNotPaidNote", "unpaid")]),
                conditional("ifNotVip", vec![text("ifNotVipNote", "standard")]),
                text("suppressedNote", "hidden when status is hidden"),
                Node::repeat(
                    "itemsBlock",
                    vec![
                        {
                            let mut f = Node::field("itemQty").unwrap();
                            f.style_hints = None;
                            f
                        },
                        conditional("ifQty", vec![text("ifQtyNote", "ten")]),
                    ],
                )
                .unwrap(),
            ],
        )
        .unwrap(),
        bindings: vec![
            rpt_core::Binding {
                node_id: NodeId::new("customerName").unwrap(),
                field_path: "customer.name".to_string(),
                expr: None,
            },
            rpt_core::Binding {
                node_id: NodeId::new("itemQty").unwrap(),
                field_path: "item.qty".to_string(),
                expr: None,
            },
        ],
        repeats: vec![Repeat {
            node_id: NodeId::new("itemsBlock").unwrap(),
            collection_path: "items".to_string(),
            alias: "item".to_string(),
            groups: Vec::new(),
            filter: None,
        }],
        conditions: vec![
            condition("ifVip", "customer.isVip", ConditionOperator::Truthy, None),
            condition(
                "ifPaid",
                "customer.status",
                ConditionOperator::Equals,
                Some(serde_json::json!("paid")),
            ),
            condition(
                "ifNotPaid",
                "customer.status",
                ConditionOperator::NotEquals,
                Some(serde_json::json!("paid")),
            ),
            condition("ifNotVip", "customer.isVip", ConditionOperator::Falsy, None),
            condition(
                "ifQty",
                "item.qty",
                ConditionOperator::Equals,
                Some(serde_json::json!(10)),
            ),
        ],
        // WP7 (docs/FORMAT.md §Visibility): one lowered guard (truthy → hidden).
        visibilities: vec![rpt_core::Visibility {
            node_id: NodeId::new("suppressedNote").unwrap(),
            expr: Some(rpt_core::Expr {
                lang: "rhai".to_string(),
                source: "field(\"customer.status\") == \"hidden\"".to_string(),
            }),
        }],
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    }
}

fn file(files: &[rpt_export_core::ExportedFile], path: &str) -> String {
    files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("missing file {path}"))
        .content
        .clone()
}

#[test]
fn handlebars_emits_conditional_blocks_and_helper_note() {
    let ir = conditional_ir();
    ir.validate().unwrap();
    let files = export(&ir, "handlebars", &ExportOptions::default()).unwrap();
    let t = file(&files, "report.hbs");

    assert!(t.contains("{{#if customer.isVip}}"));
    assert!(t.contains("{{#unless customer.isVip}}"));
    assert!(t.contains("{{#if (eq customer.status \"paid\")}}"));
    assert!(t.contains("{{#if (ne customer.status \"paid\")}}"));
    assert!(t.contains("{{#if (eq item.qty 10)}}"));
    assert!(t.contains("{{/if}}"));
    assert!(t.contains("{{/unless}}"));
    assert!(t.contains("<div class=\"rs-conditional\" data-node-id=\"ifVip\""));
    // WP7 visibility: the guard wraps in an unless-block around the engine
    // call (`rs-visibility`).
    assert!(t.contains("{{#unless (rs-visibility \"suppressedNote\")}}"));
    // Helper requirement is documented loudly in the generated README.
    let readme = file(&files, "README.md");
    assert!(readme.contains("Handlebars.registerHelper('eq'"));
    assert!(readme.contains("Handlebars.registerHelper('ne'"));
    assert!(readme.contains("fails loudly"));
}

/// D018 / CE5: an unbound condition, an unsupported operator and an unresolved
/// visibility guard are unsupported constructs — the export fails with
/// structured errors and emits no files.
#[test]
fn unsupported_conditions_fail_the_export() {
    let mut ir = conditional_ir();
    let children = ir.document.children.as_mut().expect("children");
    children.push(conditional(
        "unbound",
        vec![text("unboundNote", "fallback")],
    ));
    children.push(conditional(
        "unknownOp",
        vec![text("unknownNote", "fallback")],
    ));
    children.push(text("unresolvedNote", "hidden by the unresolved guard"));
    ir.conditions.push(condition(
        "unknownOp",
        "customer.total",
        ConditionOperator::Other("gt".to_string()),
        None,
    ));
    ir.visibilities.push(rpt_core::Visibility {
        node_id: NodeId::new("unresolvedNote").unwrap(),
        expr: None,
    });
    ir.validate().expect("fixture validates");
    let result = export(&ir, "handlebars", &ExportOptions::default()).expect("request is valid");
    assert!(!result.ok);
    assert!(result.files.is_empty());
    for code in [
        "condition.unbound",
        "condition.operator",
        "visibility.failed",
    ] {
        assert!(
            result.errors.iter().any(|d| d.code == code),
            "missing {code}: {:?}",
            result.errors
        );
    }
}

#[test]
fn razor_emits_condition_expressions_with_decimal_literals() {
    let ir = conditional_ir();
    ir.validate().unwrap();
    let files = export(&ir, "razor", &ExportOptions::default()).unwrap();
    let t = file(&files, "Report.cshtml");

    assert!(t.contains("@if (Model.Customer.IsVip)"));
    assert!(t.contains("@if (!(Model.Customer.IsVip))"));
    assert!(t.contains("@if (Model.Customer.Status == \"paid\")"));
    assert!(t.contains("@if (Model.Customer.Status != \"paid\")"));
    assert!(t.contains("@if (item.Qty == 10m)"));
    // WP7 visibility: the guard wraps in an if-block over Model.Visibilities.
    assert!(t.contains("@if (!(Model.Visibilities[\"suppressedNote\"]))"));
}

#[test]
fn liquid_emits_native_if_unless_and_comparisons() {
    let ir = conditional_ir();
    ir.validate().unwrap();
    let files = export(&ir, "liquid", &ExportOptions::default()).unwrap();
    let t = file(&files, "report.liquid");

    assert!(t.contains("{% if customer.isVip %}"));
    assert!(t.contains("{% unless customer.isVip %}"));
    assert!(t.contains("{% if customer.status == \"paid\" %}"));
    assert!(t.contains("{% if customer.status != \"paid\" %}"));
    assert!(t.contains("{% if item.qty == 10 %}"));
    assert!(t.contains("{% endif %}"));
    assert!(t.contains("{% endunless %}"));
    assert!(t.contains("{% for item in items %}"));
    // WP7 visibility: the guard wraps in a native unless-block over the
    // `visibilities` map.
    assert!(t.contains("{% unless visibilities[\"suppressedNote\"] %}"));
    // Three files like Handlebars: template + sample data + README.
    assert_eq!(files.len(), 3);
}

#[test]
fn vue_emits_v_if_directives_and_verbatim_interfaces() {
    let ir = conditional_ir();
    ir.validate().unwrap();
    let files = export(&ir, "vue", &ExportOptions::default()).unwrap();
    let sfc = file(&files, "Report.vue");

    assert!(sfc.contains("v-if=\"model.customer.isVip\""));
    assert!(sfc.contains("v-if=\"!(model.customer.isVip)\""));
    assert!(sfc.contains("v-if=\"model.customer.status === 'paid'\""));
    assert!(sfc.contains("v-if=\"model.customer.status !== 'paid'\""));
    assert!(sfc.contains("v-if=\"item.qty === 10\""));
    assert!(sfc.contains("v-for=\"(item, itemIndex) in model.items\" :key=\"itemIndex\""));
    assert!(sfc.contains("{{model.customer.name}}"));
    assert!(sfc.contains("{{item.qty}}"));
    // Text blocks are v-pre: typed template expressions stay literal.
    assert!(sfc.contains("<p v-pre class=\"rs-text\""));
    // Interfaces mirror the verbatim data keys.
    assert!(sfc.contains("interface ReportModel"));
    assert!(sfc.contains("  reportName: string;"));
    assert!(sfc.contains("  customer: Customer;"));
    assert!(sfc.contains("  items: Item[];"));
    assert!(sfc.contains("  isVip: boolean;"));
    assert!(sfc.contains("  qty: number;"));
    assert!(sfc.contains("defineProps<{"));
    // Running header resolves reportName to the literal meta.name (static <style>).
    assert!(sfc.contains("content: \"Conditional test\""));
    // WP7 visibility: the guard wraps in a `<template v-if>` over the
    // `visibilities` prop.
    assert!(sfc.contains("<template v-if=\"!(visibilities['suppressedNote'])\">"));
    // The component declares the engine-computed visibility map.
    assert!(sfc.contains("type ReportVisibilities = Record<string, boolean>;"));
    assert!(sfc.contains("visibilities: ReportVisibilities;"));
    // Two files: SFC + README.
    assert_eq!(files.len(), 2);
}

#[test]
fn all_exporters_list_and_dispatch() {
    let ids: Vec<String> = rpt_export_core::list()
        .iter()
        .map(|(id, _)| id.to_string())
        .collect();
    assert_eq!(ids, vec!["handlebars", "liquid", "razor", "vue"]);
    let ir = conditional_ir();
    for id in ids {
        assert!(export(&ir, &id, &ExportOptions::default()).is_ok(), "{id}");
    }
    assert!(export(&ir, "nope", &ExportOptions::default()).is_err());
}
