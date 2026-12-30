mod common;

use rpt_core::v2::FieldType;
use rpt_core::{NodeKind, PageSize, PresetSize};
use rpt_import_core::{CrystalImportOptions, import_crystal};
use rpt_model::{
    Area, AreaFormat, AreaSectionKind, BlobFieldObject, Database, DateFieldFormat, DateOrder,
    DateSystemDefaultType, DayFormat, DayOfWeekEnclosure, DayOfWeekFormat, DayOfWeekPosition,
    DbField, DbFieldDef, FieldDef, FieldKindData, FieldObject, FieldRefKind, FieldValueType,
    FontColor, Group, GroupAreaFormat, GroupCondition, MonthFormat, NegativeFormat,
    NumericFieldFormat, ObjectFormat, Paragraph, Report, ReportDefinition, ReportObject,
    ReportObjectKind, Section, SectionAreaFormatBase, SpecialField, Table, TextObject, TextRun,
    YearFormat,
};

// Ledger assertions (WP2): the import report's string lists are retired for
// crystal; every loss assertion goes through ir.losses by catalogId.
fn losses_of<'a>(
    out: &'a rpt_import_core::ImportedProject,
    catalog_id: &str,
) -> Vec<&'a rpt_core::LossEntry> {
    out.ir
        .losses
        .iter()
        .filter(|e| e.catalog_id == catalog_id)
        .collect()
}

fn opts() -> CrystalImportOptions {
    CrystalImportOptions {
        source_name: "test.rpt".to_string(),
        decode_notes: Vec::new(),
    }
}

/// A valid fixture must import (D018 / CE4: malformed sources fail loudly).
fn import(report: &Report) -> rpt_import_core::ImportedProject {
    import_crystal(report, &opts()).expect("the fixture imports")
}

fn db_def(alias: &str, name: &str, vt: FieldValueType) -> FieldDef {
    FieldDef {
        name: name.to_string(),
        value_type: vt,
        kind: FieldKindData::Database(DbField {
            table_alias: alias.to_string(),
            unique_id: String::new(),
        }),
        ..FieldDef::default()
    }
}

fn formula_def(name: &str, vt: FieldValueType) -> FieldDef {
    FieldDef {
        name: name.to_string(),
        value_type: vt,
        kind: FieldKindData::Formula(rpt_model::FormulaField::default()),
        ..FieldDef::default()
    }
}

fn special_def(name: &str, st: rpt_model::SpecialFieldType) -> FieldDef {
    FieldDef {
        name: name.to_string(),
        value_type: FieldValueType::Unknown,
        kind: FieldKindData::Special(SpecialField { special_type: st }),
        ..FieldDef::default()
    }
}

fn object(name: &str, kind: ReportObjectKind) -> ReportObject {
    ReportObject {
        name: name.to_string(),
        kind,
        format: ObjectFormat::default(),
        ..ReportObject::default()
    }
}

fn field_object(
    name: &str,
    data_source: &str,
    ref_kind: FieldRefKind,
    vt: FieldValueType,
) -> ReportObject {
    object(
        name,
        ReportObjectKind::Field(Box::new(FieldObject {
            data_source: data_source.to_string(),
            ref_kind,
            value_type: vt,
            font_color: FontColor::default(),
            ..FieldObject::default()
        })),
    )
}

fn field_object_with_format(
    name: &str,
    data_source: &str,
    vt: FieldValueType,
    format: Option<rpt_model::FieldFormat>,
) -> ReportObject {
    object(
        name,
        ReportObjectKind::Field(Box::new(FieldObject {
            data_source: data_source.to_string(),
            ref_kind: FieldRefKind::DatabaseField,
            value_type: vt,
            font_color: FontColor::default(),
            format,
            ..FieldObject::default()
        })),
    )
}

fn text_object(name: &str, runs: Vec<TextRun>) -> ReportObject {
    object(
        name,
        ReportObjectKind::Text(TextObject {
            paragraphs: vec![Paragraph {
                runs,
                ..Paragraph::default()
            }],
            ..TextObject::default()
        }),
    )
}

fn lit(s: &str) -> TextRun {
    TextRun {
        text: s.to_string(),
        ..TextRun::default()
    }
}

fn fref(raw: &str) -> TextRun {
    TextRun {
        text: format!("{{{raw}}}"),
        field_ref: Some(raw.to_string()),
        ..TextRun::default()
    }
}

/// Every rich run of the document (PR2: inline field/formula references ride
/// `node.runs[]`, never separate field nodes).
fn all_runs(ir: &rpt_core::v2::ProjectIr) -> Vec<&rpt_core::TextRun> {
    let mut runs = Vec::new();
    ir.document.for_each_node(&mut |node| {
        if let Some(node_runs) = &node.runs {
            runs.extend(node_runs.iter());
        }
    });
    runs
}

fn area(kind: AreaSectionKind, name: &str, objects: Vec<ReportObject>) -> Area {
    Area {
        kind,
        name: name.to_string(),
        sections: vec![Section {
            kind,
            name: name.to_string(),
            objects,
            ..Section::default()
        }],
        ..Area::default()
    }
}

fn report(areas: Vec<Area>) -> Report {
    Report {
        report_definition: rpt_model::ReportDefinition {
            areas,
            ..rpt_model::ReportDefinition::default()
        },
        database: rpt_model::Database {
            tables: vec![rpt_model::Table {
                name: "ORDERS".to_string(),
                alias: "Command".to_string(),
                data_fields: vec![
                    rpt_model::DbFieldDef {
                        name: "name".to_string(),
                        value_type: FieldValueType::String,
                        ..rpt_model::DbFieldDef::default()
                    },
                    rpt_model::DbFieldDef {
                        name: "qty".to_string(),
                        value_type: FieldValueType::Number,
                        ..rpt_model::DbFieldDef::default()
                    },
                ],
                ..rpt_model::Table::default()
            }],
            ..rpt_model::Database::default()
        },
        data_definition: rpt_model::DataDefinition {
            field_definitions: vec![
                db_def("Command", "name", FieldValueType::String),
                db_def("Command", "qty", FieldValueType::Number),
                formula_def("Total", FieldValueType::Number),
                special_def("Page Number", rpt_model::SpecialFieldType::PageNofM),
            ],
            ..rpt_model::DataDefinition::default()
        },
        ..Report::default()
    }
}

#[test]
fn bands_map_to_ir_v0() {
    let mut r = report(vec![
        area(
            AreaSectionKind::ReportHeader,
            "Report Header",
            vec![text_object("Title1", vec![lit("Invoice")])],
        ),
        area(
            AreaSectionKind::GroupHeader,
            "Group Header 1",
            vec![text_object("GroupLbl", vec![lit("Group")])],
        ),
        area(
            AreaSectionKind::Detail,
            "Details",
            vec![
                text_object("Text1", vec![lit("Item: ")]),
                field_object(
                    "Field1",
                    "{Command.name}",
                    FieldRefKind::DatabaseField,
                    FieldValueType::Unknown,
                ),
            ],
        ),
        area(
            AreaSectionKind::PageFooter,
            "Page Footer",
            vec![text_object(
                "PageNum",
                vec![lit("Page "), fref("Page Number")],
            )],
        ),
    ]);
    r.data_definition.groups.push(rpt_model::Group {
        condition_field: "Command.name".to_string(),
        ..rpt_model::Group::default()
    });

    let out = import(&r);

    assert_eq!(out.ir.meta.name, "test.rpt");
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children[0].kind, NodeKind::Section);
    // The page footer role section maps in band order; the detail repeat
    // lands after it.
    let repeat_node = children
        .iter()
        .find(|n| n.kind == NodeKind::Repeat)
        .expect("detail repeat");
    let repeat_index = children
        .iter()
        .position(|n| n.kind == NodeKind::Repeat)
        .unwrap();

    let repeat = common::first_repeat(&out.ir).unwrap();
    assert_eq!(repeat.collection_path, "Command");
    assert_eq!(repeat.alias, "command");

    // WP8 (docs/FORMAT.md §Groups): the group definition and its header band
    // lower into `repeats[].groups` — the band prints at the group boundaries
    // the paginator emits, and no ledger row remains (the old "IR v0 has no
    // groups" rows are gone).
    assert_eq!(repeat.groups.len(), 1);
    let group = &repeat.groups[0];
    assert_eq!(group.key_path, "Command.name");
    assert_eq!(group.sort_dir, rpt_core::SortDir::Asc);
    // Crystal's RepeatGroupHeader flag is unchecked by default: no reprint.
    assert!(!group.repeat_header);
    let header = group.header.as_ref().expect("the group header band lowers");
    // WP9: literal text objects lower to `runs[]` — the concatenated run
    // text is the content.
    assert!(header.children.as_ref().unwrap().iter().any(|n| {
        n.runs
            .as_ref()
            .map(|runs| runs.iter().map(|run| run.text.as_str()).collect::<String>())
            .as_deref()
            == Some("Group")
    }));
    assert!(group.footer.is_none());
    let group_bands = losses_of(&out, "loss.group.bands");
    assert!(group_bands.is_empty(), "{group_bands:?}");
    let group_keys = losses_of(&out, "loss.group.key");
    assert!(group_keys.is_empty(), "{group_keys:?}");

    let detail_children = repeat_node.children.as_ref().unwrap();
    assert_eq!(detail_children[0].kind, NodeKind::Text);
    assert_eq!(detail_children[1].kind, NodeKind::Field);

    assert_eq!(common::data_nodes(&out.ir).len(), 1);
    assert_eq!(common::data_paths(&out.ir)[0], "command.name");

    // WP6 Pagina: the PageNofM token became a {page} / {pages} template
    // text node beside the footer literal; the bool sink is dead.
    assert_eq!(out.ir.page_setup.show_page_numbers, None);
    // Page bands → role sections: the footer text keeps its frame, the
    // PageNofM token flips showPageNumbers.
    assert!(out.ir.page_setup.running_footer.is_none());
    let footer = &children[repeat_index - 1];
    assert_eq!(footer.role, Some(rpt_core::v2::Role::PageFooter));
    // PR2: the page token stays inline in the rich text node (one paragraph
    // flow), not a separate text node.
    assert!(
        footer.children.as_ref().unwrap().iter().any(|n| n
            .runs
            .as_ref()
            .is_some_and(|runs| runs.iter().any(|run| run.text == "{page} / {pages}"))),
        "{:?}",
        footer.children
    );
}

#[test]
fn database_tables_project_into_the_model() {
    // D019 / DM4: the decoded table schema (columns and value types) is the
    // report's declared data contract. Each table becomes a source whose model
    // is an array of rows carrying those columns. The `.rpt` decoder does not
    // expose an embedded XML/XSD payload, so no nested shape is invented.
    let out = import(&report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![text_object("Label1", vec![lit("orders")])],
    )]));
    let ir = &out.ir;
    common::validate(ir);
    let source = ir
        .data_sources
        .iter()
        .find(|source| source.id == "Command")
        .expect("table source");
    let model = source.model.as_ref().expect("table model");
    assert_eq!(model.root.name, "Command");
    assert_eq!(model.root.kind, rpt_core::v2::ModelKind::Array);
    let columns = model
        .root
        .item
        .as_ref()
        .expect("row item")
        .children
        .as_ref()
        .expect("columns");
    assert_eq!(columns.len(), 2);
    assert_eq!(columns[0].name, "name");
    assert_eq!(columns[0].kind, rpt_core::v2::ModelKind::String);
    assert_eq!(columns[1].name, "qty");
    assert_eq!(columns[1].kind, rpt_core::v2::ModelKind::Number);
    let qty = ir
        .fields
        .iter()
        .find(|field| field.path == "Command.qty")
        .expect("declared column");
    assert_eq!(qty.kind, FieldType::Number);
    assert_eq!(qty.source_id.as_deref(), Some("Command"));
    assert_eq!(qty.model_path.as_deref(), Some("Command.qty"));
}

#[test]
fn a_report_without_tables_has_no_model() {
    // The decoder recovered no table schema: the declared fields (formulas,
    // parameters) stay bindable, and no model is invented.
    let mut r = report(vec![area(
        AreaSectionKind::ReportHeader,
        "Report Header",
        vec![text_object("Label1", vec![lit("orders")])],
    )]);
    r.database = Database::default();
    let out = import(&r);
    common::validate(&out.ir);
    assert!(out.ir.data_sources.is_empty());
    assert!(
        out.ir
            .fields
            .iter()
            .any(|field| field.path == "Command.name")
    );
}

