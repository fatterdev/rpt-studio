mod common;

// WP5 (D014) expression lowering: the seven source syntaxes lower to whole
// Rhai, compile on the engine at import time, aggregates become totals[]
// records plus a call, and ring-3 constructs are OutOfScope — never dropped
// formulas. docs/EXPRESSIONS.md + docs/LOSS-MAP.md are the catalog.
use rpt_import_core::{CrystalImportOptions, import_crystal};
use rpt_model::*;

/// A report with one formula field definition (`{@Name}`) referenced by an
/// object in the given band kind.
fn formula_report(area_kind: AreaSectionKind, formula_body: &str) -> Report {
    Report {
        report_definition: ReportDefinition {
            areas: vec![Area {
                kind: area_kind,
                name: "Band".to_string(),
                sections: vec![Section {
                    kind: area_kind,
                    name: "Band".to_string(),
                    objects: vec![ReportObject {
                        name: "Fx".to_string(),
                        kind: ReportObjectKind::Field(Box::new(FieldObject {
                            data_source: "{@Fx}".to_string(),
                            ref_kind: FieldRefKind::Formula,
                            ..FieldObject::default()
                        })),
                        ..ReportObject::default()
                    }],
                    ..Section::default()
                }],
                ..Area::default()
            }],
            ..ReportDefinition::default()
        },
        database: Database {
            tables: vec![Table {
                name: "ORDERS".to_string(),
                alias: "Command".to_string(),
                data_fields: vec![
                    DbFieldDef {
                        name: "name".to_string(),
                        value_type: FieldValueType::String,
                        ..DbFieldDef::default()
                    },
                    DbFieldDef {
                        name: "Amount".to_string(),
                        value_type: FieldValueType::Number,
                        ..DbFieldDef::default()
                    },
                ],
                ..Table::default()
            }],
            ..Database::default()
        },
        data_definition: DataDefinition {
            field_definitions: vec![
                FieldDef {
                    name: "name".to_string(),
                    value_type: FieldValueType::String,
                    kind: FieldKindData::Database(DbField {
                        table_alias: "Command".to_string(),
                        unique_id: String::new(),
                    }),
                    ..FieldDef::default()
                },
                FieldDef {
                    name: "Amount".to_string(),
                    value_type: FieldValueType::Number,
                    kind: FieldKindData::Database(DbField {
                        table_alias: "Command".to_string(),
                        unique_id: String::new(),
                    }),
                    ..FieldDef::default()
                },
                FieldDef {
                    name: "Fx".to_string(),
                    value_type: FieldValueType::String,
                    kind: FieldKindData::Formula(FormulaField {
                        text: Formula(formula_body.to_string()),
                        ..FormulaField::default()
                    }),
                    ..FieldDef::default()
                },
            ],
            ..DataDefinition::default()
        },
        ..Report::default()
    }
}

fn imported(report: &Report) -> rpt_import_core::ImportedProject {
    import_crystal(
        report,
        &CrystalImportOptions {
            source_name: "expr-fixture.rpt".to_string(),
            decode_notes: Vec::new(),
        },
    )
}

fn binding_expr<'a>(out: &'a rpt_import_core::ImportedProject) -> Option<&'a rpt_core::Expr> {
    common::data_exprs(&out.ir).into_iter().next()
}

#[test]
fn first_commit_gate_while_and_trim_compiles() {
    // The first-commit gate: a Crystal formula with
    // `While` and `Trim` compiles on the engine.
    let report = formula_report(
        AreaSectionKind::ReportHeader,
        "Local StringVar s := Trim({Command.name});\nLocal NumberVar i := 0;\nWhile i < 2 Do\n    (i := i + 1);\ns",
    );
    let out = imported(&report);
    common::validate(&out.ir);
    let script = binding_expr(&out).expect("the formula lowers to a script binding");
    assert_eq!(script.lang, "rhai");
    assert!(script.source.contains("while"));
    assert!(script.source.contains("trim()"));
    // No text-first-field row: the construct is in the IR.
    assert!(
        !out.ir
            .losses
            .iter()
            .any(|l| l.catalog_id == "loss.formula.text-first-field"
                && l.status == rpt_core::LossStatus::Open)
    );
}

