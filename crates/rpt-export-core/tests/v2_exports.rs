//! WP19 acceptance: the exporters read `rpt_core::v2::ProjectIr` directly and
//! build the engine dictionaries from the inline model (`data`, `repeat`,
//! `condition`, `hideWhen`, `totalId`). Covers all four targets, the engine
//! calls, the table/image/run HTML, the inert authoring metadata
//! (`gridRef`/`behavior`/inert roles/label/notes) and the proof that legacy
//! registry keys are not read on the v2 path.

mod common;

use rpt_core::v2::{
    self, Anchor, BarcodeDef, BarcodeSymbology, Behavior, ChartDef, ChartKind, ChartSeries,
    ConditionSpec, Field, FieldFormat, FormatKind, Grid, GridRef, ImageSpec, Meta, Node, Overflow,
    PageSetup, ProjectIr, RepeatSpec, TableCell, TableDef, TableRow, TotalDef,
};
use rpt_core::{
    CheckboxDef, ConditionOperator, CrosstabDef, Expr, Frame, Layout, Margins, Mm, MmSigned,
    NodeKind, PageSize, PresetSize, RunStyle, SortDir, TextRun, TotalKind, TotalScope,
};
use rpt_export_core::{ExportOptions, export_v2};
use serde_json::json;

const SCRIPT: &str = "to_upper(field(\"customer.name\")) + \"!\"";
const GUARD: &str = "field(\"customer.hidden\") == true";
const FILTER: &str = "field(\"line.qty\") > 0";

fn frame(x: f64, y: f64, w: f64, h: f64) -> Frame {
    Frame::new(
        MmSigned::from_f64(x).unwrap(),
        MmSigned::from_f64(y).unwrap(),
        Mm::from_f64(w).unwrap(),
        Mm::from_f64(h).unwrap(),
    )
}

fn page_setup(grid: Option<Grid>) -> PageSetup {
    PageSetup {
        size: PageSize::Preset(PresetSize::A4),
        margins: Margins {
            top: Mm::from_i64(10).unwrap(),
            right: Mm::from_i64(10).unwrap(),
            bottom: Mm::from_i64(10).unwrap(),
            left: Mm::from_i64(10).unwrap(),
        },
        columns: None,
        grid,
        running_header: None,
        running_footer: None,
        show_page_numbers: None,
    }
}

fn field_def(path: &str, kind: v2::FieldType, format: Option<FieldFormat>) -> Field {
    Field {
        path: path.to_string(),
        kind,
        label: None,
        description: None,
        source_id: None,
        model_path: None,
        format,
        prompt: None,
        default: None,
        multi: None,
    }
}

fn expr(source: &str) -> Expr {
    Expr {
        lang: "rhai".to_string(),
        source: source.to_string(),
    }
}

fn image_node(id: &str, source: Option<&str>) -> Node {
    let node = Node::new(id, NodeKind::Image).unwrap();
    match source {
        Some(source) => node.with_image(ImageSpec::data_uri(source)),
        None => node,
    }
}

fn checkbox_node(id: &str, path: &str) -> Node {
    let mut node = Node::new(id, NodeKind::Checkbox)
        .unwrap()
        .with_data_field(path);
    node.checkbox = Some(CheckboxDef {});
    node
}

fn barcode_node(id: &str, path: &str) -> Node {
    let mut node = Node::new(id, NodeKind::Barcode)
        .unwrap()
        .with_data_field(path);
    node.barcode = Some(BarcodeDef {
        symbology: BarcodeSymbology::Code128,
    });
    node
}

fn crosstab_node(id: &str) -> Node {
    let mut node = Node::new(id, NodeKind::Crosstab).unwrap();
    node.crosstab = Some(CrosstabDef {
        row_key_path: "line.region".to_string(),
        col_key_path: "line.product".to_string(),
        measure_path: "line.qty".to_string(),
        agg: TotalKind::Sum,
        totals: None,
        grid: false,
        suppress_empty_rows: false,
        suppress_empty_columns: false,
        row_keys: Vec::new(),
        col_keys: Vec::new(),
    });
    node
}