#[test]
fn group_footer_summary_lowers_to_group_scope() {
    // WP8 (docs/FORMAT.md §Totals §Groups): a summary placed in a group band
    // resets at that group's key — the placement recovers the scope the model
    // does not store on the definition.
    let mut r = report(vec![
        area(
            AreaSectionKind::GroupFooter,
            "Group Footer 1",
            vec![field_object(
                "SumQty",
                "Sum ({Command.qty})",
                FieldRefKind::Summary,
                FieldValueType::Number,
            )],
        ),
        area(
            AreaSectionKind::Detail,
            "Details",
            vec![field_object(
                "Field1",
                "{Command.name}",
                FieldRefKind::DatabaseField,
                FieldValueType::Unknown,
            )],
        ),
    ]);
    r.data_definition.groups.push(rpt_model::Group {
        condition_field: "Command.name".to_string(),
        ..rpt_model::Group::default()
    });
    r.data_definition.field_definitions.push(FieldDef {
        name: "SumQty".to_string(),
        value_type: FieldValueType::Number,
        kind: FieldKindData::Summary(rpt_model::SummaryField {
            operation: rpt_model::SummaryOperation::Sum,
            summarized_field: "Command.qty".to_string(),
            ..rpt_model::SummaryField::default()
        }),
        ..FieldDef::default()
    });
    // The object carries the summary index (summary_code → the definition).
    if let Some(ReportObjectKind::Field(field)) = r.report_definition.areas[0].sections[0]
        .objects
        .first_mut()
        .map(|o| &mut o.kind)
    {
        field.summary_code = Some(0);
    }

    let out = import(&r);
    let repeat = common::first_repeat(&out.ir).unwrap();
    assert_eq!(repeat.groups.len(), 1);
    let group = &repeat.groups[0];
    assert!(group.footer.is_some(), "the footer band lowers");
    let total = out
        .ir
        .totals
        .iter()
        .find(|t| t.scope == rpt_core::TotalScope::Group)
        .expect("the group-scope total lowers");
    assert_eq!(total.kind, rpt_core::TotalKind::Sum);
    assert_eq!(total.field_path, "Command.qty");
    assert_eq!(total.reset_on.as_deref(), Some("Command.name"));
    // The display node sits in the group footer band and carries no binding.
    let footer = group.footer.as_ref().unwrap();
    let display_id = common::total_displays(&out.ir, &total.id)[0].id.as_str();
    assert!(
        footer
            .children
            .as_ref()
            .unwrap()
            .iter()
            .any(|n| n.id.as_str() == display_id)
    );
    assert!(
        common::node_by_id(&out.ir, display_id)
            .unwrap()
            .data
            .is_none()
    );
    assert!(losses_of(&out, "loss.total.summary").is_empty());
    assert!(losses_of(&out, "loss.group.key").is_empty());
    assert!(losses_of(&out, "loss.group.bands").is_empty());
}

#[test]
fn subreport_inlines_nested_layout() {
    let nested = report(vec![
        area(
            AreaSectionKind::ReportHeader,
            "Report Header",
            vec![text_object("Title1", vec![lit("Nested")])],
        ),
        area(
            AreaSectionKind::Detail,
            "Details",
            vec![field_object(
                "Field1",
                "{Command.name}",
                FieldRefKind::DatabaseField,
                FieldValueType::Unknown,
            )],
        ),
    ]);
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Sub1",
            ReportObjectKind::Subreport(rpt_model::SubreportObject {
                subreport_name: "Sub".to_string(),
                ..rpt_model::SubreportObject::default()
            }),
        )],
    )]);
    let mut r = r;
    r.subreports.push(rpt_model::Subreport {
        name: "Sub".to_string(),
        report: Box::new(nested),
        links: vec![],
    });

    let out = import(&r);
    let detail = out.ir.document.children.as_ref().unwrap()[0].clone();
    assert_eq!(detail.kind, NodeKind::Repeat);

    let section = detail.children.as_ref().unwrap()[0].clone();
    assert_eq!(section.kind, NodeKind::Section);

    let nested_children = section.children.as_ref().unwrap();
    assert_eq!(nested_children[0].kind, NodeKind::Section);
    assert_eq!(nested_children[1].kind, NodeKind::Repeat);

    assert!(common::nodes(&out.ir).iter().any(|node| {
        node.id.as_str().starts_with(section.id.as_str())
            && node
                .data
                .as_ref()
                .and_then(|data| data.field_path.as_deref())
                == Some("command.name")
    }));
    assert!(out.ir.fields.iter().any(|f| f.path == "command.name"));
    assert!(common::nodes(&out.ir).iter().any(|node| {
        node.id.as_str().starts_with(section.id.as_str()) && node.repeat.is_some()
    }));
    // The inlining itself is the final mapping (FORMAT.md subreport convention):
    // no loss entry — the nested import's own losses are adopted with provenance
    // (D018 / CE4): the nested catalog id survives under a prefixed sourceRef.
    assert!(losses_of(&out, "loss.kind.subreport").is_empty());
    let adopted = out
        .ir
        .losses
        .iter()
        .find(|l| {
            l.catalog_id == "loss.data.connections" && l.source_ref.starts_with("subreport 'Sub': ")
        })
        .expect("the nested connection row is adopted with provenance");
    assert_eq!(adopted.status, rpt_core::LossStatus::OutOfScope);
}

#[test]
fn an_inlined_subreport_report_bands_lose_their_page_roles() {
    // A subreport's report header/footer print once at its start/end; inlined
    // inside a parent band they are plain sections. Keeping the role would tell
    // the paginator to repeat them on every parent page (and a role inside a
    // group band is invalid).
    let nested = report(vec![
        area(
            AreaSectionKind::ReportHeader,
            "Report Header",
            vec![text_object("Title1", vec![lit("Nested")])],
        ),
        area(
            AreaSectionKind::ReportFooter,
            "Report Footer",
            vec![text_object("End1", vec![lit("End")])],
        ),
    ]);
    let mut r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Sub1",
            ReportObjectKind::Subreport(rpt_model::SubreportObject {
                subreport_name: "Sub".to_string(),
                ..rpt_model::SubreportObject::default()
            }),
        )],
    )]);
    r.subreports.push(rpt_model::Subreport {
        name: "Sub".to_string(),
        report: Box::new(nested),
        links: vec![],
    });

    let out = import(&r);
    assert!(common::nodes(&out.ir).iter().all(|node| {
        !matches!(
            node.role,
            Some(rpt_core::v2::Role::ReportHeader | rpt_core::v2::Role::ReportFooter)
        )
    }));
}

#[test]
fn an_inlined_subreport_page_band_drops_with_an_open_row() {
    // Page-level bands cannot inline inside a band: dropping them is a real
    // loss, never a silent flatten.
    let nested = report(vec![
        area(
            AreaSectionKind::PageHeader,
            "Page Header",
            vec![text_object("Head1", vec![lit("Page")])],
        ),
        area(
            AreaSectionKind::Detail,
            "Details",
            vec![text_object("Body1", vec![lit("Body")])],
        ),
    ]);
    let mut r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Sub1",
            ReportObjectKind::Subreport(rpt_model::SubreportObject {
                subreport_name: "Sub".to_string(),
                ..rpt_model::SubreportObject::default()
            }),
        )],
    )]);
    r.subreports.push(rpt_model::Subreport {
        name: "Sub".to_string(),
        report: Box::new(nested),
        links: vec![],
    });

    let out = import(&r);
    let dropped = losses_of(&out, "loss.kind.subreport");
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    assert!(
        dropped[0]
            .message
            .as_deref()
            .unwrap_or("")
            .contains("page header/footer")
    );
}

#[test]
fn subreport_links_feed_the_parent_field() {
    // A linked parameter (WP10): the nested report's `{?Pm-…}` references read
    // the parent field that feeds the link — every lowering site (field
    // object, text run, formula body) binds `Command.id`, and the linked
    // parameter's prompt definition never reaches the merged catalog.
    let mut nested = report(vec![
        area(
            AreaSectionKind::Detail,
            "Details",
            vec![field_object(
                "LinkedField",
                "{?Pm-Command.id}",
                FieldRefKind::Parameter,
                FieldValueType::Number,
            )],
        ),
        area(
            AreaSectionKind::ReportFooter,
            "Report Footer",
            vec![text_object(
                "ParamLbl",
                vec![lit("Linked: "), fref("?PM-COMMAND.ID")],
            )],
        ),
    ]);
    nested.database.tables[0]
        .data_fields
        .push(rpt_model::DbFieldDef {
            name: "id".to_string(),
            value_type: FieldValueType::Number,
            ..rpt_model::DbFieldDef::default()
        });
    nested
        .data_definition
        .field_definitions
        .push(db_def("Command", "id", FieldValueType::Number));
    nested
        .data_definition
        .field_definitions
        .push(rpt_model::FieldDef {
            name: "Pm-Command.id".to_string(),
            value_type: FieldValueType::Number,
            kind: FieldKindData::Parameter(Box::default()),
            ..rpt_model::FieldDef::default()
        });

    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Sub1",
            ReportObjectKind::Subreport(rpt_model::SubreportObject {
                subreport_name: "Sub".to_string(),
                ..rpt_model::SubreportObject::default()
            }),
        )],
    )]);
    let mut r = r;
    r.subreports.push(rpt_model::Subreport {
        name: "Sub".to_string(),
        report: Box::new(nested),
        // Entry-level links: the object carries none (hand-built model), the
        // entry is the fallback source.
        links: vec![rpt_model::SubreportLink {
            main_report_field: "Command.id".to_string(),
            subreport_field: "Command.id".to_string(),
            linked_parameter: Some("Pm-Command.id".to_string()),
        }],
    });

    let out = import(&r);
    common::validate(&out.ir);

    // Every `?Pm-…` reference site binds the parent field path: a field
    // object stays a field node, a text reference rides an inline run (PR2).
    // The nested detail band is repeat-scoped (`command.id`), while the
    // report-footer run is report-scoped and binds the declared model root
    // (`Command.id`); both resolve to the same catalog field.
    let linked_nodes = common::nodes(&out.ir)
        .into_iter()
        .filter(|node| {
            node.data
                .as_ref()
                .and_then(|data| data.field_path.as_deref())
                == Some("command.id")
        })
        .count();
    let linked_runs = all_runs(&out.ir)
        .into_iter()
        .filter(|run| run.field_path.as_deref() == Some("Command.id"))
        .count();
    assert_eq!(linked_nodes, 1, "the detail field node is repeat-scoped");
    assert_eq!(linked_runs, 1, "the report-footer run is report-scoped");

    // The linked parameter's definition is moot (the parent field feeds the
    // value): no `?Pm-…` path reaches the merged catalog, the parent field is
    // catalogued with the nested definition's exact type.
    assert!(out.ir.fields.iter().all(|f| f.path != "?Pm-Command.id"));
    let field = out
        .ir
        .fields
        .iter()
        .find(|f| f.path == "command.id")
        .expect("the parent field is catalogued");
    assert_eq!(field.kind, FieldType::Number);
    assert!(field.prompt.is_none());

    // A resolved link lowers: no row for it.
    assert!(losses_of(&out, "loss.kind.subreport").is_empty());
    // No dangling param usage note either (the rewritten refs never ensure the
    // `?Pm-…` path).
    assert!(losses_of(&out, "loss.param.inference").is_empty());
}

