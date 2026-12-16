//! DM2 — the six model formats parse their fixtures into a valid `DataModel`
//! and malformed inputs fail with a stable code and the source path.

use rpt_core::v2::{DataModel, ModelKind, ModelNode, ProjectIr};
use rpt_model_core::{ModelError, ModelFormat, parse_model};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/../../samples/models/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|err| panic!("reading {path}: {err}"))
}

fn parse(name: &str, format: ModelFormat) -> DataModel {
    parse_model(format, &fixture(name))
        .unwrap_or_else(|err| panic!("{name} ({format}) should parse: {err}"))
}

fn child<'a>(node: &'a ModelNode, name: &str) -> &'a ModelNode {
    node.children
        .as_ref()
        .expect("object children")
        .iter()
        .find(|child| child.name == name)
        .unwrap_or_else(|| panic!("missing child {name} of {}", node.name))
}

/// Runs the model through the v2 validator (invariant 26) inside a document.
fn validation_codes(model: &DataModel) -> Vec<String> {
    let value = serde_json::json!({
        "$schema": rpt_core::v2::SCHEMA_URL,
        "schemaVersion": "2",
        "layout": "flow",
        "meta": { "name": "Model" },
        "pageSetup": {
            "size": "A4",
            "margins": { "top": 10, "right": 10, "bottom": 10, "left": 10 }
        },
        "dataSources": [{ "id": "orders", "kind": "json", "model": model }],
        "fields": [],
        "document": { "id": "root", "kind": "section" },
        "totals": [],
        "losses": [],
        "decisions": []
    });
    let ir: ProjectIr = serde_json::from_value(value).expect("v2 document shape");
    ir.validate_report()
        .errors
        .iter()
        .map(|finding| {
            format!(
                "{} {}",
                finding.code,
                finding.path.clone().unwrap_or_default()
            )
        })
        .collect()
}

fn error_code(name: &str, format: ModelFormat) -> ModelError {
    parse_model(format, &fixture(name)).expect_err("input must be rejected")
}

#[test]
fn json_schema_fixture_parses_and_validates() {
    let model = parse("orders.schema.json", ModelFormat::JsonSchema);
    assert_eq!(model.version, 1);
    assert_eq!(model.root.name, "data");
    assert_eq!(model.root.kind, ModelKind::Object);
    assert_eq!(model.root.label.as_deref(), Some("Orders"));
    assert_eq!(child(&model.root, "id").kind, ModelKind::Number);
    assert_eq!(child(&model.root, "id").nullable, None);
    assert_eq!(child(&model.root, "created").kind, ModelKind::Date);
    assert_eq!(child(&model.root, "created").nullable, Some(true));
    assert_eq!(child(&model.root, "paid").kind, ModelKind::Boolean);
    assert_eq!(child(&model.root, "note").label.as_deref(), Some("Note"));
    let customer = child(&model.root, "customer");
    assert_eq!(customer.kind, ModelKind::Object);
    assert_eq!(
        child(customer, "name").label.as_deref(),
        Some("Customer name")
    );
    let lines = child(&model.root, "lines");
    assert_eq!(lines.kind, ModelKind::Array);
    let line = lines.item.as_deref().expect("line item");
    assert_eq!(line.kind, ModelKind::Object);
    assert_eq!(child(line, "sku").nullable, None);
    assert_eq!(child(line, "qty").nullable, Some(true));
    assert!(
        validation_codes(&model).is_empty(),
        "{:?}",
        validation_codes(&model)
    );
}

#[test]
fn json_sample_fixture_parses_and_validates() {
    let model = parse("orders.sample.json", ModelFormat::JsonSample);
    assert_eq!(model.root.name, "data");
    assert_eq!(model.root.kind, ModelKind::Array);
    let row = model.root.item.as_deref().expect("row");
    assert_eq!(child(row, "id").kind, ModelKind::Number);
    assert_eq!(child(row, "created").kind, ModelKind::Date);
    assert_eq!(child(row, "created").nullable, Some(true));
    assert_eq!(child(row, "paid").kind, ModelKind::Boolean);
    assert_eq!(child(row, "paid").nullable, Some(true));
    assert_eq!(child(row, "customer").kind, ModelKind::Object);
    assert_eq!(child(child(row, "customer"), "email").nullable, Some(true));
    let lines = child(row, "lines");
    assert_eq!(lines.kind, ModelKind::Array);
    let line = lines.item.as_deref().expect("line item");
    assert_eq!(line.kind, ModelKind::Object);
    assert_eq!(child(line, "qty").kind, ModelKind::Number);
    assert!(
        validation_codes(&model).is_empty(),
        "{:?}",
        validation_codes(&model)
    );
}