fn chart_node(id: &str) -> Node {
    let mut node = Node::new(id, NodeKind::Chart).unwrap();
    node.chart = Some(ChartDef {
        kind: ChartKind::Bar,
        category_path: "line.region".to_string(),
        series: vec![ChartSeries {
            path: "line.qty".to_string(),
            agg: TotalKind::Sum,
        }],
        empty: false,
    });
    node
}

/// A flow v2 document exercising every engine dictionary plus the WP9/WP10
/// leaf HTML (runs, table, images, checkbox, barcode, crosstab, chart).
fn flow_v2() -> ProjectIr {
    let table = TableDef {
        columns: vec![Mm::from_f64(20.0).unwrap(), Mm::from_f64(40.0).unwrap()],
        rows: vec![
            TableRow {
                cells: vec![TableCell {
                    children: vec![Node::text("gridHead", "Sku").unwrap()],
                    col_span: Some(2),
                    row_span: None,
                    style_hints: None,
                }],
            },
            TableRow {
                cells: vec![
                    TableCell {
                        children: vec![
                            Node::field("lineNote")
                                .unwrap()
                                .with_data_field("line.note"),
                            image_node("cellPic", Some("data:image/png;base64,iVBORw0KGgo=")),
                            checkbox_node("cellFlag", "line.flag"),
                            barcode_node("cellBar", "line.note"),
                        ],
                        col_span: None,
                        row_span: None,
                        style_hints: None,
                    },
                    TableCell {
                        children: vec![Node::text("cellText", "cell").unwrap()],
                        col_span: None,
                        row_span: None,
                        style_hints: None,
                    },
                ],
            },
        ],
    };
    let mut grid = Node::new("grid", NodeKind::Table).unwrap();
    grid.table = Some(table);

    let lines = Node::repeat(
        "lines",
        vec![
            Node::field("lineQty").unwrap().with_data_field("line.qty"),
            grid,
            crosstab_node("pivot"),
            chart_node("revenue"),
        ],
    )
    .unwrap()
    .with_repeat(RepeatSpec {
        collection_path: "invoice.lines".to_string(),
        alias: "line".to_string(),
        groups: Vec::new(),
        filter: Some(expr(FILTER)),
    });

    let root = Node::section(
        "root",
        vec![
            Node::new("rich", NodeKind::Text).unwrap().with_runs(vec![
                TextRun::plain("Hello "),
                TextRun::styled(
                    "world",
                    RunStyle {
                        bold: Some(true),
                        ..RunStyle::default()
                    },
                ),
            ]),
            Node::field("customerField")
                .unwrap()
                .with_data_field("customer.name"),
            Node::field("formattedTotal")
                .unwrap()
                .with_data_field("invoice.total"),
            Node::field("exprField")
                .unwrap()
                .with_data_expr(expr(SCRIPT)),
            Node::field("totalField").unwrap().with_total("totalQty"),
            lines,
            Node::conditional("paid", vec![Node::text("paidNote", "paid").unwrap()])
                .unwrap()
                .with_condition(ConditionSpec {
                    field_path: "invoice.status".to_string(),
                    operator: ConditionOperator::Equals,
                    value: Some(json!("paid")),
                }),
            Node::text("guarded", "guarded content")
                .unwrap()
                .with_hide_when(Some(expr(GUARD))),
            image_node("logo", Some("data:image/png;base64,iVBORw0KGgo=")),
            checkbox_node("flag", "line.flag"),
            barcode_node("skuBar", "line.note"),
            crosstab_node("bodyPivot"),
            chart_node("bodyChart"),
        ],
    )
    .unwrap();

    ProjectIr {
        schema: None,
        schema_version: v2::SCHEMA_VERSION.to_string(),
        layout: Layout::Flow,
        meta: Meta {
            name: "v2 export".to_string(),
            description: None,
            version: None,
            author: None,
            importer: None,
        },
        page_setup: page_setup(None),
        data_sources: Vec::new(),
        fields: vec![
            field_def("customer.name", v2::FieldType::String, None),
            field_def(
                "invoice.total",
                v2::FieldType::Number,
                Some(FieldFormat::new(FormatKind::Number, "#,##0.00")),
            ),
            field_def("invoice.status", v2::FieldType::String, None),
            field_def("line.qty", v2::FieldType::Number, None),
            field_def("line.note", v2::FieldType::String, None),
            field_def("line.flag", v2::FieldType::Boolean, None),
            field_def("line.region", v2::FieldType::String, None),
            field_def("line.product", v2::FieldType::String, None),
        ],
        document: root,
        totals: vec![TotalDef {
            id: "totalQty".to_string(),
            kind: TotalKind::Sum,
            field_path: "line.qty".to_string(),
            scope: TotalScope::Report,
            reset_on: None,
        }],
        variables: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
    }
}