#[test]
fn subreport_link_formula_refs_lower_to_field_call() {
    // Object-level links (the reader mirrors the entry's links onto the
    // object): a formula body referencing `{?Pm-…}` lowers to the parent
    // field call, never `param(...)`.
    let mut nested = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![field_object(
            "Fx",
            "{@Fx}",
            FieldRefKind::Formula,
            FieldValueType::Unknown,
        )],
    )]);
    nested.database.tables[0]
        .data_fields
        .push(rpt_model::DbFieldDef {
            name: "id".to_string(),
            value_type: FieldValueType::Number,
            ..rpt_model::DbFieldDef::default()
        });
    nested
        .data_definition
        .field_definitions
        .push(db_def("Command", "id", FieldValueType::Number));
    nested
        .data_definition
        .field_definitions
        .push(rpt_model::FieldDef {
            name: "Fx".to_string(),
            value_type: FieldValueType::Number,
            kind: FieldKindData::Formula(rpt_model::FormulaField {
                text: rpt_model::Formula("{?Pm-Command.id}".to_string()),
                ..rpt_model::FormulaField::default()
            }),
            ..rpt_model::FieldDef::default()
        });

    let mut r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Sub1",
            ReportObjectKind::Subreport(rpt_model::SubreportObject {
                subreport_name: "Sub".to_string(),
                links: vec![rpt_model::SubreportLink {
                    main_report_field: "Command.id".to_string(),
                    subreport_field: String::new(),
                    linked_parameter: Some("Pm-Command.id".to_string()),
                }],
                ..rpt_model::SubreportObject::default()
            }),
        )],
    )]);
    r.subreports.push(rpt_model::Subreport {
        name: "Sub".to_string(),
        report: Box::new(nested),
        links: vec![],
    });

    let out = import(&r);
    common::validate(&out.ir);
    let script = common::data_exprs(&out.ir)
        .into_iter()
        .next()
        .expect("the formula lowers to a script binding");
    assert!(
        script.source.contains("field(\"command.id\")"),
        "{}",
        script.source
    );
    assert!(!script.source.contains("param("), "{}", script.source);
    assert!(out.ir.fields.iter().all(|f| f.path != "?Pm-Command.id"));
    assert!(losses_of(&out, "loss.kind.subreport").is_empty());
}

#[test]
fn subreport_link_without_parameter_name_stays_open() {
    // A link the decode could not wire (no resolvable parameter name) keeps
    // its Open row with the main field as the payload.
    let nested = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![field_object(
            "Field1",
            "{Command.name}",
            FieldRefKind::DatabaseField,
            FieldValueType::Unknown,
        )],
    )]);
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Sub1",
            ReportObjectKind::Subreport(rpt_model::SubreportObject {
                subreport_name: "Sub".to_string(),
                ..rpt_model::SubreportObject::default()
            }),
        )],
    )]);
    let mut r = r;
    r.subreports.push(rpt_model::Subreport {
        name: "Sub".to_string(),
        report: Box::new(nested),
        links: vec![rpt_model::SubreportLink {
            main_report_field: "Command.id".to_string(),
            subreport_field: String::new(),
            linked_parameter: None,
        }],
    });

    let out = import(&r);
    let rows = losses_of(&out, "loss.kind.subreport");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].status, rpt_core::LossStatus::Open);
    assert_eq!(rows[0].payload.as_deref(), Some("Command.id"));
    assert!(
        rows[0]
            .message
            .as_deref()
            .unwrap_or("")
            .contains("no resolvable subreport parameter name")
    );
}

#[test]
fn subreport_link_formula_main_inlines_the_parent_script() {
    // C-corrective (WP10): a `{@formula}` link main side inlines the parent
    // formula's lowered script at every rewrite point — the nested
    // `{?Pm-…}` references read the parent formula's value (the same
    // mechanism the formula-reference arm applies). The parent formula's
    // field refs join the catalog during the link lowering; no Open row.
    let mut nested = report(vec![
        area(
            AreaSectionKind::Detail,
            "Details",
            vec![field_object(
                "LinkedField",
                "{?Pm-Fx}",
                FieldRefKind::Parameter,
                FieldValueType::Unknown,
            )],
        ),
        area(
            AreaSectionKind::ReportFooter,
            "Report Footer",
            vec![text_object(
                "ParamLbl",
                vec![lit("Linked: "), fref("?PM-FX")],
            )],
        ),
    ]);
    nested
        .data_definition
        .field_definitions
        .push(rpt_model::FieldDef {
            name: "Pm-Fx".to_string(),
            value_type: FieldValueType::Unknown,
            kind: FieldKindData::Parameter(Box::default()),
            ..rpt_model::FieldDef::default()
        });

    let mut r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Sub1",
            ReportObjectKind::Subreport(rpt_model::SubreportObject {
                subreport_name: "Sub".to_string(),
                links: vec![rpt_model::SubreportLink {
                    main_report_field: "@Fx".to_string(),
                    subreport_field: String::new(),
                    linked_parameter: Some("Pm-Fx".to_string()),
                }],
                ..rpt_model::SubreportObject::default()
            }),
        )],
    )]);
    r.data_definition
        .field_definitions
        .push(db_def("Command", "price", FieldValueType::Number));
    r.data_definition
        .field_definitions
        .push(db_def("Command", "qty", FieldValueType::Number));
    r.data_definition
        .field_definitions
        .push(rpt_model::FieldDef {
            name: "Fx".to_string(),
            value_type: FieldValueType::Number,
            kind: FieldKindData::Formula(rpt_model::FormulaField {
                text: rpt_model::Formula("{Command.price} * {Command.qty}".to_string()),
                ..rpt_model::FormulaField::default()
            }),
            ..rpt_model::FieldDef::default()
        });
    r.subreports.push(rpt_model::Subreport {
        name: "Sub".to_string(),
        report: Box::new(nested),
        links: vec![],
    });

    let out = import(&r);
    common::validate(&out.ir);

    // Both nested `?Pm-Fx` sites (field object, text run) bind the parent
    // formula's lowered script — no fieldPath next to it, no param call. The
    // text reference rides an inline run (PR2), so the script lives there.
    let mut scripts: Vec<&str> = common::data_exprs(&out.ir)
        .into_iter()
        .map(|expr| expr.source.as_str())
        .collect();
    scripts.extend(
        all_runs(&out.ir)
            .into_iter()
            .filter_map(|run| run.expr.as_ref())
            .map(|expr| expr.source.as_str()),
    );
    assert_eq!(scripts.len(), 2, "{scripts:?}");
    for script in &scripts {
        assert!(
            script.contains("field(\"command.price\")")
                && script.contains("field(\"command.qty\")"),
            "{}",
            script
        );
        assert!(!script.contains("param("), "{}", script);
    }
    // The parent formula's refs joined the catalog during the link lowering
    // (canonical binding form); the linked parameter's prompt-like definition
    // never does.
    for path in ["command.price", "command.qty"] {
        assert!(out.ir.fields.iter().any(|f| f.path == path), "{path}");
    }
    assert!(out.ir.fields.iter().all(|f| f.path != "?Pm-Fx"));
    // A wired formula link lowers: no row.
    assert!(losses_of(&out, "loss.kind.subreport").is_empty());
}

fn summary_def(op: rpt_model::SummaryOperation, field: &str) -> rpt_model::FieldDef {
    rpt_model::FieldDef {
        name: format!("{op:?}"),
        value_type: FieldValueType::Number,
        kind: FieldKindData::Summary(rpt_model::SummaryField {
            operation: op,
            summarized_field: field.to_string(),
            ..rpt_model::SummaryField::default()
        }),
        ..rpt_model::FieldDef::default()
    }
}

fn crosstab_object(
    name: &str,
    rows: Vec<rpt_model::CrossTabDimension>,
    columns: Vec<rpt_model::CrossTabDimension>,
) -> ReportObject {
    object(
        name,
        ReportObjectKind::CrossTab(rpt_model::CrossTabObject {
            rows,
            columns,
            ..rpt_model::CrossTabObject::default()
        }),
    )
}

fn dimension(field_ref: &str) -> rpt_model::CrossTabDimension {
    rpt_model::CrossTabDimension {
        field_ref: field_ref.to_string(),
        ..rpt_model::CrossTabDimension::default()
    }
}

#[test]
fn crosstab_lowers_the_closed_shape_with_grand_totals() {
    // One row key, one column key, one summary definition, Sum — the closed
    // pivot shape lowers; the grand-total levels drive the totals flags.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![crosstab_object(
            "Pivot1",
            vec![dimension(""), dimension("Command.region")],
            vec![dimension(""), dimension("Command.quarter")],
        )],
    )]);
    let mut r = r;
    r.data_definition
        .field_definitions
        .push(db_def("Command", "region", FieldValueType::String));
    r.data_definition
        .field_definitions
        .push(db_def("Command", "quarter", FieldValueType::String));
    r.data_definition
        .field_definitions
        .push(db_def("Command", "amount", FieldValueType::Number));
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));

    let out = import(&r);
    common::validate(&out.ir);
    let detail = out.ir.document.children.as_ref().unwrap()[0].clone();
    let node = detail.children.as_ref().unwrap()[0].clone();
    assert_eq!(node.kind, NodeKind::Crosstab);
    let def = node.crosstab.as_ref().expect("the def rides the node");
    assert_eq!(def.row_key_path, "Command.region");
    assert_eq!(def.col_key_path, "Command.quarter");
    assert_eq!(def.measure_path, "Command.amount");
    assert_eq!(def.agg, rpt_core::TotalKind::Sum);
    // The grand-total levels (empty field_ref per axis) drive the totals.
    let totals = def.totals.expect("grand totals lower to the flags");
    assert!(totals.per_row);
    assert!(totals.per_column);
    // The dimension/measure fields join the catalog under the canonical
    // (loop-alias) binding form; the defs keep the source-qualified heads.
    for path in ["command.region", "command.quarter", "command.amount"] {
        assert!(out.ir.fields.iter().any(|f| f.path == path), "{path}");
    }
    // A resolved crosstab lowers: no row for the shape itself.
    assert!(losses_of(&out, "loss.kind.crosstab").is_empty());
}

#[test]
fn crosstab_without_grand_total_levels_carries_no_totals() {
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            crosstab_object(
                "Pivot1",
                vec![dimension("Command.region")],
                vec![dimension("Command.quarter")],
            ),
            text_object("Label1", vec![lit("body")]),
        ],
    )]);
    let mut r = r;
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    let out = import(&r);
    common::validate(&out.ir);
    let detail = out.ir.document.children.as_ref().unwrap()[0].clone();
    let node = detail.children.as_ref().unwrap()[0].clone();
    assert!(node.crosstab.as_ref().expect("def").totals.is_none());
    assert!(losses_of(&out, "loss.kind.crosstab").is_empty());
}

#[test]
fn crosstabs_outside_the_closed_shape_stay_open() {
    // Multi-level axes: Open with the dimension refs as the payload.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            crosstab_object(
                "Pivot1",
                vec![dimension("Command.region"), dimension("Command.city")],
                vec![dimension("Command.quarter")],
            ),
            text_object("Label1", vec![lit("pivot")]),
        ],
    )]);
    let mut r = r;
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    let out = import(&r);
    let rows = losses_of(&out, "loss.kind.crosstab");
    assert!(
        rows.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("dimension levels")),
        "{rows:?}"
    );

    // Count: Crystal counts non-null values, the IR count counts rows — the
    // placed-summary rationale applies to cross-tab measures too.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            crosstab_object(
                "Pivot1",
                vec![dimension("Command.region")],
                vec![dimension("Command.quarter")],
            ),
            text_object("Label1", vec![lit("body")]),
        ],
    )]);
    let mut r = r;
    r.data_definition
        .field_definitions
        .push(db_def("Command", "amount", FieldValueType::Number));
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Count,
        "Command.amount",
    ));
    let out = import(&r);
    let rows = losses_of(&out, "loss.kind.crosstab");
    assert!(
        rows.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("total kind list")),
        "{rows:?}"
    );

    // A period dimension (monthly buckets): Open with the field as payload.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            crosstab_object(
                "Pivot1",
                vec![dimension("Command.region")],
                vec![rpt_model::CrossTabDimension {
                    field_ref: "Command.quarter".to_string(),
                    period: Some(rpt_model::GroupCondition::Monthly),
                    ..rpt_model::CrossTabDimension::default()
                }],
            ),
            text_object("Label1", vec![lit("body")]),
        ],
    )]);
    let mut r = r;
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    let out = import(&r);
    let rows = losses_of(&out, "loss.kind.crosstab");
    assert!(
        rows.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("period bucketing")),
        "{rows:?}"
    );

    // Two summary definitions: the decode cannot attribute the measure.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            crosstab_object(
                "Pivot1",
                vec![dimension("Command.region")],
                vec![dimension("Command.quarter")],
            ),
            text_object("Label1", vec![lit("body")]),
        ],
    )]);
    let mut r = r;
    r.data_definition
        .field_definitions
        .push(db_def("Command", "amount", FieldValueType::Number));
    r.data_definition
        .field_definitions
        .push(db_def("Command", "qty", FieldValueType::Number));
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    r.data_definition
        .field_definitions
        .push(summary_def(rpt_model::SummaryOperation::Sum, "Command.qty"));
    let out = import(&r);
    let rows = losses_of(&out, "loss.kind.crosstab");
    assert!(
        rows.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("exactly one measure")),
        "{rows:?}"
    );
}

