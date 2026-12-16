//! PR5 exporter goldens: conditional styles emit the target's engine call and
//! period groups declare their bucket for the host walker.

use std::collections::BTreeMap;

use rpt_core::v2::{
    Field, FieldType, GroupDef, GroupPeriod, Meta, Node, PageSetup, ProjectIr, RepeatSpec,
    StyleWhenRule,
};
use rpt_core::{
    Expr, Frame, Layout, Margins, Mm, MmSigned, NodeKind, NodeStyle, PageSize, PresetSize, SortDir,
};
use rpt_export_core::{ExportOptions, export_v2};

fn frame(x: f64, y: f64, w: f64, h: f64) -> Frame {
    Frame::new(
        MmSigned::from_f64(x).unwrap(),
        MmSigned::from_f64(y).unwrap(),
        Mm::from_f64(w).unwrap(),
        Mm::from_f64(h).unwrap(),
    )
}

fn expr(source: &str) -> Expr {
    Expr {
        lang: "rhai".to_string(),
        source: source.to_string(),
    }
}

fn fixture() -> ProjectIr {
    let header = Node::section(
        "groupHead",
        vec![
            Node::text("groupHeadText", "Month")
                .unwrap()
                .with_frame(frame(0.0, 0.0, 80.0, 5.0)),
        ],
    )
    .unwrap()
    .with_frame(frame(0.0, 0.0, 180.0, 6.0));
    let amount = Node::field("amount")
        .unwrap()
        .with_data_field("item.amount")
        .with_frame(frame(0.0, 0.0, 40.0, 6.0));
    let mut amount = amount;
    amount.style_when = vec![
        StyleWhenRule {
            condition: expr("field(\"item.amount\") > 10"),
            style: NodeStyle {
                background: Some("#ff0000".to_string()),
                ..NodeStyle::default()
            },
        },
        StyleWhenRule {
            condition: expr("true"),
            style: NodeStyle {
                background: Some("#00ff00".to_string()),
                ..NodeStyle::default()
            },
        },
    ];
    let repeat = Node::new("rows", NodeKind::Repeat)
        .unwrap()
        .with_frame(frame(0.0, 10.0, 180.0, 8.0))
        .with_children(vec![amount])
        .with_repeat(RepeatSpec {
            collection_path: "items".to_string(),
            alias: "item".to_string(),
            groups: vec![GroupDef {
                id: "byMonth".to_string(),
                key_path: "item.date".to_string(),
                period: Some(GroupPeriod::Month),
                sort_dir: SortDir::Asc,
                repeat_header: true,
                keep_together: None,
                visible_groups_per_page: None,
                start_new_page: None,
                union: None,
                min_height_to_start_new_page: None,
                reset_page_number: None,
                header: Some(header),
                footer: None,
            }],
            filter: None,
        });
    let root = Node::section("root", vec![repeat])
        .unwrap()
        .with_frame(frame(0.0, 0.0, 190.0, 277.0));
    ProjectIr {
        schema: None,
        schema_version: rpt_core::v2::SCHEMA_VERSION.to_string(),
        layout: Layout::Positioned,
        meta: Meta {
            name: "PR5 export fixture".to_string(),
            description: None,
            version: None,
            author: None,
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
            grid: None,
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
        },
        data_sources: Vec::new(),
        fields: vec![
            Field {
                path: "item.date".to_string(),
                kind: FieldType::Date,
                label: None,
                description: None,
                source_id: None,
                model_path: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
            Field {
                path: "item.amount".to_string(),
                kind: FieldType::Number,
                label: None,
                description: None,
                source_id: None,
                model_path: None,
                format: None,
                prompt: None,
                default: None,
                multi: None,
            },
        ],
        document: root,
        totals: Vec::new(),
        variables: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
    }
}

fn export(exporter: &str) -> Vec<(String, String)> {
    let result = export_v2(
        &fixture(),
        &BTreeMap::new(),
        exporter,
        &ExportOptions::default(),
    )
    .expect("exports");
    assert!(result.ok, "{:?}", result.errors);
    result
        .files()
        .iter()
        .map(|file| (file.path.clone(), file.content.clone()))
        .collect()
}

#[test]
fn every_exporter_emits_the_conditional_style_engine_call() {
    let handlebars = export("handlebars")
        .into_iter()
        .map(|(_, content)| content)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        handlebars.contains("rs-style-when 'amount'"),
        "{handlebars}"
    );
    assert!(
        handlebars.contains("data-group-period=\"month\""),
        "{handlebars}"
    );

    let razor = export("razor")
        .into_iter()
        .map(|(_, content)| content)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(razor.contains("Model.StyleWhen[\"amount\"]"), "{razor}");
    assert!(
        razor.contains("Dictionary<string, string> StyleWhen"),
        "{razor}"
    );
    assert!(razor.contains("data-group-period=\"month\""), "{razor}");

    let liquid = export("liquid")
        .into_iter()
        .map(|(_, content)| content)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(liquid.contains("styleWhen[\"amount\"]"), "{liquid}");
    assert!(liquid.contains("data-group-period=\"month\""), "{liquid}");

    let vue = export("vue")
        .into_iter()
        .map(|(_, content)| content)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(vue.contains("styleWhen['amount']"), "{vue}");
    assert!(vue.contains("styleWhen: ReportStyleWhen"), "{vue}");
    assert!(vue.contains("data-group-period=\"month\""), "{vue}");
}