/// A positioned v2 document carrying the authoring-only metadata: `gridRef`,
/// `behavior`, inert roles, `label` and `notes`. None of it may produce
/// output; the page-header role keeps its v1 stamp semantics.
fn positioned_v2() -> ProjectIr {
    let header_band = Node::section(
        "groupHeaderBand",
        vec![
            Node::field("regionField")
                .unwrap()
                .with_data_field("line.region")
                .with_frame(frame(0.0, 0.0, 40.0, 6.0)),
        ],
    )
    .unwrap()
    .with_frame(frame(0.0, 0.0, 190.0, 8.0));

    let qty = Node::field("line-qty")
        .unwrap()
        .with_data_field("line.qty")
        .with_frame(frame(0.0, 0.0, 47.5, 6.0))
        .with_grid_ref(GridRef { col: 0, span: 3 })
        .with_behavior(Behavior {
            overflow: Some(Overflow::Truncate),
            anchor: Some(Anchor::Fixed),
        })
        .with_label("Quantity cell")
        .with_notes("keep with the row");

    let lines = Node::repeat("lines", vec![qty])
        .unwrap()
        .with_frame(frame(0.0, 20.0, 190.0, 30.0))
        .with_repeat(RepeatSpec {
            collection_path: "invoice.lines".to_string(),
            alias: "line".to_string(),
            groups: vec![v2::GroupDef {
                id: "byRegion".to_string(),
                key_path: "line.region".to_string(),
                period: None,
                sort_dir: SortDir::Asc,
                repeat_header: true,
                keep_together: None,
                visible_groups_per_page: None,
                start_new_page: None,
                union: None,
                min_height_to_start_new_page: None,
                reset_page_number: None,
                header: Some(header_band),
                footer: None,
            }],
            filter: None,
        });

    let page_header = Node::section(
        "pageHead",
        vec![
            Node::text("pageHeadText", "Header")
                .unwrap()
                .with_frame(frame(0.0, 0.0, 40.0, 6.0)),
        ],
    )
    .unwrap()
    .with_frame(frame(0.0, 0.0, 190.0, 10.0))
    .with_role(v2::Role::PageHeader);

    let inert = Node::section(
        "inert-band",
        vec![
            Node::text("inertText", "Report header")
                .unwrap()
                .with_frame(frame(0.0, 0.0, 40.0, 6.0)),
        ],
    )
    .unwrap()
    .with_frame(frame(0.0, 0.0, 190.0, 10.0))
    .with_role(v2::Role::ReportHeader)
    .with_label("Inert band")
    .with_notes("provenance only");

    let total_display = Node::field("grandTotal")
        .unwrap()
        .with_total("totalQty")
        .with_frame(frame(0.0, 50.0, 47.5, 6.0));

    let root = Node::section("root", vec![page_header, inert, lines, total_display])
        .unwrap()
        .with_frame(frame(0.0, 0.0, 190.0, 200.0));

    ProjectIr {
        schema: None,
        schema_version: v2::SCHEMA_VERSION.to_string(),
        layout: Layout::Positioned,
        meta: Meta {
            name: "v2 positioned".to_string(),
            description: None,
            version: None,
            author: None,
            importer: None,
        },
        page_setup: page_setup(Some(Grid { columns: 12 })),
        data_sources: Vec::new(),
        fields: vec![
            field_def("line.qty", v2::FieldType::Number, None),
            field_def("line.region", v2::FieldType::String, None),
        ],
        document: root,
        totals: vec![TotalDef {
            id: "totalQty".to_string(),
            kind: TotalKind::Sum,
            field_path: "line.qty".to_string(),
            scope: TotalScope::Report,
            reset_on: None,
        }],
        variables: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
    }
}

