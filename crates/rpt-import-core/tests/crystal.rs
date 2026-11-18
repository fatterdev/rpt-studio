mod common;

use rpt_core::v2::FieldType;
use rpt_core::{NodeKind, PageSize, PresetSize};
use rpt_import_core::{CrystalImportOptions, import_crystal};
use rpt_model::{
    Area, AreaFormat, AreaSectionKind, DbField, FieldDef, FieldKindData, FieldObject, FieldRefKind,
    FieldValueType, FontColor, ObjectFormat, Paragraph, Report, ReportObject, ReportObjectKind,
    Section, SectionAreaFormatBase, SpecialField, TextObject, TextRun,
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
        kind: FieldKindData::Special(SpecialField {
            special_type: st,
            ..SpecialField::default()
        }),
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

    let out = import_crystal(&r, &opts());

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
    assert!(
        footer
            .children
            .as_ref()
            .unwrap()
            .iter()
            .any(|n| n.text.as_deref() == Some("{page} / {pages}"))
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

    let out = import_crystal(&r, &opts());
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

    let out = import_crystal(&r, &opts());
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
    // no loss entry — the nested import's own losses are adopted with provenance.
    assert!(losses_of(&out, "loss.kind.subreport").is_empty());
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
            kind: FieldKindData::Parameter(Box::new(rpt_model::ParameterField::default())),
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

    let out = import_crystal(&r, &opts());
    common::validate(&out.ir);

    // Every `?Pm-…` reference site binds the parent field path.
    let linked: Vec<&str> = common::nodes(&out.ir)
        .into_iter()
        .filter(|node| {
            node.data
                .as_ref()
                .and_then(|data| data.field_path.as_deref())
                == Some("command.id")
        })
        .map(|node| node.id.as_str())
        .collect();
    assert_eq!(linked.len(), 2, "{linked:?}");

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

    let out = import_crystal(&r, &opts());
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
    // its honest Open row with the main field as the payload.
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

    let out = import_crystal(&r, &opts());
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
            kind: FieldKindData::Parameter(Box::new(rpt_model::ParameterField::default())),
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

    let out = import_crystal(&r, &opts());
    common::validate(&out.ir);

    // Both nested `?Pm-Fx` sites (field object, text run) bind the parent
    // formula's lowered script — no fieldPath next to it, no param call.
    let scripts: Vec<&str> = common::data_exprs(&out.ir)
        .into_iter()
        .map(|expr| expr.source.as_str())
        .collect();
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

    let out = import_crystal(&r, &opts());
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
        vec![crosstab_object(
            "Pivot1",
            vec![dimension("Command.region")],
            vec![dimension("Command.quarter")],
        )],
    )]);
    let mut r = r;
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    let out = import_crystal(&r, &opts());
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
        vec![crosstab_object(
            "Pivot1",
            vec![dimension("Command.region"), dimension("Command.city")],
            vec![dimension("Command.quarter")],
        )],
    )]);
    let mut r = r;
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    let out = import_crystal(&r, &opts());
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
        vec![crosstab_object(
            "Pivot1",
            vec![dimension("Command.region")],
            vec![dimension("Command.quarter")],
        )],
    )]);
    let mut r = r;
    r.data_definition
        .field_definitions
        .push(db_def("Command", "amount", FieldValueType::Number));
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Count,
        "Command.amount",
    ));
    let out = import_crystal(&r, &opts());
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
        vec![crosstab_object(
            "Pivot1",
            vec![dimension("Command.region")],
            vec![rpt_model::CrossTabDimension {
                field_ref: "Command.quarter".to_string(),
                period: Some(rpt_model::GroupCondition::Monthly),
                ..rpt_model::CrossTabDimension::default()
            }],
        )],
    )]);
    let mut r = r;
    r.data_definition.field_definitions.push(summary_def(
        rpt_model::SummaryOperation::Sum,
        "Command.amount",
    ));
    let out = import_crystal(&r, &opts());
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
        vec![crosstab_object(
            "Pivot1",
            vec![dimension("Command.region")],
            vec![dimension("Command.quarter")],
        )],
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
    let out = import_crystal(&r, &opts());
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
    let out = import_crystal(&r, &opts());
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
    // ONE consolidated honest row — the payload lists every option the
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
    let out = import_crystal(&r, &opts());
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
        vec![object(
            "Sales1",
            ReportObjectKind::Chart(Box::new(rpt_model::ChartObject {
                data_refs: vec!["Command.amount".to_string()],
                category_refs: vec!["Command.region".to_string()],
                ..rpt_model::ChartObject::default()
            })),
        )],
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
    let out = import_crystal(&r, &opts());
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

    // The Area graph type is outside the closed set: Open with the shape as
    // the payload (the model never widens silently).
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![object(
            "Sales2",
            ReportObjectKind::Chart(Box::new(rpt_model::ChartObject {
                definition: rpt_model::ChartDefinition {
                    graph_type: rpt_model::ChartGraphType::Area,
                    ..rpt_model::ChartDefinition::default()
                },
                ..rpt_model::ChartObject::default()
            })),
        )],
    )]);
    let out = import_crystal(&r, &opts());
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
        vec![object(
            "Sales3",
            ReportObjectKind::Chart(Box::new(rpt_model::ChartObject {
                data_refs: vec!["Command.amount".to_string()],
                category_refs: vec!["Command.region".to_string()],
                ..rpt_model::ChartObject::default()
            })),
        )],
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
    let out = import_crystal(&r, &opts());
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
    let out = import_crystal(&r, &opts());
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
    let r = report(vec![]);
    let out = import_crystal(&r, &opts());

    let paths: Vec<(&str, FieldType)> = out
        .ir
        .fields
        .iter()
        .map(|f| (f.path.as_str(), f.kind.clone()))
        .collect();
    assert_eq!(
        paths,
        vec![
            ("command.name", FieldType::String),
            ("command.qty", FieldType::Number),
            ("@Total", FieldType::Number),
        ]
    );
}

