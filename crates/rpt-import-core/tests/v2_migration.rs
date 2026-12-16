//! WP18 — importer producer contract + the legacy migration path.
//!
//! The seven importers now emit `rpt_core::v2::ProjectIr` **directly**
//! (`schemaVersion "2"`, registries inlined on the node). This file keeps two
//! gates:
//! 1. the corpus producer contract: every pinned import validates as v2 and
//!    serializes without a single v0/v1 registry key;
//! 2. the legacy path: a v1 document still migrates in memory through
//!    `rpt_core::v2::migrate` (the reader bridge, not the producer).

mod common;

use rpt_core::v2;
use rpt_import_core::{
    BirtImportOptions, FrxImportOptions, JrxmlImportOptions, MrtImportOptions, RdlImportOptions,
    RepxImportOptions, import_birt, import_frx, import_jrxml, import_mrt, import_rdl, import_repx,
};

const CORPUS: [(&str, &str, &str); 7] = [
    ("birt", "birt", "order-summary.rptdesign"),
    ("frx", "frx", "order-summary.frx"),
    ("jrxml", "jrxml", "order-summary.jrxml"),
    ("mrt", "mrt", "order-summary.mrt"),
    ("mrt-json", "mrt", "order-summary-json.mrt"),
    ("rdl", "rdl", "order-summary.rdl"),
    ("repx", "repx", "employee-list.repx"),
];

fn sample_path(dir: &str, file: &str) -> String {
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/").to_string() + dir + "/" + file
}

fn import_pinned(importer: &str, dir: &str, file: &str) -> rpt_import_core::ImportedProject {
    let path = sample_path(dir, file);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("corpus file {path}: {e}"));
    let source = format!("{importer}/{file}");
    match importer {
        "birt" => import_birt(
            &bytes,
            &BirtImportOptions {
                source_name: source,
            },
        ),
        "frx" => import_frx(
            &bytes,
            &FrxImportOptions {
                source_name: source,
            },
        ),
        "jrxml" => import_jrxml(
            &bytes,
            &JrxmlImportOptions {
                source_name: source,
            },
        ),
        "mrt" | "mrt-json" => import_mrt(
            &bytes,
            &MrtImportOptions {
                source_name: source,
            },
        ),
        "rdl" => import_rdl(
            &bytes,
            &RdlImportOptions {
                source_name: source,
            },
        ),
        "repx" => import_repx(
            &bytes,
            &RepxImportOptions {
                source_name: source,
            },
        ),
        other => panic!("unknown corpus importer {other}"),
    }
    .unwrap_or_else(|e| panic!("{importer}/{file}: import failed: {e}"))
}

#[test]
fn every_pinned_importer_emits_valid_v2_directly() {
    for (importer, dir, file) in CORPUS {
        let imported = import_pinned(importer, dir, file);
        let ir = &imported.ir;

        assert_eq!(
            ir.schema_version,
            v2::SCHEMA_VERSION,
            "{importer}/{file}: not a v2 producer"
        );
        assert_eq!(
            ir.schema.as_deref(),
            Some(v2::SCHEMA_URL),
            "{importer}/{file}"
        );
        assert_eq!(ir.layout, rpt_core::Layout::Positioned, "{importer}/{file}");
        assert_eq!(
            ir.meta.importer.as_deref(),
            Some(if importer == "mrt-json" {
                "mrt"
            } else {
                importer
            }),
            "{importer}/{file}: meta.importer"
        );
        v2::validate_errors(ir)
            .unwrap_or_else(|errors| panic!("{importer}/{file}: v2 invalid: {errors:?}"));

        // The source declares a data set/query: it is preserved inert.
        assert!(
            !ir.data_sources.is_empty(),
            "{importer}/{file}: dataSources[] is empty"
        );

        // The serialized file carries no v0/v1 registry key.
        let text = serde_json::to_string(ir).unwrap();
        for legacy_key in [
            "\"bindings\"",
            "\"repeats\"",
            "\"conditions\"",
            "\"visibilities\"",
            "\"assets\"",
            "\"assetId\"",
        ] {
            assert!(
                !text.contains(legacy_key),
                "{importer}/{file}: legacy key {legacy_key} leaked"
            );
        }
    }
}

