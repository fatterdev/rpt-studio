//! Regression tests for case-sensitive exporter bindings across all four
//! exporters: model declarations and sample data follow the exact template
//! paths (Crystal model-root vs legacy authored paths, RDL flat paths),
//! repeat alias scope, non-bindable formula fields, UTF-8-safe sample data,
//! and exact v2 format lookup.

use std::collections::BTreeMap;

use rpt_core::v2::{
    self, DataModel, DataSource, Field, FieldFormat, FieldType, FormatKind, Meta, ModelKind,
    ModelNode, Node, PageSetup, ProjectIr, RepeatSpec,
};
use rpt_core::{Layout, Margins, Mm, NodeKind, PageSize, PresetSize};
use rpt_export_core::{ExportOptions, export_v2, sample_data};

fn page_setup() -> PageSetup {
    PageSetup {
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
    }
}

fn field(
    path: &str,
    kind: FieldType,
    source_id: Option<&str>,
    model_path: Option<&str>,
    format: Option<FieldFormat>,
) -> Field {
    Field {
        path: path.to_string(),
        kind,
        label: None,
        description: None,
        source_id: source_id.map(str::to_string),
        model_path: model_path.map(str::to_string),
        format,
        prompt: None,
        default: None,
        multi: None,
    }
}

fn ir(fields: Vec<Field>, children: Vec<Node>) -> ProjectIr {
    ir_with_sources(Vec::new(), fields, children)
}

fn ir_with_sources(
    data_sources: Vec<DataSource>,
    fields: Vec<Field>,
    children: Vec<Node>,
) -> ProjectIr {
    ProjectIr {
        schema: None,
        schema_version: v2::SCHEMA_VERSION.to_string(),
        layout: Layout::Flow,
        meta: Meta {
            name: "Canonical bindings".to_string(),
            description: None,
            version: None,
            author: None,
            importer: None,
        },
        page_setup: page_setup(),
        data_sources,
        fields,
        document: Node::section("root", children).unwrap(),
        totals: Vec::new(),
        variables: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
    }
}

fn model_leaf(name: &str, kind: ModelKind) -> ModelNode {
    ModelNode {
        name: name.to_string(),
        kind,
        label: None,
        description: None,
        nullable: None,
        source_path: None,
        children: None,
        item: None,
    }
}

fn array_source(id: &str, columns: &[(&str, ModelKind)]) -> DataSource {
    let item = ModelNode {
        name: "row".to_string(),
        kind: ModelKind::Object,
        label: None,
        description: None,
        nullable: None,
        source_path: None,
        children: Some(
            columns
                .iter()
                .map(|(name, kind)| model_leaf(name, *kind))
                .collect(),
        ),
        item: None,
    };
    DataSource {
        id: id.to_string(),
        kind: "sql".to_string(),
        description: None,
        query: None,
        model_ref: None,
        model: Some(DataModel {
            version: v2::MODEL_VERSION,
            root: ModelNode {
                name: id.to_string(),
                kind: ModelKind::Array,
                label: None,
                description: None,
                nullable: None,
                source_path: None,
                children: None,
                item: Some(Box::new(item)),
            },
        }),
    }
}

fn files(ir: &ProjectIr, target: &str) -> Vec<(String, String)> {
    let result = export_v2(ir, &BTreeMap::new(), target, &ExportOptions::default())
        .unwrap_or_else(|err| panic!("{target}: {err}"));
    assert!(result.ok, "{target}: export failed: {:?}", result.errors);
    result
        .files()
        .iter()
        .map(|file| (file.path.clone(), file.content.clone()))
        .collect()
}

fn file<'a>(files: &'a [(String, String)], name: &str) -> &'a str {
    &files
        .iter()
        .find(|(path, _)| path == name)
        .unwrap_or_else(|| panic!("missing {name}"))
        .1
}

fn sample(ir: &ProjectIr) -> serde_json::Value {
    let document = rpt_export_core::ExportDocument::from_v2(ir, &BTreeMap::new());
    let map = sample_data::sample_data_for(&document);
    serde_json::Value::Object(map)
}

fn crystal_field(path: &str, model_path: &str, kind: FieldType) -> Field {
    field(
        path,
        kind,
        Some(
            model_path
                .split_once('.')
                .map_or(model_path, |(head, _)| head),
        ),
        Some(model_path),
        None,
    )
}