#[test]
fn crosstab_grid_and_suppression_close_into_the_def() {
    // WP10 D3: `showGrid` and the empty-row/column suppression close into
    // the def (the runtime draws the pinned grid border / drops the
    // all-empty rows and columns) — no ledger row for any of the three.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Pivot1",
            ReportObjectKind::CrossTab(rpt_model::CrossTabObject {
                rows: vec![dimension("Command.region")],
                columns: vec![dimension("Command.quarter")],
                options: rpt_model::CrossTabGridOptions {
                    show_grid: true,
                    suppress_empty_rows: true,
                    suppress_empty_columns: true,
                    ..rpt_model::CrossTabGridOptions::default()
                },
                ..rpt_model::CrossTabObject::default()
            }),
        )],
    )]);
    let mut r = r;
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    let out = import(&r);
    common::validate(&out.ir);
    let detail = out.ir.document.children.as_ref().unwrap()[0].clone();
    let node = detail.children.as_ref().unwrap()[0].clone();
    let def = node.crosstab.as_ref().expect("the def rides the node");
    assert!(def.grid);
    assert!(def.suppress_empty_rows);
    assert!(def.suppress_empty_columns);
    assert!(losses_of(&out, "loss.kind.crosstab").is_empty());
}

#[test]
fn crosstab_unexecuted_grid_options_consolidate_into_one_row() {
    // WP10 D-correctives: the options the closed shape does not execute keep
    // ONE consolidated row — the payload lists every option the
    // matrix renders without (cell margins, keep-columns, repeated labels,
    // suppressed dimension labels, region formats). The grand-total suppress
    // flags are honored (the totals flags stay off): they emit nothing.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Pivot1",
            ReportObjectKind::CrossTab(rpt_model::CrossTabObject {
                rows: vec![rpt_model::CrossTabDimension {
                    suppress_label: true,
                    ..dimension("Command.region")
                }],
                columns: vec![dimension(""), dimension("Command.quarter")],
                options: rpt_model::CrossTabGridOptions {
                    show_grid: true,
                    show_cell_margins: true,
                    keep_columns_together: true,
                    repeat_row_labels: true,
                    suppress_row_grand_totals: true,
                    ..rpt_model::CrossTabGridOptions::default()
                },
                grid_format: rpt_model::CrossTabGridFormat {
                    cells: vec![
                        rpt_model::CrossTabCellFormat::default(),
                        rpt_model::CrossTabCellFormat::default(),
                    ],
                    ..rpt_model::CrossTabGridFormat::default()
                },
                ..rpt_model::CrossTabObject::default()
            }),
        )],
    )]);
    let mut r = r;
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    let out = import(&r);
    common::validate(&out.ir);
    let detail = out.ir.document.children.as_ref().unwrap()[0].clone();
    let node = detail.children.as_ref().unwrap()[0].clone();
    let def = node.crosstab.as_ref().expect("the def rides the node");
    assert!(def.grid);
    // The grand-total suppress flag is honored: the columns axis carries the
    // grand level, but the totals flags stay off — no totals and NO ledger
    // row for the suppression (the old mendacious note is gone).
    assert!(def.totals.is_none());
    let rows = losses_of(&out, "loss.kind.crosstab");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].status, rpt_core::LossStatus::Open);
    assert!(
        rows[0]
            .message
            .as_deref()
            .unwrap_or("")
            .contains("grid options the closed shape does not execute"),
        "{rows:?}"
    );
    assert_eq!(
        rows[0].payload.as_deref(),
        Some(
            "EnableShowCellMargins; EnableKeepColumnsTogether; EnableRepeatRowLabels; SuppressLabel; RegionFormats(2)"
        )
    );
}

#[test]
fn chart_lowers_the_closed_shape_and_outliers_stay_open() {
    // One plain-field category ("on change of"), one plain-field value
    // ("show value") attributed through exactly one summary definition and
    // the Bar graph type — the closed chart shape lowers. The Area shape and
    // the ambiguous measure stay Open with the payload.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            object(
                "Sales1",
                ReportObjectKind::Chart(Box::new(rpt_model::ChartObject {
                    data_refs: vec!["Command.amount".to_string()],
                    category_refs: vec!["Command.region".to_string()],
                    ..rpt_model::ChartObject::default()
                })),
            ),
            text_object("Label1", vec![lit("sales")]),
        ],
    )]);
    let mut r = r;
    r.data_definition
        .field_definitions
        .push(db_def("Command", "region", FieldValueType::String));
    r.data_definition
        .field_definitions
        .push(db_def("Command", "amount", FieldValueType::Number));
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    let out = import(&r);
    common::validate(&out.ir);
    let detail = out.ir.document.children.as_ref().unwrap()[0].clone();
    let node = detail.children.as_ref().unwrap()[0].clone();
    assert_eq!(node.kind, NodeKind::Chart);
    let def = node.chart.as_ref().expect("the def rides the node");
    assert_eq!(def.kind, rpt_core::v2::ChartKind::Bar);
    assert_eq!(def.category_path, "Command.region");
    assert_eq!(def.series.len(), 1);
    assert_eq!(def.series[0].path, "Command.amount");
    assert_eq!(def.series[0].agg, rpt_core::TotalKind::Sum);
    for path in ["command.region", "command.amount"] {
        assert!(out.ir.fields.iter().any(|f| f.path == path), "{path}");
    }
    assert!(losses_of(&out, "loss.kind.chart").is_empty());

    // An object with no category and no value reference lowers to the
    // explicit empty chart (D018 / CE6): the placement renders the bare axes
    // and warns `chart.empty`, and no coverage row is emitted.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            object("SalesShell", ReportObjectKind::Chart(Box::default())),
            text_object("Label1", vec![lit("body")]),
        ],
    )]);
    let out = import(&r);
    assert!(losses_of(&out, "loss.kind.chart").is_empty());
    let shell = common::node_by_id(&out.ir, "SalesShell").expect("the empty chart lowers");
    assert_eq!(shell.kind, rpt_core::NodeKind::Chart);
    assert!(
        shell.chart.as_ref().is_some_and(|def| def.empty),
        "{:?}",
        shell.chart
    );
    // The Area graph type is outside the closed set: Open with the shape as
    // the payload (the model never widens silently).
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            object(
                "Sales2",
                ReportObjectKind::Chart(Box::new(rpt_model::ChartObject {
                    definition: rpt_model::ChartDefinition {
                        graph_type: rpt_model::ChartGraphType::Area,
                        ..rpt_model::ChartDefinition::default()
                    },
                    ..rpt_model::ChartObject::default()
                })),
            ),
            text_object("Label1", vec![lit("body")]),
        ],
    )]);
    let out = import(&r);
    let rows = losses_of(&out, "loss.kind.chart");
    // The Area graph type is outside the closed set: Open with the shape as
    // the payload (the model never widens silently), plus the dispatch's
    // drop row — the same pair every crosstab outlier carries.
    assert!(
        rows.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("outside the closed set")),
        "{rows:?}"
    );

    // Two summary definitions: the decode cannot attribute the measure.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            object(
                "Sales3",
                ReportObjectKind::Chart(Box::new(rpt_model::ChartObject {
                    data_refs: vec!["Command.amount".to_string()],
                    category_refs: vec!["Command.region".to_string()],
                    ..rpt_model::ChartObject::default()
                })),
            ),
            text_object("Label1", vec![lit("body")]),
        ],
    )]);
    let mut r = r;
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Average,
        "Command.amount",
    ));
    let out = import(&r);
    let rows = losses_of(&out, "loss.kind.chart");
    assert!(
        rows.iter().any(|e| e
            .message
            .as_deref()
            .unwrap_or("")
            .contains("needs exactly one")),
        "{rows:?}"
    );
}

#[test]
fn reader_notes_are_typed_diagnostics_not_coverage_rows() {
    // D018 / CE4: the Crystal decode library's stage notes are typed warnings
    // on the project, never `loss.decode.stage` coverage rows.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![text_object("Label1", vec![lit("body")])],
    )]);
    let out = import_crystal(
        &r,
        &CrystalImportOptions {
            source_name: "notes.rpt".to_string(),
            decode_notes: vec!["unknown property skipped".to_string()],
        },
    )
    .expect("the fixture imports");
    assert!(
        out.ir
            .losses
            .iter()
            .all(|l| !l.catalog_id.starts_with("loss.decode")),
        "{:?}",
        out.ir.losses
    );
    let note = out
        .diagnostics
        .iter()
        .find(|d| d.code == "decode.stage")
        .expect("the reader note is a typed diagnostic");
    assert_eq!(note.source_ref, "decoder-note-1");
    assert_eq!(note.severity, rpt_import_core::DiagnosticSeverity::Warning);
}

#[test]
fn dangling_subreport_becomes_placeholder() {
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Sub1",
            ReportObjectKind::Subreport(rpt_model::SubreportObject {
                subreport_name: "Missing".to_string(),
                ..rpt_model::SubreportObject::default()
            }),
        )],
    )]);
    let out = import(&r);
    let detail = out.ir.document.children.as_ref().unwrap()[0].clone();
    let child = detail.children.as_ref().unwrap()[0].clone();
    assert_eq!(child.kind, NodeKind::Text);
    assert_eq!(child.text.as_deref(), Some("[subreport: Missing]"));
    let missing = losses_of(&out, "loss.kind.subreport");
    assert!(
        missing.iter().any(|e| e.source_ref == "Missing"
            && e.message
                .as_deref()
                .unwrap_or("")
                .contains("definition not found")),
        "{missing:?}"
    );
}

#[test]
fn field_catalog_paths_and_types() {
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![text_object("Label1", vec![lit("orders")])],
    )]);
    let out = import(&r);

    let paths: Vec<(&str, FieldType)> = out
        .ir
        .fields
        .iter()
        .map(|f| (f.path.as_str(), f.kind.clone()))
        .collect();
    assert_eq!(
        paths,
        vec![
            ("Command.name", FieldType::String),
            ("Command.qty", FieldType::Number),
            ("@Total", FieldType::Number),
        ]
    );
}

#[test]
fn numeric_presentation_flags_and_bracketed_negative_lower() {
    // PR4: `suppress_if_zero` and `display_reverse_sign` ride the format
    // flags; `Bracketed` becomes the closed `;negative` section. The stored
    // zero-value string is moot under zero suppression.
    let numeric = NumericFieldFormat {
        decimal_places: 0,
        thousands_separator: true,
        negative: NegativeFormat::Bracketed,
        suppress_if_zero: true,
        display_reverse_sign: true,
        zero_value_string: "-".to_string(),
        ..NumericFieldFormat::default()
    };
    let format = rpt_model::FieldFormat {
        numeric,
        ..rpt_model::FieldFormat::default()
    };
    let out = import(&report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![field_object_with_format(
            "Amount",
            "{Command.qty}",
            FieldValueType::Number,
            Some(format),
        )],
    )]));
    common::validate(&out.ir);
    assert!(
        losses_of(&out, "loss.format.patterns").is_empty(),
        "{:?}",
        losses_of(&out, "loss.format.patterns")
    );
    let field = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "command.qty")
        .expect("the repeat-scope alias field");
    let format = field.format.as_ref().expect("the format is attached");
    assert_eq!(format.pattern, "#,##0;(#,##0)");
    assert!(format.suppress_if_zero);
    assert!(format.reverse_sign);
    let root_field = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "Command.qty")
        .expect("the root-scope field");
    assert_eq!(
        root_field.format.as_ref(),
        Some(format),
        "attach_format attaches the display format to every catalog entry of the column"
    );
}