fn templates(ir: &ProjectIr, target: &str) -> String {
    export_v2(
        ir,
        &std::collections::BTreeMap::new(),
        target,
        &ExportOptions::default(),
    )
    .unwrap_or_else(|err| panic!("{target}: {err}"))
    .iter()
    .filter(|file| {
        file.path.ends_with(".hbs")
            || file.path.ends_with(".cshtml")
            || file.path.ends_with(".liquid")
            || file.path.ends_with(".vue")
    })
    .map(|file| file.content.clone())
    .collect::<Vec<_>>()
    .join("\n")
}

#[test]
fn v2_engine_dictionaries_are_built_from_the_inline_model() {
    let ir = flow_v2();
    let maps = rpt_export_core::resolve_v2::engine_maps(&ir);
    assert_eq!(maps.data["exprField"].expr.as_ref().unwrap().source, SCRIPT);
    assert_eq!(
        maps.repeats["lines"].filter.as_ref().unwrap().source,
        FILTER
    );
    assert_eq!(maps.conditions["paid"].field_path, "invoice.status");
    assert_eq!(maps.visibilities["guarded"].as_ref().unwrap().source, GUARD);
    assert_eq!(maps.totals["totalField"].as_str(), "totalQty");
    assert_eq!(maps.formats["formattedTotal"].pattern, "#,##0.00");
    assert_eq!(
        maps.barcodes.get("skuBar"),
        Some(&BarcodeSymbology::Code128)
    );
    assert!(maps.crosstabs.contains_key("bodyPivot"));
    assert!(maps.charts.contains_key("bodyChart"));
}

#[test]
fn all_four_targets_emit_the_engine_calls_from_inline_v2_fields() {
    let ir = flow_v2();
    ir.validate()
        .unwrap_or_else(|errors| panic!("flow fixture invalid: {errors:?}"));
    let cases: [(&str, &[&str]); 4] = [
        (
            "handlebars",
            &[
                "{{rs-expr \"exprField\"}}",
                "{{#unless (rs-visibility \"guarded\")}}",
                "{{#if (rs-filter \"lines\")}}",
                "{{rs-total \"totalQty\"}}",
                "{{rs-format \"formattedTotal\"}}",
                "{{{rs-barcode \"skuBar\"}}}",
                "{{{rs-crosstab \"bodyPivot\"}}}",
                "{{{rs-chart \"bodyChart\"}}}",
            ],
        ),
        (
            "razor",
            &[
                "@Model.Expressions[\"exprField\"]",
                "@if (!(Model.Visibilities[\"guarded\"]))",
                "@if (Model.Filters[\"lines\"])",
                "@Model.Totals[\"totalQty\"]",
                "@Model.Formats[\"formattedTotal\"]",
                "@Html.Raw(Model.Barcodes[\"skuBar\"])",
                "@Html.Raw(Model.Crosstabs[\"bodyPivot\"])",
                "@Html.Raw(Model.Charts[\"bodyChart\"])",
            ],
        ),
        (
            "liquid",
            &[
                "{{ expressions[\"exprField\"] }}",
                "{% unless visibilities[\"guarded\"] %}",
                "{% if filters[\"lines\"] %}",
                "{{ totals.totalQty }}",
                "{{ formats[\"formattedTotal\"] }}",
                "{{ barcodes[\"skuBar\"] }}",
                "{{ crosstabs[\"bodyPivot\"] }}",
                "{{ charts[\"bodyChart\"] }}",
            ],
        ),
        (
            "vue",
            &[
                "{{ expressions[\"exprField\"] }}",
                "<template v-if=\"!(visibilities['guarded'])\">",
                "<template v-if=\"filters['lines']\">",
                "{{ totals.totalQty }}",
                "{{ formats[\"formattedTotal\"] }}",
                "<span v-html=\"barcodes['skuBar']\"></span>",
                "<span v-html=\"crosstabs['bodyPivot']\"></span>",
                "<span v-html=\"charts['bodyChart']\"></span>",
            ],
        ),
    ];
    for (target, calls) in cases {
        let out = templates(&ir, target);
        for call in calls {
            assert!(out.contains(call), "{target}: missing {call}\n{out}");
        }
        // The lowered scripts never appear as template logic.
        assert!(!out.contains(SCRIPT), "{target}: the source script leaked");
        assert!(!out.contains(GUARD), "{target}: the guard script leaked");
        assert!(!out.contains(FILTER), "{target}: the filter script leaked");
    }
}