#[test]
fn imported_images_are_self_contained_data_uris() {
    for (importer, dir, file) in CORPUS {
        let imported = import_pinned(importer, dir, file);
        for node in common::nodes(&imported.ir) {
            let Some(image) = &node.image else {
                continue;
            };
            let source = image.source.as_deref().unwrap_or("");
            assert!(
                source.starts_with("data:image/"),
                "{importer}/{file}: image source is not a self-contained data URI: {source}"
            );
        }
    }
}

// ── Legacy migration path (v1 → v2 reader bridge) ─────────────────────────

fn legacy_fixture() -> rpt_core::ProjectIr {
    use rpt_core::{
        Asset, Binding, Condition, ConditionOperator, CustomSize, Field, FieldType, Frame,
        IR_SCHEMA_VERSION_POSITIONED, Layout, Margins, Meta, Mm, Node, NodeId, NodeKind, PageSetup,
        PageSize, ProjectIr, Repeat, TotalDef, TotalKind, TotalScope, Visibility,
    };

    let mm = |value: f64| Mm::from_f64(value).unwrap();
    let signed = |value: f64| rpt_core::MmSigned::from_f64(value).unwrap();
    let frame = || Frame {
        x: signed(0.0),
        y: signed(0.0),
        width: mm(100.0),
        height: mm(10.0),
    };
    let field = Node {
        id: NodeId::new("qty").unwrap(),
        kind: NodeKind::Field,
        text: None,
        children: None,
        runs: None,
        asset_id: None,
        table: None,
        style_hints: None,
        frame: Some(frame()),
        role: None,
        checkbox: None,
        barcode: None,
        crosstab: None,
        chart: None,
    };
    let qty_total = Node {
        id: NodeId::new("qty-total").unwrap(),
        kind: NodeKind::Field,
        text: None,
        children: None,
        runs: None,
        asset_id: None,
        table: None,
        style_hints: None,
        frame: Some(frame()),
        role: None,
        checkbox: None,
        barcode: None,
        crosstab: None,
        chart: None,
    };
    let repeat_node = Node {
        id: NodeId::new("lines").unwrap(),
        kind: NodeKind::Repeat,
        text: None,
        children: Some(vec![field.clone()]),
        runs: None,
        asset_id: None,
        table: None,
        style_hints: None,
        frame: Some(frame()),
        role: None,
        checkbox: None,
        barcode: None,
        crosstab: None,
        chart: None,
    };
    let conditional = Node {
        id: NodeId::new("cond").unwrap(),
        kind: NodeKind::Conditional,
        text: None,
        children: Some(vec![]),
        runs: None,
        asset_id: None,
        table: None,
        style_hints: None,
        frame: Some(frame()),
        role: None,
        checkbox: None,
        barcode: None,
        crosstab: None,
        chart: None,
    };
    let image = Node {
        id: NodeId::new("logo").unwrap(),
        kind: NodeKind::Image,
        text: None,
        children: None,
        runs: None,
        asset_id: Some("img-abc".to_string()),
        table: None,
        style_hints: None,
        frame: Some(frame()),
        role: None,
        checkbox: None,
        barcode: None,
        crosstab: None,
        chart: None,
    };
    let root = Node {
        id: NodeId::new("root").unwrap(),
        kind: NodeKind::Section,
        text: None,
        children: Some(vec![repeat_node, conditional, image, qty_total]),
        runs: None,
        asset_id: None,
        table: None,
        style_hints: None,
        frame: Some(Frame {
            x: signed(0.0),
            y: signed(0.0),
            width: mm(100.0),
            height: mm(0.0),
        }),
        role: None,
        checkbox: None,
        barcode: None,
        crosstab: None,
        chart: None,
    };
    ProjectIr {
        schema_version: IR_SCHEMA_VERSION_POSITIONED.to_string(),
        meta: Meta {
            importer: Some("legacy".to_string()),
            name: "legacy".to_string(),
            description: None,
        },
        page_setup: PageSetup {
            size: PageSize::Custom(CustomSize {
                width: mm(100.0),
                height: mm(100.0),
            }),
            margins: Margins {
                top: mm(0.0),
                right: mm(0.0),
                bottom: mm(0.0),
                left: mm(0.0),
            },
            columns: None,
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
        },
        layout: Layout::Positioned,
        fields: vec![Field {
            path: "line.Qty".to_string(),
            kind: FieldType::Number,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        }],
        document: root,
        bindings: vec![Binding {
            node_id: NodeId::new("qty").unwrap(),
            field_path: "line.Qty".to_string(),
            expr: None,
        }],
        repeats: vec![Repeat {
            node_id: NodeId::new("lines").unwrap(),
            collection_path: "line".to_string(),
            alias: "line".to_string(),
            groups: Vec::new(),
            filter: None,
        }],
        conditions: vec![Condition {
            node_id: NodeId::new("cond").unwrap(),
            field_path: "line.Qty".to_string(),
            operator: ConditionOperator::Truthy,
            value: None,
        }],
        visibilities: vec![Visibility {
            node_id: NodeId::new("qty").unwrap(),
            expr: None,
        }],
        totals: vec![TotalDef {
            id: "totalQty".to_string(),
            node_ids: vec![NodeId::new("qty-total").unwrap()],
            kind: TotalKind::Sum,
            field_path: "line.Qty".to_string(),
            scope: TotalScope::Report,
            reset_on: None,
        }],
        assets: vec![Asset {
            id: "img-abc".to_string(),
            media_type: "image/png".to_string(),
            data_base64: rpt_core::b64::encode(&[0x89, b'P', b'N', b'G']),
        }],
        losses: Vec::new(),
        decisions: Vec::new(),
    }
}