fn repeat_node(id: &str, collection: &str, alias: &str, child: Node) -> Node {
    Node::repeat(id, vec![child])
        .unwrap()
        .with_repeat(RepeatSpec {
            collection_path: collection.to_string(),
            alias: alias.to_string(),
            groups: Vec::new(),
            filter: None,
        })
}

fn crystal_ir(root_binding: &str) -> ProjectIr {
    let fields = vec![
        crystal_field(
            "sp_noloveicolo_dettaglio.targa",
            "sp_NoloVeicolo_Dettaglio.targa",
            FieldType::String,
        ),
        // Crystal formula catalog entries: non-bindable, must not become
        // invalid model identifiers or sample-data keys.
        field("@Indirizzo Azienda", FieldType::String, None, None, None),
        field("@1", FieldType::Number, None, None, None),
        // Repeat-scoped field: keeps the loop alias form.
        crystal_field("item.sku", "Items.sku", FieldType::String),
    ];
    let root_field = Node::field("targa").unwrap().with_data_field(root_binding);
    let repeat = repeat_node(
        "rows",
        "Items",
        "item",
        Node::field("sku").unwrap().with_data_field("item.sku"),
    );
    ir_with_sources(
        vec![
            array_source("sp_NoloVeicolo_Dettaglio", &[("targa", ModelKind::String)]),
            array_source("Items", &[("sku", ModelKind::String)]),
        ],
        fields,
        vec![root_field, repeat],
    )
}

#[test]
fn fresh_crystal_ir_aligns_templates_models_and_sample_data() {
    let ir = crystal_ir("sp_NoloVeicolo_Dettaglio.targa");

    let hbs = files(&ir, "handlebars");
    let hbs_template = file(&hbs, "report.hbs");
    assert!(
        hbs_template.contains("{{sp_NoloVeicolo_Dettaglio.targa}}"),
        "{hbs_template}"
    );
    assert!(
        !hbs_template.contains("sp_noloveicolo_dettaglio.targa"),
        "{hbs_template}"
    );
    assert!(hbs_template.contains("{{item.sku}}"), "{hbs_template}");

    let liquid = files(&ir, "liquid");
    let liquid_template = file(&liquid, "report.liquid");
    assert!(
        liquid_template.contains("{{sp_NoloVeicolo_Dettaglio.targa}}"),
        "{liquid_template}"
    );
    assert!(
        liquid_template.contains("{{item.sku}}"),
        "{liquid_template}"
    );

    let razor = files(&ir, "razor");
    let cshtml = file(&razor, "Report.cshtml");
    assert!(
        cshtml.contains("@Model.SpNoloVeicoloDettaglio.Targa"),
        "{cshtml}"
    );
    assert!(cshtml.contains("@item.Sku"), "{cshtml}");
    let model = file(&razor, "ReportModel.cs");
    assert!(
        model.contains("public SpNoloVeicoloDettaglio SpNoloVeicoloDettaglio"),
        "{model}"
    );
    assert!(
        model.contains("public class SpNoloVeicoloDettaglio"),
        "{model}"
    );
    assert!(model.contains("public string Targa"), "{model}");
    assert!(model.contains("public class Item"), "{model}");
    assert!(model.contains("public string Sku"), "{model}");

    let vue = files(&ir, "vue");
    let sfc = file(&vue, "Report.vue");
    assert!(
        sfc.contains("{{model.sp_NoloVeicolo_Dettaglio.targa}}"),
        "{sfc}"
    );
    assert!(sfc.contains("{{item.sku}}"), "{sfc}");
    assert!(
        sfc.contains("sp_NoloVeicolo_Dettaglio: SpNoloVeicoloDettaglio;"),
        "{sfc}"
    );
    assert!(sfc.contains("interface SpNoloVeicoloDettaglio {"), "{sfc}");
    assert!(sfc.contains("  targa: string;"), "{sfc}");

    let data = sample(&ir);
    assert_eq!(data["sp_NoloVeicolo_Dettaglio"]["targa"], "Sample");
    assert!(data.get("sp_noloveicolo_dettaglio").is_none(), "{data}");
    assert_eq!(data["Items"][0]["sku"], "Sample");
    assert_eq!(data["Items"][1]["sku"], "Sample 2");
}