#[test]
fn v2_generated_models_carry_the_engine_dictionaries() {
    let ir = flow_v2();
    let files = export_v2(
        &ir,
        &std::collections::BTreeMap::new(),
        "razor",
        &ExportOptions::default(),
    )
    .expect("razor export");
    let model = files
        .iter()
        .find(|file| file.path == "ReportModel.cs")
        .expect("ReportModel.cs")
        .content
        .clone();
    for member in [
        "public Dictionary<string, decimal> Totals",
        "public Dictionary<string, object> Expressions",
        "public Dictionary<string, bool> Visibilities",
        "public Dictionary<string, bool> Filters",
        "public Dictionary<string, string> Barcodes",
        "public Dictionary<string, string> Crosstabs",
        "public Dictionary<string, string> Charts",
    ] {
        assert!(
            model.contains(member),
            "Razor model missing {member}\n{model}"
        );
    }
    let files = export_v2(
        &ir,
        &std::collections::BTreeMap::new(),
        "vue",
        &ExportOptions::default(),
    )
    .expect("vue export");
    let sfc = files
        .iter()
        .find(|file| file.path == "Report.vue")
        .expect("Report.vue")
        .content
        .clone();
    for prop in [
        "totals: ReportTotals;",
        "expressions: ReportExpressions;",
        "formats: ReportFormats;",
        "visibilities: ReportVisibilities;",
        "filters: ReportFilters;",
        "barcodes: ReportBarcodes;",
        "crosstabs: ReportCrosstabs;",
        "charts: ReportCharts;",
    ] {
        assert!(sfc.contains(prop), "Vue SFC missing {prop}\n{sfc}");
    }

    // Groups live on the positioned fixture: the per-row marks are declared.
    let files = export_v2(
        &positioned_v2(),
        &std::collections::BTreeMap::new(),
        "vue",
        &ExportOptions::default(),
    )
    .expect("positioned vue export");
    let sfc = files
        .iter()
        .find(|file| file.path == "Report.vue")
        .expect("Report.vue")
        .content
        .clone();
    assert!(sfc.contains("type ReportGroupMarks = Record<string, boolean>;"));
    assert!(sfc.contains("groupStarts: ReportGroupMarks;"));
    assert!(sfc.contains("groupEnds: ReportGroupMarks;"));
}

#[test]
fn v2_external_image_sources_embed_known_bytes_or_keep_the_path() {
    // A tiny PNG magic header is enough for `media_type_for_bytes`.
    let png = b"\x89PNG\r\n\x1a\npayload".to_vec();
    let mut bytes = std::collections::BTreeMap::new();
    bytes.insert("assets/logo.png".to_string(), png.clone());

    let external = Node::new("logo", NodeKind::Image)
        .unwrap()
        .with_image(ImageSpec::path("assets/logo.png"));
    let embedded = image_node("seal", Some("data:image/png;base64,iVBORw0KGgo="));
    let root = Node::section("root", vec![external, embedded]).unwrap();
    let ir = ProjectIr {
        schema: None,
        schema_version: v2::SCHEMA_VERSION.to_string(),
        layout: Layout::Flow,
        meta: Meta {
            name: "external images".to_string(),
            description: None,
            version: None,
            author: None,
            importer: None,
        },
        page_setup: page_setup(None),
        data_sources: Vec::new(),
        fields: Vec::new(),
        document: root,
        totals: Vec::new(),
        variables: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
    };
    ir.validate()
        .expect("the external-source fixture validates");

    // Without bytes the template references the reportset-relative path.
    let out = templates(&ir, "handlebars");
    assert!(
        out.contains("<img class=\"rs-image\" data-node-id=\"logo\" src=\"assets/logo.png\">"),
        "{out}"
    );
    assert!(
        out.contains(
            "<img class=\"rs-image\" data-node-id=\"seal\" src=\"data:image/png;base64,iVBORw0KGgo=\">"
        ),
        "{out}"
    );
    // With bytes the template embeds the media inline (the v1 behavior).
    let files = export_v2(&ir, &bytes, "handlebars", &ExportOptions::default())
        .expect("export with asset bytes");
    let out = files
        .iter()
        .find(|file| file.path == "report.hbs")
        .expect("report.hbs")
        .content
        .clone();
    let expected = format!(
        "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,{}\">",
        rpt_core::b64::encode(&png)
    );
    assert!(out.contains(&expected), "{out}");
}