#[test]
fn formula_compiles_and_closes_text_first_field() {
    let report = formula_report(
        AreaSectionKind::ReportHeader,
        "UpperCase(Trim({Command.name})) + \"!\"",
    );
    let out = imported(&report);
    common::validate(&out.ir);
    let script = binding_expr(&out).expect("compound formula lowers");
    assert!(script.source.contains("to_upper"));
    assert!(script.source.contains("field(\"command.name\")"));
    assert!(
        !out.ir
            .losses
            .iter()
            .any(|l| l.catalog_id == "loss.formula.text-first-field"
                && l.status == rpt_core::LossStatus::Open)
    );
}

#[test]
fn aggregate_inside_formula_is_a_total() {
    // WP4 interplay: Sum inside a formula is a totals[] record plus a call.
    let report = formula_report(
        AreaSectionKind::ReportHeader,
        "\"Total: \" + CStr(Sum({Command.Amount}))",
    );
    let out = imported(&report);
    common::validate(&out.ir);
    assert_eq!(out.ir.totals.len(), 1, "the Sum registers one total");
    assert_eq!(out.ir.totals[0].kind, rpt_core::TotalKind::Sum);
    assert_eq!(out.ir.totals[0].field_path, "Command.Amount");
    assert!(
        common::total_displays(&out.ir, &out.ir.totals[0].id).is_empty(),
        "the script consumes it"
    );
    let script = binding_expr(&out).expect("the formula lowers");
    assert!(script.source.contains("total(\""));
    assert!(
        !out.ir
            .losses
            .iter()
            .any(|l| l.catalog_id == "loss.formula.compound"
                && l.status == rpt_core::LossStatus::Open)
    );
}

#[test]
fn print_state_tokens_lower_to_cursor_aliases() {
    let report = formula_report(
        AreaSectionKind::ReportHeader,
        "\"Page \" + CStr({PageNumber}) + \" of \" + CStr({TotalPageCount}) + \" on \" + CStr({PrintDate})",
    );
    let out = imported(&report);
    common::validate(&out.ir);
    let script = binding_expr(&out).expect("print-state formula lowers");
    assert!(script.source.contains("page_number()"));
    assert!(script.source.contains("total_pages()"));
    assert!(script.source.contains("print_date()"));
    assert!(
        !out.ir
            .losses
            .iter()
            .any(|l| l.catalog_id == "loss.formula.print-state"
                && l.status == rpt_core::LossStatus::Open)
    );
}

#[test]
fn ufl_call_is_out_of_scope_not_a_dropped_formula() {
    // Ring 3: a qualified additional-function (UFL) call → nativeLibrary.
    let report = formula_report(
        AreaSectionKind::ReportHeader,
        "MyUflLib.Encode({Command.name})",
    );
    let out = imported(&report);
    common::validate(&out.ir);
    let ufl = out
        .ir
        .losses
        .iter()
        .find(|l| {
            l.catalog_id == "loss.kind.foreign" && l.status == rpt_core::LossStatus::OutOfScope
        })
        .expect("the UFL call is an OutOfScope entry");
    assert!(
        ufl.message
            .as_deref()
            .unwrap_or("")
            .starts_with("nativeLibrary:")
    );
    assert!(binding_expr(&out).is_none(), "no script for a UFL formula");
}

#[test]
fn unknown_function_keeps_the_formula_open() {
    // A ring-2 hole is Open (never OutOfScope, never dropped silently).
    let report = formula_report(AreaSectionKind::ReportHeader, "Mystery({Command.name})");
    let out = imported(&report);
    common::validate(&out.ir);
    let open = out
        .ir
        .losses
        .iter()
        .find(|l| {
            l.catalog_id == "loss.formula.text-first-field"
                && l.status == rpt_core::LossStatus::Open
        })
        .expect("the unknown function keeps the formula Open");
    assert!(open.payload.is_some());
    assert!(binding_expr(&out).is_none());
}

#[test]
fn basic_syntax_lowers() {
    let report = formula_report(
        AreaSectionKind::ReportHeader,
        "Dim s As String\ns = UCase(Trim({Command.name}))\nIf s = \"\" Then\n    s = \"(none)\"\nEnd If\nformula = s",
    );
    let out = imported(&report);
    common::validate(&out.ir);
    let script = binding_expr(&out).expect("the Basic formula lowers");
    assert!(script.source.contains("to_upper"));
    assert!(script.source.contains("if ("));
}