#[test]
fn legacy_crystal_authored_bindings_stay_exact_and_align_with_model_and_sample_data() {
    let ir = crystal_ir("sp_noloveicolo_dettaglio.targa");

    for target in ["handlebars", "liquid"] {
        let out = files(&ir, target);
        let template = &out[0].1;
        assert!(
            template.contains("{{sp_noloveicolo_dettaglio.targa}}"),
            "{target}: authored binding must stay verbatim\n{template}"
        );
        assert!(
            !template.contains("{{sp_NoloVeicolo_Dettaglio.targa}}"),
            "{target}: exporter must not case-canonicalize bindings\n{template}"
        );
        assert!(template.contains("{{item.sku}}"), "{target}: {template}");
    }

    let razor = files(&ir, "razor");
    let cshtml = file(&razor, "Report.cshtml");
    assert!(
        cshtml.contains("@Model.SpNoloveicoloDettaglio.Targa"),
        "{cshtml}"
    );
    let model = file(&razor, "ReportModel.cs");
    assert!(
        model.contains("public SpNoloveicoloDettaglio SpNoloveicoloDettaglio"),
        "{model}"
    );
    assert!(
        model.contains("public class SpNoloveicoloDettaglio"),
        "{model}"
    );
    assert!(!model.contains("SpNoloVeicoloDettaglio"), "{model}");

    let vue = files(&ir, "vue");
    let sfc = file(&vue, "Report.vue");
    assert!(
        sfc.contains("{{model.sp_noloveicolo_dettaglio.targa}}"),
        "{sfc}"
    );
    assert!(
        sfc.contains("sp_noloveicolo_dettaglio: SpNoloveicoloDettaglio;"),
        "{sfc}"
    );
    assert!(!sfc.contains("sp_NoloVeicolo_Dettaglio"), "{sfc}");

    let data = sample(&ir);
    assert_eq!(data["sp_noloveicolo_dettaglio"]["targa"], "Sample");
    assert!(data.get("sp_NoloVeicolo_Dettaglio").is_none(), "{data}");
    assert_eq!(data["Items"][0]["sku"], "Sample");
    assert_eq!(data["Items"][1]["sku"], "Sample 2");
}

#[test]
fn formula_fields_do_not_produce_invalid_model_identifiers() {
    let ir = crystal_ir("sp_NoloVeicolo_Dettaglio.targa");
    let razor = files(&ir, "razor");
    let model = file(&razor, "ReportModel.cs");
    assert!(
        !model.contains('@'),
        "formula path leaked into model\n{model}"
    );
    assert!(
        !model.contains("public decimal 1"),
        "invalid numeric identifier\n{model}"
    );
    assert!(!model.contains("public class Dif"), "{model}");

    let vue = files(&ir, "vue");
    let sfc = file(&vue, "Report.vue");
    assert!(
        !sfc.contains("@Indirizzo Azienda"),
        "formula path leaked into interface\n{sfc}"
    );
    assert!(
        !sfc.contains("@1"),
        "formula path leaked into interface\n{sfc}"
    );

    let data = sample(&ir);
    assert!(
        !data
            .as_object()
            .unwrap()
            .keys()
            .any(|key| key.starts_with('@')),
        "{data}"
    );
}

#[test]
fn sample_data_handles_non_ascii_field_paths_with_repeats() {
    // `éàü` is 6 UTF-8 bytes: slicing at the repeat-prefix length (5) would
    // split a code point; the split-on-dot path must not panic.
    let fields = vec![
        field("éàü.Significato", FieldType::String, None, None, None),
        field("item.sku", FieldType::String, None, None, None),
    ];
    let repeat = repeat_node(
        "rows",
        "Items",
        "item",
        Node::field("sku").unwrap().with_data_field("item.sku"),
    );
    let ir = ir(fields, vec![repeat]);
    let data = sample(&ir);
    assert_eq!(data["éàü"]["Significato"], "Sample");
    assert_eq!(data["Items"][0]["sku"], "Sample");
}

#[test]
fn rdl_flat_path_template_model_and_sample_data_align() {
    let fields = vec![field(
        "Name",
        FieldType::String,
        Some("DataSet"),
        Some("DataSet.Name"),
        None,
    )];
    let node = Node::field("name").unwrap().with_data_field("Name");
    let ir = ir_with_sources(
        vec![array_source("DataSet", &[("Name", ModelKind::String)])],
        fields,
        vec![node],
    );

    let hbs = files(&ir, "handlebars");
    let template = file(&hbs, "report.hbs");
    assert!(template.contains("{{Name}}"), "{template}");
    let data = sample(&ir);
    assert_eq!(data["Name"], "Sample");
    assert!(data.get("DataSet").is_none(), "{data}");

    let razor = files(&ir, "razor");
    assert!(file(&razor, "Report.cshtml").contains("@Model.Name"));
    assert!(file(&razor, "ReportModel.cs").contains("public string Name"));
    let vue = files(&ir, "vue");
    let sfc = file(&vue, "Report.vue");
    assert!(sfc.contains("{{model.Name}}"), "{sfc}");
    assert!(sfc.contains("  Name: string;"), "{sfc}");
}