#[test]
fn v2_tables_images_and_runs_keep_the_v1_html_shape() {
    let ir = flow_v2();
    for target in ["handlebars", "razor", "liquid", "vue"] {
        let out = templates(&ir, target);
        assert!(
            out.contains("<table class=\"rs-table\" data-node-id=\"grid\">"),
            "{target}: missing the table grid\n{out}"
        );
        assert!(
            out.contains("<col style=\"width:20mm\">"),
            "{target}: missing the column widths\n{out}"
        );
        assert!(
            out.contains(
                "<img class=\"rs-image\" data-node-id=\"logo\" src=\"data:image/png;base64,iVBORw0KGgo=\">"
            ),
            "{target}: missing the embedded image\n{out}"
        );
        assert!(
            out.contains("<span style=\"font-weight: 700\">world</span>"),
            "{target}: missing the rich run span\n{out}"
        );
    }
}

#[test]
fn positioned_v2_ignores_grid_ref_behavior_inert_roles_and_labels() {
    let ir = positioned_v2();
    ir.validate()
        .unwrap_or_else(|errors| panic!("positioned fixture invalid: {errors:?}"));
    let out = templates(&ir, "handlebars");
    // The page-header role keeps the v1 stamp; the inert role is plain body.
    assert!(out.contains("data-node-id=\"pageHead\""), "{out}");
    assert!(out.contains("data-node-id=\"inert-band\""), "{out}");
    // Authoring metadata produces no output.
    for hidden in [
        "gridRef",
        "behavior",
        "truncate",
        "fixed",
        "Quantity cell",
        "keep with the row",
        "reportHeader",
        "Inert band",
        "provenance only",
    ] {
        assert!(
            !out.contains(hidden),
            "authoring metadata {hidden:?} leaked into the template\n{out}"
        );
    }
    // The positioned frames and engine calls still render (the body stack
    // follows the page-header stamp: inert band at 10mm, repeat at 40mm).
    assert!(out.contains("left:0mm;top:40mm;width:190mm;"), "{out}");
    assert!(
        out.contains("{{#if (rs-group-start \"byRegion\")}}"),
        "{out}"
    );
    assert!(out.contains("{{rs-total \"totalQty\"}}"), "{out}");
}

#[test]
fn v2_path_never_reads_legacy_registry_keys() {
    let ir = flow_v2();
    let mut value = serde_json::to_value(&ir).expect("serializes");
    let object = value.as_object_mut().expect("object");
    // A v1-shaped set of registries with decoys: the v2 reader ignores them
    // (property.unknown warnings) and the exporters read the inline model only.
    object.insert(
        "bindings".to_string(),
        json!([{ "nodeId": "customerField", "fieldPath": "bogus.path" }]),
    );
    object.insert(
        "repeats".to_string(),
        json!([{ "nodeId": "lines", "collectionPath": "bogus.collection", "alias": "bogus" }]),
    );
    object.insert(
        "visibilities".to_string(),
        json!([{ "nodeId": "guarded", "expr": null }]),
    );
    object.insert(
        "conditions".to_string(),
        json!([{ "nodeId": "paid", "fieldPath": "bogus.path", "operator": "truthy" }]),
    );
    // `totals[]` exists in v2 too, but `nodeIds` is the retired v1 display
    // registry: the v2 display source is the node's own `totalId`.
    let totals = object
        .get_mut("totals")
        .and_then(|value| value.as_array_mut())
        .expect("the fixture carries totals");
    totals[0]["nodeIds"] = json!(["customerField"]);
    let loaded = v2::from_json_value(value).expect("the v2 reader tolerates the extra keys");
    assert!(
        loaded
            .warnings
            .iter()
            .any(|finding| finding.code == "property.unknown"),
        "the reader reports the ignored keys explicitly"
    );
    let out = export_v2(
        &loaded.ir,
        &loaded.assets,
        "handlebars",
        &ExportOptions::default(),
    )
    .expect("v2 export succeeds")
    .into_iter()
    .find(|file| file.path == "report.hbs")
    .expect("report.hbs")
    .content;
    assert!(out.contains("{{customer.name}}"), "{out}");
    assert!(
        out.contains("{{#each invoice.lines as |line|}}"),
        "a legacy repeat registry was read\n{out}"
    );
    assert!(
        out.contains("{{#if (eq invoice.status \"paid\")}}"),
        "a legacy condition registry was read\n{out}"
    );
    assert!(
        out.contains("{{#unless (rs-visibility \"guarded\")}}"),
        "a legacy visibility registry was read\n{out}"
    );
    assert_eq!(
        out.matches("{{rs-total \"totalQty\"}}").count(),
        1,
        "totals[].nodeIds was read as a display source\n{out}"
    );
    assert!(!out.contains("bogus"), "a legacy registry was read\n{out}");
}