#[test]
fn weekday_date_format_lowers_to_tokens() {
    // PR4: the stored weekday element/position/enclosure/separator compose the
    // `ddd`/`dddd` token with the same literals.
    let date = DateFieldFormat {
        system_default: DateSystemDefaultType::NotUsingWindowsDefaults,
        date_order: DateOrder::DayMonthYear,
        day: DayFormat::NumericDay,
        month: MonthFormat::LongMonth,
        year: YearFormat::LongYear,
        day_of_week: DayOfWeekFormat::ShortDayOfWeek,
        day_of_week_position: DayOfWeekPosition::LeadingPosition,
        day_of_week_enclosure: DayOfWeekEnclosure::NotEnclosed,
        prefix_separator: String::new(),
        first_separator: " ".to_string(),
        second_separator: " ".to_string(),
        suffix_separator: String::new(),
        day_of_week_separator: " ".to_string(),
        ..DateFieldFormat::default()
    };
    let format = rpt_model::FieldFormat {
        date,
        ..rpt_model::FieldFormat::default()
    };
    let mut r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![field_object_with_format(
            "When",
            "{Command.when}",
            FieldValueType::Date,
            Some(format),
        )],
    )]);
    r.database.tables[0]
        .data_fields
        .push(rpt_model::DbFieldDef {
            name: "when".to_string(),
            value_type: FieldValueType::Date,
            ..rpt_model::DbFieldDef::default()
        });
    r.data_definition
        .field_definitions
        .push(db_def("Command", "when", FieldValueType::Date));
    let out = import(&r);
    common::validate(&out.ir);
    assert!(
        losses_of(&out, "loss.format.patterns").is_empty(),
        "{:?}",
        losses_of(&out, "loss.format.patterns")
    );
    let field = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "command.when")
        .expect("the formatted field");
    assert_eq!(
        field
            .format
            .as_ref()
            .expect("the format is attached")
            .pattern,
        "ddd d MMMM yyyy"
    );
}

#[test]
fn rich_text_paragraphs_carry_spacing_indents_and_inline_fields() {
    // PR2 (docs/FORMAT.md §Runs): the paragraph line spacing and indents and
    // the embedded field reference ride one rich text node; the Crystal run
    // grammar's strikethrough/character spacing close through `RunStyle`.
    let mut first = Paragraph::default();
    first.indent.left_indent = rpt_model::Twips(720); // 12.7mm
    first.indent.first_line_indent = rpt_model::Twips(-360); // -6.35mm
    first.indent.line_spacing = rpt_model::LineSpacing {
        spacing_type: rpt_model::LineSpacingType::Multiple,
        raw: 0x0001_8000, // 1.5
    };
    let mut second = Paragraph::default();
    second.indent.line_spacing = rpt_model::LineSpacing {
        spacing_type: rpt_model::LineSpacingType::Exact,
        raw: 240, // 4.233mm
    };
    let mut styled = lit("Hello ");
    styled.font = Some(rpt_model::Font {
        name: "Arial".to_string(),
        size_pt: 10.0,
        strikethrough: true,
        ..rpt_model::Font::default()
    });
    styled.character_spacing = rpt_model::Twips(40); // 0.706mm

    let object = object(
        "Text1",
        ReportObjectKind::Text(TextObject {
            paragraphs: vec![
                Paragraph {
                    runs: vec![styled, fref("Command.name")],
                    indent: first.indent,
                },
                Paragraph {
                    runs: vec![lit("Exact")],
                    indent: second.indent,
                },
            ],
            ..TextObject::default()
        }),
    );
    let out = import(&report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object],
    )]));
    common::validate(&out.ir);
    assert!(
        losses_of(&out, "loss.kind.rich-text").is_empty(),
        "{:?}",
        losses_of(&out, "loss.kind.rich-text")
    );

    let node = out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap()
        .iter()
        .find(|node| node.runs.is_some())
        .expect("one rich text node");
    let runs = node.runs.as_ref().unwrap();
    assert_eq!(runs.len(), 4, "{runs:?}");
    let paragraph = runs[0].paragraph.as_ref().expect("first paragraph");
    assert_eq!(paragraph.line_spacing.as_ref().unwrap().multiple, Some(1.5));
    let indent = paragraph.indent.as_ref().unwrap();
    assert_eq!(indent.left.as_ref().unwrap().as_f64(), 12.7);
    assert_eq!(indent.first_line.as_ref().unwrap().as_f64(), -6.4);
    let style = runs[0].style.as_ref().expect("run style");
    assert_eq!(style.font_family.as_deref(), Some("Arial"));
    assert_eq!(style.strike, Some(true));
    assert_eq!(style.letter_spacing, Some(0.7));
    assert_eq!(runs[1].field_path.as_deref(), Some("command.name"));
    // The break marker carries no paragraph; the second paragraph's exact
    // pitch rides the first run after it.
    assert_eq!(runs[2].text, "\n");
    assert!(runs[2].paragraph.is_none());
    assert_eq!(
        runs[3]
            .paragraph
            .as_ref()
            .unwrap()
            .line_spacing
            .as_ref()
            .unwrap()
            .exact
            .as_ref()
            .unwrap()
            .as_f64(),
        4.2
    );
}

#[test]
fn text_embedded_fields_stay_in_one_rich_node() {
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![text_object(
            "Text1",
            vec![lit("Hello "), fref("Command.name"), lit("!")],
        )],
    )]);
    let out = import(&r);

    let detail = out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap();
    // PR2: the literal runs and the dynamic value keep the paragraph flow —
    // one rich text node, never a field/text node sequence.
    assert_eq!(detail.len(), 1);
    assert_eq!(detail[0].kind, NodeKind::Text);
    let runs = detail[0].runs.as_ref().expect("one rich text node");
    assert_eq!(runs.len(), 3);
    assert_eq!(runs[0].text, "Hello ");
    assert_eq!(runs[1].field_path.as_deref(), Some("command.name"));
    assert!(runs[1].text.is_empty());
    assert_eq!(runs[2].text, "!");
    // No `loss.kind.rich-text` row survives: the construct executes inline.
    assert!(losses_of(&out, "loss.kind.rich-text").is_empty());

    assert!(out.ir.fields.iter().any(|f| f.path == "command.name"));
}

#[test]
fn formula_object_binds_to_prefixed_path() {
    // D018 / CE4: a formula definition with an empty body is a malformed
    // source — the import fails with a precise code and produces nothing.
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![field_object(
            "Field1",
            "{@Total}",
            FieldRefKind::Formula,
            FieldValueType::Unknown,
        )],
    )]);
    let error = import_crystal(&r, &opts()).expect_err("an empty formula body fails the import");
    assert_eq!(error.code, "decode.construct-incomplete");
    assert_eq!(error.source_ref, "Field1");
}

#[test]
fn page_setup_snaps_to_preset() {
    let mut r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![text_object("Label1", vec![lit("orders")])],
    )]);
    r.print_options.content_width = rpt_model::Twips(10205);
    r.print_options.content_height = rpt_model::Twips(14570);
    r.print_options.margins = rpt_model::PageMargins {
        left: rpt_model::Twips(850),
        right: rpt_model::Twips(850),
        top: rpt_model::Twips(1134),
        bottom: rpt_model::Twips(1134),
    };
    let out = import(&r);

    assert_eq!(out.ir.page_setup.size, PageSize::Preset(PresetSize::A4));
    assert_eq!(out.ir.page_setup.margins.top.as_f64(), 20.0);
    assert_eq!(out.ir.page_setup.margins.left.as_f64(), 15.0);
}

#[test]
fn layout_behavior_tokens_lower_into_the_closed_style_struct() {
    // PR3 (docs/FORMAT.md §Layout behavior tokens): rotation, grow-to-fit,
    // drop shadow and the rounded box lower into the closed style struct; no
    // style-map or geometry row survives.
    let mut rotated = text_object("Rotated1", vec![lit("sideways")]);
    rotated.format.text_rotation = rpt_model::TextRotationAngle::Rotate90;
    rotated.border.has_drop_shadow = true;
    let mut grow = field_object(
        "Grow1",
        "{Command.name}",
        FieldRefKind::DatabaseField,
        FieldValueType::String,
    );
    grow.format.can_grow = true;
    let boxed = object(
        "Box1",
        ReportObjectKind::Box(rpt_model::BoxShape {
            corner_ellipse_width: rpt_model::Twips(375),
            corner_ellipse_height: rpt_model::Twips(375),
            ..rpt_model::BoxShape::default()
        }),
    );
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![rotated, grow, boxed],
    )]);
    let out = import(&r);

    assert!(
        losses_of(&out, "loss.style.map").is_empty(),
        "{:?}",
        losses_of(&out, "loss.style.map")
    );
    assert!(
        losses_of(&out, "loss.geometry.shapes").is_empty(),
        "{:?}",
        losses_of(&out, "loss.geometry.shapes")
    );

    let nodes = common::nodes(&out.ir);
    let rotated = nodes
        .iter()
        .find(|node| node.id.as_str() == "Rotated1")
        .expect("the rotated text lowers");
    let style = rotated.style_hints.as_ref().expect("the style struct");
    assert_eq!(style.text_rotation, Some(90));
    assert_eq!(style.drop_shadow, Some(true));

    let grow = nodes
        .iter()
        .find(|node| node.id.as_str() == "Grow1")
        .expect("the growable field lowers");
    assert_eq!(
        grow.style_hints.as_ref().and_then(|style| style.can_grow),
        Some(true)
    );

    let boxed = nodes
        .iter()
        .find(|node| node.id.as_str() == "Box1")
        .expect("the box lowers");
    assert_eq!(
        boxed
            .style_hints
            .as_ref()
            .and_then(|style| style.corner_radius),
        Some(6.6),
        "375 twips is 6.6 mm at the IR precision"
    );
}

#[test]
fn page_setup_uses_the_declared_paper_when_the_content_box_is_empty() {
    // Older typed-DataSet-era reports store paper A4 and margins but leave the
    // content box at zero; the declared paper is authoritative (deriving the
    // page from content + margins alone synthesized a page smaller than its
    // own margins and failed validation).
    let mut r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![text_object("Label1", vec![lit("orders")])],
    )]);
    r.print_options.paper_size = rpt_model::PaperSize::PaperA4;
    r.print_options.content_width = rpt_model::Twips(0);
    r.print_options.content_height = rpt_model::Twips(0);
    r.print_options.margins = rpt_model::PageMargins {
        left: rpt_model::Twips(360),
        right: rpt_model::Twips(360),
        top: rpt_model::Twips(360),
        bottom: rpt_model::Twips(360),
    };
    let out = import(&r);

    assert_eq!(out.ir.page_setup.size, PageSize::Preset(PresetSize::A4));
    assert_eq!(out.ir.page_setup.margins.left.as_f64(), 6.4);
}

#[test]
fn unsupported_objects_are_reported() {
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            object(
                "Picture1",
                ReportObjectKind::Picture(rpt_model::PictureObject::default()),
            ),
            object(
                "Picture2",
                ReportObjectKind::Picture(rpt_model::PictureObject {
                    // A payload with no recognizable image magic: sniffed to
                    // `Unknown`, whose media type is not `image/*` — the
                    // Open row (metafiles keep theirs as assets).
                    data: vec![0x12, 0x34, 0x56, 0x78],
                    ..rpt_model::PictureObject::default()
                }),
            ),
            object(
                "Line1",
                ReportObjectKind::Line(rpt_model::LineShape::default()),
            ),
        ],
    )]);
    let out = import(&r);

    // WP9 (docs/FORMAT.md §Images): an empty picture payload is a placement
    // without data — the image node lowers (empty box), no row.
    let detail = out.ir.document.children.as_ref().unwrap();
    let images: Vec<_> = detail[0]
        .children
        .as_ref()
        .unwrap()
        .iter()
        .filter(|n| n.kind == NodeKind::Image)
        .collect();
    assert_eq!(images.len(), 1);
    assert!(images[0].image.is_none());
    // The only `loss.kind.image` row is Picture2's non-image payload; the
    // empty-picture placement carries no row at all.
    let rows = losses_of(&out, "loss.kind.image");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].source_ref, "Picture2");

    // A non-image payload (metafile/object) keeps the Open row with the hash.
    let rows = losses_of(&out, "loss.kind.image");
    assert!(
        rows.iter()
            .any(|e| e.source_ref == "Picture2"
                && e.payload.as_deref().is_some_and(|p| p.len() == 64)),
        "{rows:?}"
    );
    let shapes = losses_of(&out, "loss.geometry.shapes");
    assert!(
        shapes.is_empty(),
        "a line lowers to a bordered frame (WP3 closure), no row: {shapes:?}"
    );
    let line = detail[0]
        .children
        .as_ref()
        .unwrap()
        .iter()
        .find(|n| n.id.as_str() == "Line1")
        .expect("the line lowers to a text node");
    assert_eq!(line.kind, NodeKind::Text);
    assert_eq!(line.text.as_deref(), Some(""));
    let border = line
        .style_hints
        .as_ref()
        .and_then(|s| s.border_top.as_ref())
        .expect("the horizontal line carries a top border");
    assert_eq!(border.style, Some(rpt_core::BorderLineStyle::Solid));
}