#[test]
fn v2_format_lookup_is_exact_path_or_model_path_only() {
    let format = FieldFormat::new(FormatKind::Number, "#,##0.00");
    // Crystal canonical root binding `Command.Amount` matches the catalog
    // field's exact `modelPath` even though `fields[].path` is lowercase.
    let model_root = ir_with_sources(
        vec![array_source("Command", &[("Amount", ModelKind::Number)])],
        vec![field(
            "command.Amount",
            FieldType::Number,
            Some("Command"),
            Some("Command.Amount"),
            Some(format.clone()),
        )],
        vec![
            Node::field("amountField")
                .unwrap()
                .with_data_field("Command.Amount"),
        ],
    );
    let expected = [
        ("handlebars", "{{rs-format \"amountField\"}}"),
        ("razor", "@Model.Formats[\"amountField\"]"),
        ("liquid", "{{ formats[\"amountField\"] }}"),
        ("vue", "{{ formats[\"amountField\"] }}"),
    ];
    for (target, call) in expected {
        let out = files(&model_root, target);
        let template = &out[0].1;
        assert!(
            template.contains(call),
            "{target}: missing format engine call {call}\n{template}"
        );
        assert!(
            !template.contains("Command.Amount"),
            "{target}: raw binding emitted instead of the format call\n{template}"
        );
    }

    // A case-mismatched binding without an exact path/modelPath match is NOT
    // formatted: exporters are case-sensitive.
    let mismatched = ir(
        vec![field(
            "command.Amount",
            FieldType::Number,
            None,
            None,
            Some(format),
        )],
        vec![
            Node::field("amountField")
                .unwrap()
                .with_data_field("Command.Amount"),
        ],
    );
    for target in ["handlebars", "razor", "liquid", "vue"] {
        let out = files(&mismatched, target);
        let template = &out[0].1;
        assert!(
            !template.contains("rs-format")
                && !template.contains("Model.Formats")
                && !template.contains("formats["),
            "{target}: case mismatch must not match a format\n{template}"
        );
        assert!(
            template.contains("Command.Amount"),
            "{target}: raw binding expected when format is unmatched\n{template}"
        );
    }
    // Sanity: the fixture really is a field node.
    assert!(matches!(
        model_root.document.children.as_ref().unwrap()[0].kind,
        NodeKind::Field
    ));
}