#[test]
fn blank_sample_v1_and_migrated_v2_export_identically() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/blank/report.rpts"
    ))
    .expect("the blank sample is readable");
    let ir: rpt_core::ProjectIr = serde_json::from_str(&text).expect("the sample parses as v0");
    ir.validate().expect("the sample validates");
    common::assert_v1_v2_parity(&ir);
}

/// `textTransform` is a live style key: every target maps it to the CSS
/// declaration (docs/FORMAT.md §styleHints), never dropping it silently.
#[test]
fn text_transform_maps_to_css_for_every_target() {
    let style: rpt_core::NodeStyle =
        serde_json::from_value(json!({ "bold": true, "textTransform": "uppercase" }))
            .expect("textTransform parses");
    assert_eq!(
        rpt_export_core::css::style_hints_to_css(Some(&style)),
        "font-weight: 700; text-transform: uppercase"
    );

    let mut ir = ProjectIr {
        schema: None,
        schema_version: v2::SCHEMA_VERSION.to_string(),
        layout: Layout::Flow,
        meta: Meta {
            name: "Text transform".to_string(),
            description: None,
            version: None,
            author: None,
            importer: None,
        },
        page_setup: page_setup(None),
        data_sources: Vec::new(),
        fields: Vec::new(),
        document: Node::new("root", NodeKind::Section).unwrap(),
        totals: Vec::new(),
        variables: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
    };
    let styled = Node::new("shout", NodeKind::Text)
        .unwrap()
        .with_text("quiet")
        .with_style(style);
    ir.document.children = Some(vec![styled]);
    ir.validate().expect("the fixture validates");

    for target in ["handlebars", "razor", "liquid", "vue"] {
        let files = export_v2(
            &ir,
            &std::collections::BTreeMap::new(),
            target,
            &ExportOptions::default(),
        )
        .unwrap_or_else(|err| panic!("{target}: {err}"));
        let out = files
            .iter()
            .map(|file| file.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            out.contains("text-transform: uppercase"),
            "{target} dropped textTransform\n{out}"
        );
    }
}