#[test]
fn suppressed_areas_are_skipped() {
    let mut suppressed = area(
        AreaSectionKind::ReportHeader,
        "Report Header",
        vec![text_object("Title1", vec![lit("Hidden")])],
    );
    suppressed.format = AreaFormat {
        base: SectionAreaFormatBase {
            suppress: true,
            ..SectionAreaFormatBase::default()
        },
        ..AreaFormat::default()
    };
    let r = report(vec![suppressed]);
    // Every area is suppressed, so the report has no printable body: the
    // import fails with the precise empty-body code (D018 / CE4).
    let error = import_crystal(&r, &opts()).expect_err("a fully suppressed report has no body");
    assert_eq!(error.code, "import.empty-body");
}

#[test]
fn page_header_keeps_role_with_per_object_losses() {
    let r = report(vec![area(
        AreaSectionKind::PageHeader,
        "Page Header",
        vec![
            text_object("Title1", vec![lit("Hello")]),
            object(
                "Picture1",
                ReportObjectKind::Picture(rpt_model::PictureObject::default()),
            ),
        ],
    )]);
    let out = import(&r);
    assert!(out.ir.page_setup.running_header.is_none());
    let children = out.ir.document.children.as_ref().unwrap();
    assert_eq!(children.len(), 1);
    // The page band keeps the pageHeader role: the paginator stamps it on
    // every page (per-object losses replace the band flip).
    assert_eq!(children[0].role, Some(rpt_core::v2::Role::PageHeader));
    let section_children = children[0].children.as_ref().unwrap();
    // WP9: the picture lowers to an image node (placement without data).
    assert_eq!(section_children.len(), 2);
    assert_eq!(section_children[0].kind, NodeKind::Text);
    assert_eq!(section_children[1].kind, NodeKind::Image);
    assert!(losses_of(&out, "loss.kind.image").is_empty());
    assert!(losses_of(&out, "loss.band.page-mixed").is_empty());
}

#[test]
fn page_number_field_object_sets_show_page_numbers() {
    let r = report(vec![area(
        AreaSectionKind::PageFooter,
        "Page Footer",
        vec![field_object(
            "PageNumber1",
            "{Page Number}",
            FieldRefKind::Special,
            FieldValueType::Unknown,
        )],
    )]);
    let out = import(&r);
    // WP6 Pagina: the special becomes a {page} template text node; the
    // bool sink is dead (importers never write showPageNumbers).
    assert_eq!(out.ir.page_setup.show_page_numbers, None);
    fn has_page_token(node: &rpt_core::v2::Node) -> bool {
        node.text.as_deref() == Some("{page} / {pages}")
            || node
                .children
                .as_ref()
                .map(|cs| cs.iter().any(has_page_token))
                .unwrap_or(false)
    }
    assert!(
        out.ir
            .document
            .children
            .as_ref()
            .unwrap()
            .iter()
            .any(has_page_token)
    );
    assert!(
        out.ir.losses.is_empty()
            || out
                .ir
                .losses
                .iter()
                .all(|e| e.catalog_id != "loss.formula.print-state")
    );
}

#[test]
fn summary_object_lowers_to_a_total() {
    let mut r = report(vec![area(
        AreaSectionKind::ReportFooter,
        "Report Footer",
        vec![field_object(
            "Sum1",
            "Sum ({Orders.Order Amount})",
            FieldRefKind::Summary,
            FieldValueType::Unknown,
        )],
    )]);
    r.database.tables.push(rpt_model::Table {
        name: "ORDERS".to_string(),
        alias: "Orders".to_string(),
        data_fields: vec![rpt_model::DbFieldDef {
            name: "Order Amount".to_string(),
            value_type: FieldValueType::Number,
            ..rpt_model::DbFieldDef::default()
        }],
        ..rpt_model::Table::default()
    });
    let out = import(&r);
    // D014 / WP4: the whole-formula summary lowers into totals[] — the node
    // is a display node with **no** binding and no ledger row.
    assert!(losses_of(&out, "loss.total.summary").is_empty());
    assert_eq!(out.ir.totals.len(), 1);
    let total = &out.ir.totals[0];
    assert_eq!(total.kind, rpt_core::TotalKind::Sum);
    assert_eq!(total.field_path, "Orders.Order Amount");
    assert_eq!(total.scope, rpt_core::TotalScope::Report);
    let display = common::total_displays(&out.ir, &total.id)[0].id.as_str();
    assert!(common::node_by_id(&out.ir, display).unwrap().data.is_none());
    let mut stack: Vec<&rpt_core::v2::Node> = vec![&out.ir.document];
    let mut found = false;
    while let Some(node) = stack.pop() {
        if node.id.as_str() == display && node.kind == NodeKind::Field {
            found = true;
        }
        stack.extend(node.children.iter().flatten());
    }
    assert!(found, "display node {display} must be in the document");
}

#[test]
fn summary_in_detail_keeps_its_open_row() {
    let mut r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![field_object(
            "Sum1",
            "Sum ({Orders.Order Amount})",
            FieldRefKind::Summary,
            FieldValueType::Unknown,
        )],
    )]);
    r.database.tables.push(rpt_model::Table {
        name: "ORDERS".to_string(),
        alias: "Orders".to_string(),
        data_fields: vec![rpt_model::DbFieldDef {
            name: "Order Amount".to_string(),
            value_type: FieldValueType::Number,
            ..rpt_model::DbFieldDef::default()
        }],
        ..rpt_model::Table::default()
    });
    let out = import(&r);
    // A summary inside the detail band prints the running value per record:
    // the evaluation-time semantics have no total yet, so the row stays Open
    // with the source payload (and the node keeps its field binding).
    let summaries = losses_of(&out, "loss.total.summary");
    assert!(
        summaries.iter().any(|e| e.source_ref == "Sum1"
            && e.payload.as_deref() == Some("Sum ({Orders.Order Amount})")),
        "{summaries:?}"
    );
    assert!(out.ir.totals.is_empty());
}

#[test]
fn ce3_blob_field_and_group_options_lower() {
    let text = |name: &str, text: &str| ReportObject {
        name: name.to_string(),
        kind: ReportObjectKind::Text(TextObject {
            paragraphs: vec![Paragraph {
                runs: vec![TextRun {
                    text: text.to_string(),
                    ..TextRun::default()
                }],
                ..Paragraph::default()
            }],
            ..TextObject::default()
        }),
        ..ReportObject::default()
    };
    let area = |kind: AreaSectionKind, name: &str, objects: Vec<ReportObject>| Area {
        kind,
        name: name.to_string(),
        sections: vec![Section {
            kind,
            name: name.to_string(),
            objects,
            ..Section::default()
        }],
        ..Area::default()
    };
    let mut report = Report {
        report_definition: ReportDefinition {
            areas: vec![
                area(
                    AreaSectionKind::GroupHeader,
                    "Group Header 1",
                    vec![text("GroupTitle", "Group")],
                ),
                area(
                    AreaSectionKind::Detail,
                    "Details",
                    vec![
                        text("Name", "x"),
                        ReportObject {
                            name: "Photo".to_string(),
                            kind: ReportObjectKind::BlobField(BlobFieldObject {
                                data_source: "{Command.photo}".to_string(),
                            }),
                            ..ReportObject::default()
                        },
                    ],
                ),
            ],
            ..ReportDefinition::default()
        },
        database: Database {
            tables: vec![Table {
                name: "ORDERS".to_string(),
                alias: "Command".to_string(),
                data_fields: vec![DbFieldDef {
                    name: "photo".to_string(),
                    value_type: FieldValueType::String,
                    ..DbFieldDef::default()
                }],
                ..Table::default()
            }],
            ..Database::default()
        },
        data_definition: rpt_model::DataDefinition {
            field_definitions: vec![db_def("Command", "photo", FieldValueType::String)],
            ..rpt_model::DataDefinition::default()
        },
        ..Report::default()
    };
    report.data_definition.groups.push(Group {
        condition_field: "Command.photo".to_string(),
        area_format: GroupAreaFormat {
            keep_group_together: true,
            repeat_group_header: true,
            visible_groups_per_page: 2,
        },
        ..Group::default()
    });
    let out = import(&report);
    common::validate(&out.ir);
    assert!(
        losses_of(&out, "loss.group.options").is_empty(),
        "{:?}",
        out.ir.losses
    );
    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.groups.len(), 1, "{:?}", common::repeats(&out.ir));
    assert_eq!(repeat.groups[0].keep_together, Some(true));
    assert_eq!(repeat.groups[0].visible_groups_per_page, Some(2));
    let mut image_path = None;
    out.ir.document.for_each_node(&mut |node| {
        if node.id.as_str() == "Photo" {
            image_path = node.image.as_ref().and_then(|image| image.path.clone());
        }
    });
    assert_eq!(image_path.as_deref(), Some("Command.photo"));
}

// ── PR5: group periods and conditional styles ──────────────────────────────

fn date_group_report(condition: GroupCondition) -> Report {
    let mut report = report(vec![
        area(
            AreaSectionKind::GroupHeader,
            "Group Header 1",
            vec![text_object("GroupLbl", vec![lit("Group")])],
        ),
        area(
            AreaSectionKind::Detail,
            "Details",
            vec![field_object(
                "Day",
                "{Command.date}",
                FieldRefKind::DatabaseField,
                FieldValueType::DateTime,
            )],
        ),
    ]);
    report.database.tables[0].data_fields.push(DbFieldDef {
        name: "date".to_string(),
        value_type: FieldValueType::DateTime,
        ..DbFieldDef::default()
    });
    report.data_definition.field_definitions.push(db_def(
        "Command",
        "date",
        FieldValueType::DateTime,
    ));
    report.data_definition.groups.push(Group {
        condition_field: "Command.date".to_string(),
        date_condition: Some(condition),
        ..Group::default()
    });
    report
}

#[test]
fn crystal_period_groups_lower_to_the_closed_week_month_quarter_year_set() {
    use rpt_core::v2::GroupPeriod;
    for (condition, period) in [
        (GroupCondition::Weekly, GroupPeriod::Week),
        (GroupCondition::Monthly, GroupPeriod::Month),
        (GroupCondition::Quarterly, GroupPeriod::Quarter),
        (GroupCondition::Annually, GroupPeriod::Year),
        (GroupCondition::Daily, GroupPeriod::Day),
    ] {
        let out = import(&date_group_report(condition));
        common::validate(&out.ir);
        assert!(
            losses_of(&out, "loss.group.key").is_empty(),
            "{condition:?}: {:?}",
            out.ir.losses
        );
        let repeat = common::first_repeat(&out.ir).expect("detail repeat");
        assert_eq!(repeat.groups.len(), 1);
        assert_eq!(repeat.groups[0].period, Some(period), "{condition:?}");
    }
}

#[test]
fn a_period_group_without_a_detail_band_lowers_to_a_group_only_repeat() {
    let mut report = report(vec![
        area(
            AreaSectionKind::GroupHeader,
            "Group Header 1",
            vec![text_object("GroupLbl", vec![lit("Group")])],
        ),
        area(
            AreaSectionKind::GroupFooter,
            "Group Footer 1",
            vec![text_object("GroupFoot", vec![lit("End")])],
        ),
    ]);
    report.data_definition.groups.push(Group {
        condition_field: "Command.name".to_string(),
        ..Group::default()
    });
    let out = import(&report);
    common::validate(&out.ir);
    assert!(
        losses_of(&out, "loss.group.key").is_empty(),
        "{:?}",
        out.ir.losses
    );
    let repeat_node = common::nodes(&out.ir)
        .into_iter()
        .find(|node| node.kind == NodeKind::Repeat)
        .expect("the group-only repeat lowers");
    assert!(
        repeat_node.children.as_ref().is_none_or(Vec::is_empty),
        "the group-only repeat has no row children"
    );
    let repeat = repeat_node.repeat.as_ref().expect("repeat spec");
    assert_eq!(repeat.groups.len(), 1);
    assert!(repeat.groups[0].header.is_some());
    assert!(repeat.groups[0].footer.is_some());
}

#[test]
fn a_period_group_on_a_non_date_field_fails_the_import() {
    let mut report = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![field_object(
            "Name",
            "{Command.name}",
            FieldRefKind::DatabaseField,
            FieldValueType::String,
        )],
    )]);
    report.data_definition.groups.push(Group {
        condition_field: "Command.name".to_string(),
        date_condition: Some(GroupCondition::Monthly),
        ..Group::default()
    });
    let error = import_crystal(&report, &opts()).expect_err("a non-date period key fails");
    assert_eq!(error.code, "import.group-period");
    assert!(error.message.contains("Command.name"), "{error:?}");
}