#[test]
fn d022_root_binding_over_repeated_collection_uses_first_row_everywhere() {
    let fields = vec![
        crystal_field(
            "sp_azienda_dettagli.RagioneSociale",
            "sp_Azienda_Dettagli.RagioneSociale",
            FieldType::String,
        ),
        crystal_field(
            "sp_azienda_dettagli.Citta",
            "sp_Azienda_Dettagli.Citta",
            FieldType::String,
        ),
    ];
    let header = Node::section(
        "pageHeader",
        vec![
            Node::field("headerRagione")
                .unwrap()
                .with_data_field("sp_Azienda_Dettagli.RagioneSociale"),
        ],
    )
    .unwrap();
    let repeat = repeat_node(
        "detail",
        "sp_Azienda_Dettagli",
        "sp_azienda_dettagli",
        Node::field("citta")
            .unwrap()
            .with_data_field("sp_azienda_dettagli.Citta"),
    );
    let ir = ir_with_sources(
        vec![array_source(
            "sp_Azienda_Dettagli",
            &[
                ("RagioneSociale", ModelKind::String),
                ("Citta", ModelKind::String),
            ],
        )],
        fields,
        vec![header, repeat],
    );

    let hbs = files(&ir, "handlebars");
    let hbs_template = file(&hbs, "report.hbs");
    assert!(
        hbs_template.contains("{{sp_Azienda_Dettagli.[0].RagioneSociale}}"),
        "{hbs_template}"
    );
    assert!(
        !hbs_template.contains("{{sp_Azienda_Dettagli.RagioneSociale}}"),
        "{hbs_template}"
    );
    assert!(
        hbs_template.contains("{{sp_azienda_dettagli.Citta}}"),
        "repeat-scoped alias binding stays row-relative\n{hbs_template}"
    );

    let liquid = files(&ir, "liquid");
    let liquid_template = file(&liquid, "report.liquid");
    assert!(
        liquid_template.contains("{{sp_Azienda_Dettagli[0].RagioneSociale}}"),
        "{liquid_template}"
    );
    assert!(
        liquid_template.contains("{{sp_azienda_dettagli.Citta}}"),
        "{liquid_template}"
    );

    let razor = files(&ir, "razor");
    let cshtml = file(&razor, "Report.cshtml");
    assert!(
        cshtml.contains("@Model.SpAziendaDettagli[0].RagioneSociale"),
        "{cshtml}"
    );
    assert!(cshtml.contains("@sp_azienda_dettagli.Citta"), "{cshtml}");
    let model = file(&razor, "ReportModel.cs");
    assert!(
        model.contains("public List<SpAziendaDettagli> SpAziendaDettagli"),
        "{model}"
    );
    assert!(model.contains("public string RagioneSociale"), "{model}");
    assert!(model.contains("public string Citta"), "{model}");
    assert!(
        !model.contains("public string SpAziendaDettagli"),
        "{model}"
    );

    let vue = files(&ir, "vue");
    let sfc = file(&vue, "Report.vue");
    assert!(
        sfc.contains("{{model.sp_Azienda_Dettagli[0].RagioneSociale}}"),
        "{sfc}"
    );
    assert!(sfc.contains("{{sp_azienda_dettagli.Citta}}"), "{sfc}");
    assert!(
        sfc.contains("sp_Azienda_Dettagli: SpAziendaDettagli[];"),
        "{sfc}"
    );
    assert!(sfc.contains("RagioneSociale: string;"), "{sfc}");
    assert!(sfc.contains("Citta: string;"), "{sfc}");

    let data = sample(&ir);
    let rows = data["sp_Azienda_Dettagli"]
        .as_array()
        .expect("repeat collection array");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["RagioneSociale"], "Sample");
    assert_eq!(rows[0]["Citta"], "Sample");
    assert_eq!(rows[1]["RagioneSociale"], "Sample 2");
}

#[test]
fn d022_legacy_alias_root_binding_gets_first_row_and_alias_array() {
    let fields = vec![
        crystal_field(
            "sp_azienda_dettagli.RagioneSociale",
            "sp_Azienda_Dettagli.RagioneSociale",
            FieldType::String,
        ),
        crystal_field(
            "sp_azienda_dettagli.Citta",
            "sp_Azienda_Dettagli.Citta",
            FieldType::String,
        ),
    ];
    let header = Node::section(
        "pageHeader",
        vec![
            Node::field("headerRagione")
                .unwrap()
                .with_data_field("sp_azienda_dettagli.RagioneSociale"),
        ],
    )
    .unwrap();
    let repeat = repeat_node(
        "detail",
        "sp_Azienda_Dettagli",
        "sp_azienda_dettagli",
        Node::field("citta")
            .unwrap()
            .with_data_field("sp_azienda_dettagli.Citta"),
    );
    let ir = ir_with_sources(
        vec![array_source(
            "sp_Azienda_Dettagli",
            &[
                ("RagioneSociale", ModelKind::String),
                ("Citta", ModelKind::String),
            ],
        )],
        fields,
        vec![header, repeat],
    );

    let hbs = files(&ir, "handlebars");
    assert!(
        file(&hbs, "report.hbs").contains("{{sp_azienda_dettagli.[0].RagioneSociale}}"),
        "{}",
        file(&hbs, "report.hbs")
    );
    let liquid = files(&ir, "liquid");
    assert!(
        file(&liquid, "report.liquid").contains("{{sp_azienda_dettagli[0].RagioneSociale}}"),
        "{}",
        file(&liquid, "report.liquid")
    );
    let razor = files(&ir, "razor");
    assert!(
        file(&razor, "Report.cshtml").contains("@Model.SpAziendaDettagli[0].RagioneSociale"),
        "{}",
        file(&razor, "Report.cshtml")
    );
    let vue = files(&ir, "vue");
    let sfc = file(&vue, "Report.vue");
    assert!(
        sfc.contains("{{model.sp_azienda_dettagli[0].RagioneSociale}}"),
        "{sfc}"
    );
    assert!(
        sfc.contains("sp_azienda_dettagli: SpAziendaDettagli[];"),
        "{sfc}"
    );
    assert!(
        sfc.contains("sp_Azienda_Dettagli: SpAziendaDettagli[];"),
        "{sfc}"
    );

    let data = sample(&ir);
    assert_eq!(data["sp_azienda_dettagli"][0]["RagioneSociale"], "Sample");
    assert_eq!(data["sp_Azienda_Dettagli"][0]["RagioneSociale"], "Sample");
}