#[test]
fn nested_relation_paths_and_parameter_declarations_export() {
    // CE2 (D019): a relation path stays whole in `fields[].path` (the model
    // nests it) and a parameter declaration keeps its `?Name` binding. The
    // four targets emit resolvable references, not a truncated segment.
    let mut ir = flow_v2();
    ir.data_sources.push(v2::DataSource {
        id: "Employees".to_string(),
        kind: "dataset".to_string(),
        description: None,
        query: None,
        model_ref: None,
        model: Some(v2::DataModel {
            version: v2::MODEL_VERSION,
            root: v2::ModelNode {
                name: "Employees".to_string(),
                kind: v2::ModelKind::Array,
                label: None,
                description: None,
                nullable: None,
                source_path: None,
                children: None,
                item: Some(Box::new(v2::ModelNode {
                    name: "row".to_string(),
                    kind: v2::ModelKind::Object,
                    label: None,
                    description: None,
                    nullable: None,
                    source_path: None,
                    children: Some(vec![
                        v2::ModelNode {
                            name: "Floor".to_string(),
                            kind: v2::ModelKind::String,
                            label: None,
                            description: None,
                            nullable: None,
                            source_path: None,
                            children: None,
                            item: None,
                        },
                        v2::ModelNode {
                            name: "Person".to_string(),
                            kind: v2::ModelKind::Object,
                            label: None,
                            description: None,
                            nullable: None,
                            source_path: None,
                            children: Some(vec![v2::ModelNode {
                                name: "Office".to_string(),
                                kind: v2::ModelKind::String,
                                label: None,
                                description: None,
                                nullable: None,
                                source_path: None,
                                children: None,
                                item: None,
                            }]),
                            item: None,
                        },
                    ]),
                    item: None,
                })),
            },
        }),
    });
    ir.fields.push(Field {
        path: "employees.Person.Office".to_string(),
        kind: v2::FieldType::String,
        label: None,
        description: None,
        source_id: Some("Employees".to_string()),
        model_path: Some("Employees.Person.Office".to_string()),
        format: None,
        prompt: None,
        default: None,
        multi: None,
    });
    ir.fields.push(Field {
        path: "?Title".to_string(),
        kind: v2::FieldType::String,
        label: None,
        description: None,
        source_id: None,
        model_path: None,
        format: None,
        prompt: Some("Title".to_string()),
        default: Some(json!("Q3")),
        multi: None,
    });
    let mut rows = Node::repeat(
        "rows",
        vec![
            Node::field("office")
                .unwrap()
                .with_data_field("employees.Person.Office"),
        ],
    )
    .unwrap();
    rows.repeat = Some(RepeatSpec {
        collection_path: "Employees".to_string(),
        alias: "employees".to_string(),
        groups: Vec::new(),
        filter: None,
    });
    let title = Node::field("title").unwrap().with_data_field("?Title");
    ir.document.children = Some(vec![title, rows]);
    ir.validate().expect("the fixture validates");

    let hbs = templates(&ir, "handlebars");
    assert!(hbs.contains("{{employees.Person.Office}}"), "{hbs}");
    assert!(hbs.contains("{{?Title}}"), "{hbs}");
    let cs = templates(&ir, "razor");
    assert!(cs.contains("employees.Person.Office"), "{cs}");
    assert!(cs.contains("Model.Title"), "{cs}");
    let liquid = templates(&ir, "liquid");
    assert!(liquid.contains("employees.Person.Office"), "{liquid}");
    assert!(liquid.contains("?Title"), "{liquid}");
    let vue = templates(&ir, "vue");
    assert!(vue.contains("employees.Person.Office"), "{vue}");
    assert!(vue.contains("?Title"), "{vue}");
}

#[test]
fn sample_data_uses_declared_model_root_case_for_root_fields() {
    // Crystal Reports binds page/report-scope fields to the declared model root
    // (`sp_NoloVeicolo_Dettaglio.Targa`) while `fields[]` keeps the loop-alias
    // form. The exported sample data must match the canonical template binding.
    let mut ir = flow_v2();
    let mut field = field_def(
        "sp_noloveicolo_dettaglio.Targa",
        v2::FieldType::String,
        None,
    );
    field.source_id = Some("sp_NoloVeicolo_Dettaglio".to_string());
    field.model_path = Some("sp_NoloVeicolo_Dettaglio.Targa".to_string());
    ir.fields = vec![field];
    ir.document.children = Some(vec![
        Node::field("targa")
            .unwrap()
            .with_data_field("sp_NoloVeicolo_Dettaglio.Targa"),
    ]);
    let document =
        rpt_export_core::ExportDocument::from_v2(&ir, &std::collections::BTreeMap::new());
    let sample: serde_json::Value = serde_json::from_str(
        &rpt_export_core::sample_data::sample_data_json_for(&document),
    )
    .unwrap();
    assert_eq!(sample["sp_NoloVeicolo_Dettaglio"]["Targa"], "Sample");
    assert!(sample.get("sp_noloveicolo_dettaglio").is_none(), "{sample}");
}