#[test]
fn a_conditional_back_color_lowers_to_a_style_when_rule() {
    let mut boxed = object(
        "Box3",
        ReportObjectKind::Box(rpt_model::BoxShape::default()),
    );
    boxed.border.condition_formulas = vec![(
        "Back_Color".to_string(),
        "IF (RecordNumber Mod 2 = 0) THEN\r\nColor (240, 240, 240)\r\nELSE\r\ncrNoColor"
            .to_string(),
    )];
    let report = report(vec![area(AreaSectionKind::Detail, "Details", vec![boxed])]);
    let out = import(&report);
    common::validate(&out.ir);
    assert!(
        losses_of(&out, "loss.style.conditional").is_empty(),
        "{:?}",
        out.ir.losses
    );
    let node = common::node_by_id(&out.ir, "Box3").expect("the box lowers");
    assert_eq!(node.style_when.len(), 1, "{:?}", node.style_when);
    assert_eq!(
        node.style_when[0].style.background.as_deref(),
        Some("#f0f0f0")
    );
    assert!(
        node.style_when[0]
            .condition
            .source
            .contains("record_number"),
        "{}",
        node.style_when[0].condition.source
    );
}

#[test]
fn a_display_string_formula_lowers_to_the_field_value_expression() {
    let mut field = field_object(
        "Displayed",
        "{Command.qty}",
        FieldRefKind::DatabaseField,
        FieldValueType::Number,
    );
    field.format.condition_formulas = vec![(
        "Display_String".to_string(),
        "if CStr({Command.qty}) = \"0\" then \"zero\" else CStr({Command.qty})".to_string(),
    )];
    let report = report(vec![area(AreaSectionKind::Detail, "Details", vec![field])]);
    let out = import(&report);
    common::validate(&out.ir);
    assert!(
        losses_of(&out, "loss.style.conditional").is_empty(),
        "{:?}",
        out.ir.losses
    );
    let node = common::node_by_id(&out.ir, "Displayed").expect("the field lowers");
    let expr = node
        .data
        .as_ref()
        .and_then(|data| data.expr.as_ref())
        .expect("the display formula replaces the binding");
    assert!(expr.source.contains("if"), "{}", expr.source);
    assert!(expr.source.contains("zero"), "{}", expr.source);
}

#[test]
fn an_unmapped_conditional_formula_keeps_its_row() {
    let mut text = text_object("Styled", vec![lit("text")]);
    text.format.condition_formulas = vec![("Font_Style".to_string(), "1".to_string())];
    let report = report(vec![area(AreaSectionKind::Detail, "Details", vec![text])]);
    let out = import(&report);
    common::validate(&out.ir);
    let rows = losses_of(&out, "loss.style.conditional");
    assert_eq!(rows.len(), 1, "{:?}", out.ir.losses);
    assert_eq!(rows[0].payload.as_deref(), Some("Font_Style=1"));
}

// ── PR5: graphic-location pictures are data-less placements, no row ────────

fn tiny_png() -> Vec<u8> {
    rpt_core::b64::decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
    )
    .expect("the PNG fixture decodes")
}

#[test]
fn mixed_case_table_column_refs_are_scope_aware() {
    // Crystal resolves table aliases/names and column names case-insensitively,
    // but the binding form is scope-aware: repeat-scoped bands use the loop
    // alias (`command.name`), page/report-scope bands use the declared model
    // root (`Command.name`). Both share one catalog entry whose modelPath keeps
    // the declared case.
    let mut r = report(vec![
        area(
            AreaSectionKind::PageHeader,
            "Page Header",
            vec![
                field_object(
                    "HeaderName",
                    "{command.NAME}",
                    FieldRefKind::DatabaseField,
                    FieldValueType::String,
                ),
                field_object_with_format(
                    "HeaderAmount",
                    "{COMMAND.amount}",
                    FieldValueType::Number,
                    Some(rpt_model::FieldFormat {
                        numeric: NumericFieldFormat {
                            decimal_places: 0,
                            ..NumericFieldFormat::default()
                        },
                        ..rpt_model::FieldFormat::default()
                    }),
                ),
                text_object("HeaderLabel", vec![fref("orders.NAME")]),
            ],
        ),
        area(
            AreaSectionKind::Detail,
            "Details",
            vec![
                field_object(
                    "DetailName",
                    "{command.NAME}",
                    FieldRefKind::DatabaseField,
                    FieldValueType::String,
                ),
                text_object("DetailLabel", vec![fref("ORDERS.name")]),
            ],
        ),
        area(
            AreaSectionKind::ReportFooter,
            "Report Footer",
            vec![field_object(
                "FooterName",
                "{COMMAND.NAME}",
                FieldRefKind::DatabaseField,
                FieldValueType::String,
            )],
        ),
    ]);
    r.database.tables[0]
        .data_fields
        .push(rpt_model::DbFieldDef {
            name: "Amount".to_string(),
            value_type: FieldValueType::Number,
            ..rpt_model::DbFieldDef::default()
        });
    r.data_definition
        .field_definitions
        .push(db_def("Command", "Amount", FieldValueType::Number));

    let out = import(&r);
    common::validate(&out.ir);

    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.collection_path, "Command");
    assert_eq!(repeat.alias, "command");

    assert_eq!(
        common::node_data_path(&out.ir, "DetailName"),
        Some("command.name")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "HeaderName"),
        Some("Command.name")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "HeaderAmount"),
        Some("Command.Amount")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "FooterName"),
        Some("Command.name")
    );

    // Inline text references resolve case-insensitively too: the page header
    // (table-name head `orders`) binds the model root, the detail band the
    // loop alias. Exact-case assertions catch any wrong-case regression.
    let mut run_paths: Vec<&str> = all_runs(&out.ir)
        .into_iter()
        .filter_map(|run| run.field_path.as_deref())
        .collect();
    run_paths.sort_unstable();
    assert_eq!(run_paths, vec!["Command.name", "command.name"]);

    // The catalog exposes exact bindable paths for each scope: the canonical
    // root entry (report/root scope) and the alias entry (repeat scope), both
    // sharing the same sourceId/modelPath; paths remain unique.
    let mut catalog_paths: Vec<&str> = out
        .ir
        .fields
        .iter()
        .map(|field| field.path.as_str())
        .collect();
    catalog_paths.sort_unstable();
    assert_eq!(
        catalog_paths,
        vec![
            "@Total",
            "Command.Amount",
            "Command.name",
            "Command.qty",
            "command.name",
        ]
    );
    let root_name = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "Command.name")
        .expect("root-scope name entry");
    assert_eq!(root_name.source_id.as_deref(), Some("Command"));
    assert_eq!(root_name.model_path.as_deref(), Some("Command.name"));
    let alias_name = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "command.name")
        .expect("repeat-scope name entry");
    assert_eq!(alias_name.source_id.as_deref(), Some("Command"));
    assert_eq!(alias_name.model_path.as_deref(), Some("Command.name"));

    // The declared mixed-case column canonicalizes its case everywhere, and
    // the page-header display format attaches through the root-case binding.
    let amount = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "Command.Amount")
        .expect("the declared mixed-case column is catalogued");
    assert_eq!(amount.source_id.as_deref(), Some("Command"));
    assert_eq!(amount.model_path.as_deref(), Some("Command.Amount"));
    assert!(
        amount.format.is_some(),
        "attach_format resolves the page-header binding to the catalog field"
    );
    assert!(losses_of(&out, "loss.format.patterns").is_empty());
    assert!(
        out.ir
            .fields
            .iter()
            .all(|field| field.path != "command.Amount"
                && field.path != "command.NAME"
                && field.path != "command.amount"),
        "{:?}",
        out.ir.fields
    );
}

#[test]
fn declared_source_id_case_is_preserved_for_table_refs() {
    // A declared source id with mixed case stays the model root (`Command.name`
    // outside repeat scope); the loop alias stays lowercase; columns resolve
    // case-insensitively to the declared column case.
    let r = Report {
        report_definition: ReportDefinition {
            areas: vec![
                area(
                    AreaSectionKind::ReportHeader,
                    "Report Header",
                    vec![text_object("Title", vec![fref("NOLOVEICOLI.targa")])],
                ),
                area(
                    AreaSectionKind::PageHeader,
                    "Page Header",
                    vec![field_object(
                        "HeaderTarga",
                        "{SP_NOLOVEICOLO_DETTAGLIO.targa}",
                        FieldRefKind::DatabaseField,
                        FieldValueType::String,
                    )],
                ),
                area(
                    AreaSectionKind::Detail,
                    "Details",
                    vec![field_object(
                        "DetailTarga",
                        "{sp_noloveicolo_dettaglio.TARGA}",
                        FieldRefKind::DatabaseField,
                        FieldValueType::String,
                    )],
                ),
            ],
            ..ReportDefinition::default()
        },
        database: Database {
            tables: vec![Table {
                name: "NoloVeicoli".to_string(),
                alias: "sp_NoloVeicolo_Dettaglio".to_string(),
                data_fields: vec![rpt_model::DbFieldDef {
                    name: "Targa".to_string(),
                    value_type: FieldValueType::String,
                    ..rpt_model::DbFieldDef::default()
                }],
                ..Table::default()
            }],
            ..Database::default()
        },
        data_definition: rpt_model::DataDefinition {
            field_definitions: vec![db_def(
                "sp_NoloVeicolo_Dettaglio",
                "Targa",
                FieldValueType::String,
            )],
            ..rpt_model::DataDefinition::default()
        },
        ..Report::default()
    };

    let out = import(&r);
    common::validate(&out.ir);

    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.collection_path, "sp_NoloVeicolo_Dettaglio");
    assert_eq!(repeat.alias, "sp_noloveicolo_dettaglio");

    assert_eq!(
        common::node_data_path(&out.ir, "HeaderTarga"),
        Some("sp_NoloVeicolo_Dettaglio.Targa")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "DetailTarga"),
        Some("sp_noloveicolo_dettaglio.Targa")
    );
    let run_paths: Vec<&str> = all_runs(&out.ir)
        .into_iter()
        .filter_map(|run| run.field_path.as_deref())
        .collect();
    assert_eq!(run_paths, vec!["sp_NoloVeicolo_Dettaglio.Targa"]);

    let mut paths: Vec<&str> = out
        .ir
        .fields
        .iter()
        .map(|field| field.path.as_str())
        .collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        vec![
            "sp_NoloVeicolo_Dettaglio.Targa",
            "sp_noloveicolo_dettaglio.Targa",
        ]
    );
    let root_entry = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "sp_NoloVeicolo_Dettaglio.Targa")
        .expect("root-scope entry");
    assert_eq!(
        root_entry.source_id.as_deref(),
        Some("sp_NoloVeicolo_Dettaglio")
    );
    assert_eq!(
        root_entry.model_path.as_deref(),
        Some("sp_NoloVeicolo_Dettaglio.Targa")
    );
    let alias_entry = out
        .ir
        .fields
        .iter()
        .find(|field| field.path == "sp_noloveicolo_dettaglio.Targa")
        .expect("repeat-scope alias entry");
    assert_eq!(
        alias_entry.source_id.as_deref(),
        Some("sp_NoloVeicolo_Dettaglio")
    );
    assert_eq!(
        alias_entry.model_path.as_deref(),
        Some("sp_NoloVeicolo_Dettaglio.Targa")
    );

    let source = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "sp_NoloVeicolo_Dettaglio")
        .expect("the declared table source");
    assert_eq!(
        source.model.as_ref().expect("model").root.name,
        "sp_NoloVeicolo_Dettaglio"
    );
}

