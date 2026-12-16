mod common;

// Executable spec for the .rpts producer contract (docs/FORMAT.md):
// every import scenario must emit an IR that passes rpt-core's normative
// validate() — no "IR validation" decode notes are acceptable.
use rpt_core::NodeKind;
use rpt_import_core::{CrystalImportOptions, import_crystal};

fn opts() -> CrystalImportOptions {
    CrystalImportOptions {
        source_name: "spec.rpt".to_string(),
        decode_notes: Vec::new(),
    }
}

fn assert_conformant(out: &rpt_import_core::ImportedProject) {
    // D018 / CE4: the produced document must validate; a validation failure
    // is an `import.validation` error and never reaches a caller.
    common::validate(&out.ir);
}

/// A valid fixture must import (D018 / CE4: malformed sources fail loudly).
fn import(report: &rpt_model::Report) -> rpt_import_core::ImportedProject {
    import_crystal(report, &opts()).expect("the fixture imports")
}

fn db_def(alias: &str, name: &str, vt: rpt_model::FieldValueType) -> rpt_model::FieldDef {
    rpt_model::FieldDef {
        name: name.to_string(),
        value_type: vt,
        kind: rpt_model::FieldKindData::Database(rpt_model::DbField {
            table_alias: alias.to_string(),
            unique_id: String::new(),
        }),
        ..rpt_model::FieldDef::default()
    }
}

fn text_object(name: &str, text: &str) -> rpt_model::ReportObject {
    rpt_model::ReportObject {
        name: name.to_string(),
        kind: rpt_model::ReportObjectKind::Text(rpt_model::TextObject {
            paragraphs: vec![rpt_model::Paragraph {
                runs: vec![rpt_model::TextRun {
                    text: text.to_string(),
                    ..rpt_model::TextRun::default()
                }],
                ..rpt_model::Paragraph::default()
            }],
            ..rpt_model::TextObject::default()
        }),
        ..rpt_model::ReportObject::default()
    }
}

fn field_object(name: &str, data_source: &str) -> rpt_model::ReportObject {
    rpt_model::ReportObject {
        name: name.to_string(),
        kind: rpt_model::ReportObjectKind::Field(Box::new(rpt_model::FieldObject {
            data_source: data_source.to_string(),
            ref_kind: rpt_model::FieldRefKind::DatabaseField,
            value_type: rpt_model::FieldValueType::String,
            ..rpt_model::FieldObject::default()
        })),
        ..rpt_model::ReportObject::default()
    }
}

fn area(
    kind: rpt_model::AreaSectionKind,
    name: &str,
    objects: Vec<rpt_model::ReportObject>,
) -> rpt_model::Area {
    rpt_model::Area {
        kind,
        name: name.to_string(),
        sections: vec![rpt_model::Section {
            kind,
            name: name.to_string(),
            objects,
            ..rpt_model::Section::default()
        }],
        ..rpt_model::Area::default()
    }
}

fn report(areas: Vec<rpt_model::Area>) -> rpt_model::Report {
    rpt_model::Report {
        report_definition: rpt_model::ReportDefinition {
            areas,
            ..rpt_model::ReportDefinition::default()
        },
        database: rpt_model::Database {
            tables: vec![rpt_model::Table {
                name: "ORDERS".to_string(),
                alias: "Command".to_string(),
                data_fields: vec![rpt_model::DbFieldDef {
                    name: "name".to_string(),
                    value_type: rpt_model::FieldValueType::String,
                    ..rpt_model::DbFieldDef::default()
                }],
                ..rpt_model::Table::default()
            }],
            ..rpt_model::Database::default()
        },
        data_definition: rpt_model::DataDefinition {
            field_definitions: vec![db_def("Command", "name", rpt_model::FieldValueType::String)],
            ..rpt_model::DataDefinition::default()
        },
        ..rpt_model::Report::default()
    }
}

#[test]
fn flat_document_is_conformant() {
    let r = report(vec![
        area(
            rpt_model::AreaSectionKind::ReportHeader,
            "Report Header",
            vec![text_object("Title1", "Invoice")],
        ),
        area(
            rpt_model::AreaSectionKind::Detail,
            "Details",
            vec![field_object("Field1", "{Command.name}")],
        ),
        area(
            rpt_model::AreaSectionKind::PageFooter,
            "Page Footer",
            vec![text_object("Page1", "Page ")],
        ),
    ]);
    assert_conformant(&import(&r));
}