#[test]
fn xsd_fixture_parses_and_validates() {
    let model = parse("order.xsd", ModelFormat::Xsd);
    assert_eq!(model.root.name, "order");
    assert_eq!(child(&model.root, "@currency").kind, ModelKind::String);
    assert_eq!(child(&model.root, "@currency").nullable, None);
    assert_eq!(child(&model.root, "id").kind, ModelKind::Number);
    assert_eq!(child(&model.root, "created").kind, ModelKind::Date);
    assert_eq!(child(&model.root, "paid").nullable, Some(true));
    assert_eq!(child(&model.root, "customer").kind, ModelKind::Object);
    let line = child(&model.root, "line");
    assert_eq!(line.kind, ModelKind::Array);
    let item = line.item.as_deref().expect("line item");
    assert_eq!(item.name, "line");
    assert_eq!(child(item, "qty").kind, ModelKind::Number);
    assert_eq!(child(item, "@discount").nullable, Some(true));
    assert!(
        validation_codes(&model).is_empty(),
        "{:?}",
        validation_codes(&model)
    );
}

#[test]
fn typed_dataset_choice_and_identity_constraints_lower_to_table_arrays() {
    let model = parse("report.dataset.xsd", ModelFormat::Xsd);
    assert_eq!(model.root.name, "ReportDataSet");
    assert_eq!(model.root.kind, ModelKind::Object);
    let appointments = child(&model.root, "appointments");
    assert_eq!(appointments.kind, ModelKind::Array);
    let row = appointments.item.as_deref().expect("appointment row");
    assert_eq!(row.name, "appointments");
    assert_eq!(child(row, "id").kind, ModelKind::Number);
    assert_eq!(child(row, "id").nullable, Some(true));
    assert_eq!(child(row, "starts").kind, ModelKind::Date);
    assert_eq!(child(row, "customer").kind, ModelKind::String);
    let customers = child(&model.root, "customers");
    assert_eq!(customers.kind, ModelKind::Array);
    let customer = customers.item.as_deref().expect("customer row");
    assert_eq!(child(customer, "active").kind, ModelKind::Boolean);
    assert!(
        validation_codes(&model).is_empty(),
        "{:?}",
        validation_codes(&model)
    );
}

#[test]
fn a_single_choice_between_shapes_stays_rejected() {
    let error = parse_model(
        ModelFormat::Xsd,
        br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="o"><xs:complexType><xs:choice><xs:element name="a" type="xs:string"/><xs:element name="b" type="xs:string"/></xs:choice></xs:complexType></xs:element></xs:schema>"#,
    )
    .expect_err("a non-repeated choice has no single shape");
    assert_eq!(error.code, "xsd.choice");
}

#[test]
fn xml_sample_fixture_parses_and_validates() {
    let model = parse("order.xml", ModelFormat::XmlSample);
    assert_eq!(model.root.name, "order");
    assert_eq!(child(&model.root, "@currency").kind, ModelKind::String);
    assert_eq!(child(&model.root, "id").kind, ModelKind::Number);
    assert_eq!(child(&model.root, "created").kind, ModelKind::Date);
    let lines = child(&model.root, "lines");
    let line = child(lines, "line");
    assert_eq!(line.kind, ModelKind::Array);
    let item = line.item.as_deref().expect("line item");
    assert_eq!(child(item, "@discount").nullable, Some(true));
    assert_eq!(child(item, "qty").kind, ModelKind::Number);
    assert!(
        validation_codes(&model).is_empty(),
        "{:?}",
        validation_codes(&model)
    );
}

#[test]
fn csv_fixture_parses_and_validates() {
    let model = parse("orders.csv", ModelFormat::Csv);
    assert_eq!(model.root.name, "data");
    assert_eq!(model.root.kind, ModelKind::Array);
    let row = model.root.item.as_deref().expect("row");
    assert_eq!(row.name, "row");
    assert_eq!(child(row, "id").kind, ModelKind::Number);
    assert_eq!(child(row, "created").kind, ModelKind::Date);
    assert_eq!(child(row, "paid").kind, ModelKind::Boolean);
    assert_eq!(child(row, "amount").kind, ModelKind::Number);
    assert_eq!(child(row, "note").kind, ModelKind::String);
    assert_eq!(child(row, "note").nullable, Some(true));
    assert!(
        validation_codes(&model).is_empty(),
        "{:?}",
        validation_codes(&model)
    );
}