#[test]
fn text_embedded_fields_split_into_nodes() {
    let r = report(vec![area(
        AreaSectionKind::Detail,
        "Details",
        vec![text_object(
            "Text1",
            vec![lit("Hello "), fref("Command.name"), lit("!")],
        )],
    )]);
    let out = import_crystal(&r, &opts());

    let detail = out.ir.document.children.as_ref().unwrap()[0]
        .children
        .as_ref()
        .unwrap();
    assert_eq!(detail.len(), 3);
    assert_eq!(detail[0].kind, NodeKind::Text);
    assert_eq!(detail[0].text.as_deref(), Some("Hello "));
    assert_eq!(detail[1].kind, NodeKind::Field);
    assert_eq!(detail[2].kind, NodeKind::Text);
    assert_eq!(detail[2].text.as_deref(), Some("!"));

    assert_eq!(common::data_nodes(&out.ir).len(), 1);
    assert!(out.ir.fields.iter().any(|f| f.path == "command.name"));
}

#[test]
fn formula_object_binds_to_prefixed_path() {
    // WP5: a formula definition with an empty body is a decode fallback (the
    // node renders the honest placeholder; no `@Total` data field is invented).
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
    let out = import_crystal(&r, &opts());

    assert!(common::data_nodes(&out.ir).is_empty());
    // The formula declaration stays in the field catalog (it is a source
    // definition); only the usage binding is gone.
    assert!(
        out.ir
            .losses
            .iter()
            .any(|l| l.catalog_id == "loss.decode.fallback"
                && l.status == rpt_core::LossStatus::Open)
    );
}

#[test]
fn page_setup_snaps_to_preset() {
    let mut r = report(vec![]);
    r.print_options.content_width = rpt_model::Twips(10205);
    r.print_options.content_height = rpt_model::Twips(14570);
    r.print_options.margins = rpt_model::PageMargins {
        left: rpt_model::Twips(850),
        right: rpt_model::Twips(850),
        top: rpt_model::Twips(1134),
        bottom: rpt_model::Twips(1134),
    };
    let out = import_crystal(&r, &opts());

    assert_eq!(out.ir.page_setup.size, PageSize::Preset(PresetSize::A4));
    assert_eq!(out.ir.page_setup.margins.top.as_f64(), 20.0);
    assert_eq!(out.ir.page_setup.margins.left.as_f64(), 15.0);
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
                    // honest Open row (metafiles keep theirs as assets).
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
    let out = import_crystal(&r, &opts());

    // WP9 (docs/FORMAT.md §Images): an empty picture payload is a placement
    // without data — the image node lowers (honest empty box), no row.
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
    let out = import_crystal(&r, &opts());
    assert!(out.ir.document.children.is_none());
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
    let out = import_crystal(&r, &opts());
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
    let out = import_crystal(&r, &opts());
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
    let out = import_crystal(&r, &opts());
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
    let out = import_crystal(&r, &opts());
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