#[test]
fn v2_format_lookup_falls_back_to_first_segment_stripped_path() {
    let format = FieldFormat::new(FormatKind::Number, "#,##0.00");
    let ir = ir(
        vec![field("qty", FieldType::Number, None, None, Some(format))],
        vec![
            Node::field("qtyField")
                .unwrap()
                .with_data_field("orders.qty"),
        ],
    );
    let expected = [
        ("handlebars", "{{rs-format \"qtyField\"}}"),
        ("razor", "@Model.Formats[\"qtyField\"]"),
        ("liquid", "{{ formats[\"qtyField\"] }}"),
        ("vue", "{{ formats[\"qtyField\"] }}"),
    ];
    for (target, call) in expected {
        let out = files(&ir, target);
        let template = &out[0].1;
        assert!(
            template.contains(call),
            "{target}: missing format engine call {call}\n{template}"
        );
        assert!(
            !template.contains("orders.qty"),
            "{target}: raw binding emitted instead of the format call\n{template}"
        );
    }
}

#[test]
fn v1_format_lookup_falls_back_to_first_segment_stripped_path() {
    use rpt_core::{
        Binding, CustomSize, Field as V1Field, FieldFormat as V1FieldFormat,
        FieldType as V1FieldType, FormatKind as V1FormatKind, Layout as V1Layout,
        Margins as V1Margins, Meta as V1Meta, Mm as V1Mm, Node as V1Node, NodeId,
        PageSetup as V1PageSetup, PageSize as V1PageSize, ProjectIr as V1ProjectIr,
    };
    let ir = V1ProjectIr {
        schema_version: rpt_core::IR_SCHEMA_VERSION_FLOW.to_string(),
        meta: V1Meta {
            importer: None,
            name: "v1 format fallback".to_string(),
            description: None,
        },
        page_setup: V1PageSetup {
            size: V1PageSize::Custom(CustomSize {
                width: V1Mm::from_i64(210).unwrap(),
                height: V1Mm::from_i64(297).unwrap(),
            }),
            margins: V1Margins {
                top: V1Mm::from_i64(10).unwrap(),
                right: V1Mm::from_i64(10).unwrap(),
                bottom: V1Mm::from_i64(10).unwrap(),
                left: V1Mm::from_i64(10).unwrap(),
            },
            columns: None,
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
        },
        layout: V1Layout::Flow,
        fields: vec![V1Field {
            path: "qty".to_string(),
            kind: V1FieldType::Number,
            label: None,
            format: Some(V1FieldFormat::new(V1FormatKind::Number, "#,##0.00")),
            prompt: None,
            default: None,
            multi: None,
        }],
        document: V1Node::section("root", vec![V1Node::field("qtyField").unwrap()]).unwrap(),
        bindings: vec![Binding {
            node_id: NodeId::new("qtyField").unwrap(),
            field_path: "orders.qty".to_string(),
            expr: None,
        }],
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        losses: Vec::new(),
        decisions: Vec::new(),
        totals: Vec::new(),
        assets: Vec::new(),
    };
    ir.validate().expect("v1 format fixture validates");
    let expected = [
        ("handlebars", "{{rs-format \"qtyField\"}}"),
        ("razor", "@Model.Formats[\"qtyField\"]"),
        ("liquid", "{{ formats[\"qtyField\"] }}"),
        ("vue", "{{ formats[\"qtyField\"] }}"),
    ];
    for (target, call) in expected {
        let result = rpt_export_core::export(&ir, target, &ExportOptions::default())
            .unwrap_or_else(|err| panic!("{target}: {err}"));
        assert!(result.ok, "{target}: {:?}", result.errors);
        let template = result
            .files()
            .iter()
            .find(|file| {
                file.path.ends_with(".hbs")
                    || file.path.ends_with(".cshtml")
                    || file.path.ends_with(".liquid")
                    || file.path.ends_with(".vue")
            })
            .expect("template file")
            .content
            .clone();
        assert!(
            template.contains(call),
            "{target}: missing format engine call {call}\n{template}"
        );
        assert!(
            !template.contains("orders.qty"),
            "{target}: raw binding emitted instead of the format call\n{template}"
        );
    }
}