#[test]
fn mixed_page_band_is_conformant() {
    let r = report(vec![area(
        rpt_model::AreaSectionKind::PageHeader,
        "Page Header",
        vec![
            text_object("Title1", "Hello"),
            rpt_model::ReportObject {
                name: "Picture1".to_string(),
                kind: rpt_model::ReportObjectKind::Picture(rpt_model::PictureObject::default()),
                ..rpt_model::ReportObject::default()
            },
        ],
    )]);
    assert_conformant(&import(&r));
}

#[test]
fn inlined_subreports_are_conformant() {
    let nested = report(vec![
        area(
            rpt_model::AreaSectionKind::ReportHeader,
            "Report Header",
            vec![text_object("Title1", "Nested")],
        ),
        area(
            rpt_model::AreaSectionKind::Detail,
            "Details",
            vec![field_object("Field1", "{Command.name}")],
        ),
    ]);
    let mut r = report(vec![area(
        rpt_model::AreaSectionKind::Detail,
        "Details",
        vec![rpt_model::ReportObject {
            name: "Sub1".to_string(),
            kind: rpt_model::ReportObjectKind::Subreport(rpt_model::SubreportObject {
                subreport_name: "Sub".to_string(),
                ..rpt_model::SubreportObject::default()
            }),
            ..rpt_model::ReportObject::default()
        }],
    )]);
    r.subreports.push(rpt_model::Subreport {
        name: "Sub".to_string(),
        report: Box::new(nested),
        links: vec![],
    });
    let out = import(&r);
    assert_conformant(&out);

    // The inlined section carries the nested layout; its ids are namespaced and the
    // merged bindings still resolve inside the parent tree.
    let detail = out.ir.document.children.as_ref().unwrap()[0].clone();
    assert_eq!(detail.kind, NodeKind::Repeat);
    let section = detail.children.as_ref().unwrap()[0].clone();
    assert_eq!(section.kind, NodeKind::Section);
    let prefixed: Vec<&str> = common::nodes(&out.ir)
        .into_iter()
        .filter(|node| node.data.is_some())
        .map(|node| node.id.as_str())
        .filter(|id| id.starts_with(section.id.as_str()))
        .collect();
    assert!(!prefixed.is_empty(), "inlined bindings must be namespaced");
}

#[test]
fn dangling_subreport_placeholder_is_conformant() {
    let r = report(vec![area(
        rpt_model::AreaSectionKind::Detail,
        "Details",
        vec![rpt_model::ReportObject {
            name: "Sub1".to_string(),
            kind: rpt_model::ReportObjectKind::Subreport(rpt_model::SubreportObject {
                subreport_name: "Missing".to_string(),
                ..rpt_model::SubreportObject::default()
            }),
            ..rpt_model::ReportObject::default()
        }],
    )]);
    assert_conformant(&import(&r));
}

#[test]
fn blank_fixture_is_conformant() {
    // The repo's neutral fixture is itself a conformant .rpts document.
    const FIXTURE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/blank/report.rpts"
    );
    let raw = std::fs::read_to_string(FIXTURE).unwrap();
    let loaded = rpt_core::v2::from_json_str(&raw).expect("the neutral fixture reads");
    common::validate(&loaded.ir);
}

#[test]
fn local_real_report_if_present_is_conformant() {
    // The local-only sample (samples/crystal/report.rpt, gitignored) joins the
    // conformance suite whenever a developer provides it; CI skips when absent.
    const SAMPLE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/crystal/report.rpt"
    );
    if !std::path::Path::new(SAMPLE).exists() {
        return;
    }
    let bytes = std::fs::read(SAMPLE).unwrap();
    let rpt = rpt_reader::Rpt::read(&bytes[..]).expect("sample must decode");
    let out = import_crystal(
        rpt.report(),
        &CrystalImportOptions {
            source_name: "report.rpt".to_string(),
            decode_notes: Vec::new(),
        },
    )
    .expect("the local sample imports");
    assert_conformant(&out);
}