#[test]
fn case_insensitive_table_and_column_resolution_is_exact_first_and_unique() {
    // Case-only aliases are distinct sources, never collapsed: exact alias
    // matches win, and a case-insensitive reference that names both aliases (or
    // two columns differing only by case) stays unresolved instead of binding
    // to the first match.
    let r = Report {
        report_definition: ReportDefinition {
            areas: vec![area(
                AreaSectionKind::Detail,
                "Details",
                vec![
                    field_object(
                        "ExactName",
                        "{Command.Name}",
                        FieldRefKind::DatabaseField,
                        FieldValueType::String,
                    ),
                    field_object(
                        "ExactUpper",
                        "{Command.NAME}",
                        FieldRefKind::DatabaseField,
                        FieldValueType::String,
                    ),
                    field_object(
                        "OtherAlias",
                        "{command.Name}",
                        FieldRefKind::DatabaseField,
                        FieldValueType::Number,
                    ),
                    field_object(
                        "UniqueColumn",
                        "{command.qty}",
                        FieldRefKind::DatabaseField,
                        FieldValueType::Number,
                    ),
                    field_object(
                        "AmbiguousHead",
                        "{COMMAND.Name}",
                        FieldRefKind::DatabaseField,
                        FieldValueType::String,
                    ),
                    field_object(
                        "AmbiguousColumn",
                        "{Command.name}",
                        FieldRefKind::DatabaseField,
                        FieldValueType::String,
                    ),
                ],
            )],
            ..ReportDefinition::default()
        },
        database: Database {
            tables: vec![
                Table {
                    name: "Alpha".to_string(),
                    alias: "Command".to_string(),
                    data_fields: vec![
                        DbFieldDef {
                            name: "Name".to_string(),
                            value_type: FieldValueType::String,
                            ..DbFieldDef::default()
                        },
                        DbFieldDef {
                            name: "NAME".to_string(),
                            value_type: FieldValueType::String,
                            ..DbFieldDef::default()
                        },
                    ],
                    ..Table::default()
                },
                Table {
                    name: "Beta".to_string(),
                    alias: "command".to_string(),
                    data_fields: vec![
                        DbFieldDef {
                            name: "Name".to_string(),
                            value_type: FieldValueType::Number,
                            ..DbFieldDef::default()
                        },
                        DbFieldDef {
                            name: "Qty".to_string(),
                            value_type: FieldValueType::Number,
                            ..DbFieldDef::default()
                        },
                    ],
                    ..Table::default()
                },
            ],
            ..Database::default()
        },
        data_definition: rpt_model::DataDefinition {
            field_definitions: vec![
                db_def("Command", "Name", FieldValueType::String),
                db_def("Command", "NAME", FieldValueType::String),
                db_def("command", "Name", FieldValueType::Number),
                db_def("command", "Qty", FieldValueType::Number),
            ],
            ..rpt_model::DataDefinition::default()
        },
        ..Report::default()
    };

    let out = import(&r);
    common::validate(&out.ir);

    assert_eq!(
        common::node_data_path(&out.ir, "ExactName"),
        Some("command.Name")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "ExactUpper"),
        Some("command.NAME")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "OtherAlias"),
        Some("command2.Name")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "UniqueColumn"),
        Some("command2.Qty")
    );
    // Ambiguous head/column never bind to either candidate.
    assert_eq!(
        common::node_data_path(&out.ir, "AmbiguousHead"),
        Some("COMMAND.Name")
    );
    assert_eq!(
        common::node_data_path(&out.ir, "AmbiguousColumn"),
        Some("Command.name")
    );

    let field = |path: &str| {
        out.ir
            .fields
            .iter()
            .find(|field| field.path == path)
            .unwrap_or_else(|| panic!("catalog field {path} missing: {:?}", out.ir.fields))
    };
    let exact = field("command.Name");
    assert_eq!(exact.source_id.as_deref(), Some("Command"));
    assert_eq!(exact.model_path.as_deref(), Some("Command.Name"));
    let upper = field("command.NAME");
    assert_eq!(upper.source_id.as_deref(), Some("Command"));
    assert_eq!(upper.model_path.as_deref(), Some("Command.NAME"));
    let other = field("command2.Name");
    assert_eq!(other.source_id.as_deref(), Some("command"));
    assert_eq!(other.model_path.as_deref(), Some("command.Name"));
    let qty = field("command2.Qty");
    assert_eq!(qty.source_id.as_deref(), Some("command"));
    assert_eq!(qty.model_path.as_deref(), Some("command.Qty"));

    let ambiguous_head = field("COMMAND.Name");
    assert_eq!(ambiguous_head.source_id, None);
    assert_eq!(ambiguous_head.model_path, None);
    let ambiguous_column = field("Command.name");
    assert_eq!(ambiguous_column.source_id, None);
    assert_eq!(ambiguous_column.model_path, None);
    assert!(
        out.ir
            .fields
            .iter()
            .all(|field| field.path != "command.name"),
        "{:?}",
        out.ir.fields
    );

    // Ambiguity is a typed diagnostic (never a coverage row, never a guess).
    let ambiguous_diags: Vec<_> = out
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "decode.field-ambiguous")
        .collect();
    assert_eq!(ambiguous_diags.len(), 2, "{ambiguous_diags:?}");
    assert!(
        ambiguous_diags
            .iter()
            .all(|diagnostic| diagnostic.severity == rpt_import_core::DiagnosticSeverity::Warning),
        "{ambiguous_diags:?}"
    );
    let head_diag = ambiguous_diags
        .iter()
        .find(|diagnostic| diagnostic.source_ref == "COMMAND.Name")
        .expect("ambiguous table head diagnostic");
    assert!(
        head_diag
            .message
            .contains("ambiguous case-insensitive table head"),
        "{head_diag:?}"
    );
    let column_diag = ambiguous_diags
        .iter()
        .find(|diagnostic| diagnostic.source_ref == "Command.name")
        .expect("ambiguous column diagnostic");
    assert!(
        column_diag
            .message
            .contains("ambiguous case-insensitive column"),
        "{column_diag:?}"
    );
    assert!(
        out.ir
            .losses
            .iter()
            .all(|loss| loss.catalog_id != "decode.field-ambiguous"),
        "{:?}",
        out.ir.losses
    );

    // Both case-only aliases keep their own source model and columns.
    let command_source = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "Command")
        .expect("Command source");
    let command_model = command_source.model.as_ref().expect("Command model");
    assert_eq!(command_model.root.name, "Command");
    let columns: Vec<&str> = command_model
        .root
        .item
        .as_ref()
        .unwrap()
        .children
        .as_ref()
        .unwrap()
        .iter()
        .map(|node| node.name.as_str())
        .collect();
    assert_eq!(columns, vec!["Name", "NAME"]);
    let lower_source = out
        .ir
        .data_sources
        .iter()
        .find(|source| source.id == "command")
        .expect("command source");
    assert_eq!(
        lower_source
            .model
            .as_ref()
            .expect("command model")
            .root
            .name,
        "command"
    );
}

#[test]
fn mixed_case_group_total_and_reset_refs_canonicalize() {
    let mut r = report(vec![
        area(
            AreaSectionKind::ReportHeader,
            "Report Header",
            vec![field_object(
                "FormulaAggregate",
                "{@Fx}",
                FieldRefKind::Formula,
                FieldValueType::Number,
            )],
        ),
        area(
            AreaSectionKind::GroupHeader,
            "Group Header 1",
            vec![text_object("GroupLbl", vec![lit("Group")])],
        ),
        area(
            AreaSectionKind::GroupFooter,
            "Group Footer 1",
            vec![
                field_object(
                    "SumQty",
                    "Sum ({COMMAND.qty})",
                    FieldRefKind::Summary,
                    FieldValueType::Number,
                ),
                field_object(
                    "RunQty",
                    "{#RunQty}",
                    FieldRefKind::RunningTotal,
                    FieldValueType::Number,
                ),
            ],
        ),
        area(
            AreaSectionKind::Detail,
            "Details",
            vec![field_object(
                "DetailName",
                "{COMMAND.name}",
                FieldRefKind::DatabaseField,
                FieldValueType::String,
            )],
        ),
        area(
            AreaSectionKind::ReportFooter,
            "Report Footer",
            vec![field_object(
                "FooterSum",
                "Sum ({command.QTY})",
                FieldRefKind::Summary,
                FieldValueType::Number,
            )],
        ),
    ]);
    r.database.tables[0].data_fields.push(DbFieldDef {
        name: "Region".to_string(),
        value_type: FieldValueType::String,
        ..DbFieldDef::default()
    });
    r.data_definition
        .field_definitions
        .push(db_def("Command", "Region", FieldValueType::String));
    r.data_definition
        .field_definitions
        .push(rpt_model::FieldDef {
            name: "SumQty".to_string(),
            value_type: FieldValueType::Number,
            kind: FieldKindData::Summary(rpt_model::SummaryField {
                operation: rpt_model::SummaryOperation::Sum,
                summarized_field: "COMMAND.QTY".to_string(),
                ..rpt_model::SummaryField::default()
            }),
            ..rpt_model::FieldDef::default()
        });
    r.data_definition
        .field_definitions
        .push(rpt_model::FieldDef {
            name: "RunQty".to_string(),
            value_type: FieldValueType::Number,
            kind: FieldKindData::RunningTotal(rpt_model::RunningTotalField {
                operation: rpt_model::SummaryOperation::Sum,
                summarized_field: "COMMAND.qty".to_string(),
                reset: rpt_model::ResetConditionType::OnChangeOfField,
                on_change_field: "COMMAND.REGION".to_string(),
                ..rpt_model::RunningTotalField::default()
            }),
            ..rpt_model::FieldDef::default()
        });
    r.data_definition
        .field_definitions
        .push(rpt_model::FieldDef {
            name: "Fx".to_string(),
            value_type: FieldValueType::Number,
            kind: FieldKindData::Formula(rpt_model::FormulaField {
                text: rpt_model::Formula("CStr(Sum({COMMAND.QTY}))".to_string()),
                ..rpt_model::FormulaField::default()
            }),
            ..rpt_model::FieldDef::default()
        });
    r.data_definition.groups.push(rpt_model::Group {
        condition_field: "COMMAND.REGION".to_string(),
        ..rpt_model::Group::default()
    });
    // The group-footer summary carries summary_code → the SumQty definition.
    if let Some(ReportObjectKind::Field(field)) = r.report_definition.areas[2].sections[0]
        .objects
        .first_mut()
        .map(|object| &mut object.kind)
    {
        field.summary_code = Some(0);
    }

    let out = import(&r);
    common::validate(&out.ir);

    let repeat = common::first_repeat(&out.ir).expect("detail repeat");
    assert_eq!(repeat.groups.len(), 1);
    assert_eq!(repeat.groups[0].key_path, "Command.Region");

    let group_sum = out
        .ir
        .totals
        .iter()
        .find(|total| {
            total.kind == rpt_core::TotalKind::Sum && total.scope == rpt_core::TotalScope::Group
        })
        .expect("group-scope sum total");
    assert_eq!(group_sum.field_path, "Command.qty");
    assert_eq!(group_sum.reset_on.as_deref(), Some("Command.Region"));

    let running = out
        .ir
        .totals
        .iter()
        .find(|total| total.kind == rpt_core::TotalKind::RunningValue)
        .expect("group-scope running total");
    assert_eq!(running.field_path, "Command.qty");
    assert_eq!(running.scope, rpt_core::TotalScope::Group);
    assert_eq!(running.reset_on.as_deref(), Some("Command.Region"));

    let report_sum = out
        .ir
        .totals
        .iter()
        .find(|total| {
            total.kind == rpt_core::TotalKind::Sum && total.scope == rpt_core::TotalScope::Report
        })
        .expect("report-scope sum total");
    assert_eq!(report_sum.field_path, "Command.qty");
}

#[test]
fn graphic_location_pictures_are_data_less_placements_without_a_row() {
    // Carrier 1: the decoded `location_formula`.
    let swapped = rpt_model::PictureObject {
        location_formula: Some(rpt_model::Formula("{Command.name}".to_string())),
        ..rpt_model::PictureObject::default()
    };
    // Carrier 2: the conditional-format slot only, with static bytes that the
    // runtime formula overrides.
    let condition_only = rpt_model::PictureObject {
        data: tiny_png(),
        ..rpt_model::PictureObject::default()
    };
    let mut condition_object = object("Picture2", ReportObjectKind::Picture(condition_only));
    condition_object.format.condition_formulas =
        vec![("Graphic_Location".to_string(), "{Command.name}".to_string())];
    let report = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![
            object("Picture1", ReportObjectKind::Picture(swapped)),
            condition_object,
        ],
    )]);
    let out = import(&report);
    common::validate(&out.ir);
    // The documented closure (docs/LOSS-MAP.md §19): no ledger row for the
    // placement itself.
    assert!(
        losses_of(&out, "loss.kind.image").is_empty(),
        "{:?}",
        out.ir.losses
    );
    // The placements stay in the document and carry no static asset.
    let images: Vec<_> = common::nodes(&out.ir)
        .into_iter()
        .filter(|node| node.kind == NodeKind::Image)
        .collect();
    assert_eq!(images.len(), 2, "{:?}", images);
    assert!(images.iter().all(|node| node.image.is_none()));
}