#[test]
fn legacy_v1_document_still_migrates_in_memory() {
    let legacy = legacy_fixture();
    legacy.validate().expect("the v1 fixture is valid");
    let migrated = v2::migrate(&legacy).expect("the legacy bridge accepts v1");
    v2::validate_errors(&migrated.ir).expect("the migrated v2 document validates");

    assert_eq!(migrated.ir.schema_version, "2");
    assert_eq!(migrated.ir.layout, rpt_core::Layout::Positioned);

    let nodes = common::nodes(&migrated.ir);
    let qty = nodes.iter().find(|node| node.id.as_str() == "qty").unwrap();
    assert_eq!(
        qty.data
            .as_ref()
            .and_then(|data| data.field_path.as_deref()),
        Some("line.Qty")
    );
    assert_eq!(qty.hide_when, Some(None));
    let qty_total = nodes
        .iter()
        .find(|node| node.id.as_str() == "qty-total")
        .unwrap();
    assert_eq!(qty_total.total_id.as_deref(), Some("totalQty"));
    assert!(qty_total.data.is_none());

    let lines = nodes
        .iter()
        .find(|node| node.id.as_str() == "lines")
        .unwrap();
    assert_eq!(lines.repeat.as_ref().unwrap().collection_path, "line");
    let cond = nodes
        .iter()
        .find(|node| node.id.as_str() == "cond")
        .unwrap();
    assert_eq!(cond.condition.as_ref().unwrap().field_path, "line.Qty");
    let logo = nodes
        .iter()
        .find(|node| node.id.as_str() == "logo")
        .unwrap();
    assert!(
        logo.image
            .as_ref()
            .unwrap()
            .source
            .as_deref()
            .unwrap_or("")
            .starts_with("assets/")
    );
    assert_eq!(migrated.assets.len(), 1);

    // The writer emits no legacy registry keys.
    let text = serde_json::to_string(&migrated.ir).unwrap();
    for legacy_key in [
        "\"bindings\"",
        "\"repeats\"",
        "\"conditions\"",
        "\"visibilities\"",
        "\"assetId\"",
    ] {
        assert!(!text.contains(legacy_key), "legacy key {legacy_key} leaked");
    }
}