#[test]
fn dataset_fixture_parses_and_validates() {
    let model = parse("orders.dataset.json", ModelFormat::Dataset);
    assert_eq!(model.root.name, "data");
    assert_eq!(model.root.label.as_deref(), Some("Orders"));
    let orders = child(&model.root, "orders");
    assert_eq!(orders.kind, ModelKind::Array);
    let row = orders.item.as_deref().expect("row");
    assert_eq!(row.name, "row");
    assert_eq!(child(row, "created").nullable, Some(true));
    assert_eq!(child(&model.root, "lines").kind, ModelKind::Array);
    assert!(
        validation_codes(&model).is_empty(),
        "{:?}",
        validation_codes(&model)
    );
}

#[test]
fn every_format_fails_loudly_on_its_own_constructs() {
    let cases: [(&str, &[u8], ModelFormat, &str, &str); 6] = [
        (
            "json schema",
            br#"{"type":"object","properties":{"x":{"patternProperties":{}}}}"#,
            ModelFormat::JsonSchema,
            "jsonSchema.unsupportedKeyword",
            "/properties/x/patternProperties",
        ),
        (
            "json sample",
            br#"{"order.id":1}"#,
            ModelFormat::JsonSample,
            "jsonSample.name",
            "/order.id",
        ),
        (
            "xsd",
            br#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="o"><xs:complexType><xs:sequence><xs:any/></xs:sequence></xs:complexType></xs:element></xs:schema>"#,
            ModelFormat::Xsd,
            "xsd.any",
            "/schema/element[@name='o']/complexType/sequence/any",
        ),
        (
            "xml",
            b"<order>text<id>1</id></order>",
            ModelFormat::XmlSample,
            "xml.mixedContent",
            "/order",
        ),
        (
            "csv",
            b"a,b\n1,2,3\n",
            ModelFormat::Csv,
            "csv.rowWidth",
            "/line/2",
        ),
        (
            "dataset",
            br#"{"tables":[{"name":"t","columns":[{"name":"c","type":"object"}]}]}"#,
            ModelFormat::Dataset,
            "dataset.columnType",
            "/tables/0/columns/0/type",
        ),
    ];
    for (label, bytes, format, code, path) in cases {
        let error = parse_model(format, bytes).expect_err(label);
        assert_eq!(error.code, code, "{label}: {error}");
        assert_eq!(error.path, path, "{label}: {error}");
    }
}

#[test]
fn a_utf8_bom_is_stripped_and_empty_input_is_rejected() {
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend_from_slice(b"a\n1\n");
    let model = parse_model(ModelFormat::Csv, &bytes).expect("BOM-prefixed table");
    assert_eq!(model.root.kind, ModelKind::Array);

    let empty = parse_model(ModelFormat::JsonSample, b" \r\n").expect_err("empty");
    assert_eq!(empty.code, "input.empty");
}

#[test]
fn unknown_constructs_keep_the_error_contract() {
    let error = error_code("orders.csv", ModelFormat::JsonSchema);
    assert_eq!(error.code, "json.syntax");
    assert_eq!(error.path, "");
    assert!(error.to_string().contains("json.syntax at /"));
}

/// PR11 regression (mutation fuzz): the XML parser recurses once per element,
/// so a deeply nested source used to overflow the stack. The pre-parse guard
/// rejects it with `xml.depth`; the documented 32-level model depth stays
/// reachable.
#[test]
fn deeply_nested_xml_is_rejected_before_the_parser_runs() {
    let deep = format!("{}x{}", "<n>".repeat(300), "</n>".repeat(300));
    for format in [ModelFormat::XmlSample, ModelFormat::Xsd] {
        let error = parse_model(format, deep.as_bytes()).expect_err("too deep");
        assert_eq!(error.code, "xml.depth", "{format}: {error}");
    }
    let shallow = format!("{}x{}", "<n>".repeat(32), "</n>".repeat(32));
    parse_model(ModelFormat::XmlSample, shallow.as_bytes()).expect("32 levels parse");
}
