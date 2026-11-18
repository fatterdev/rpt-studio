//! Expression evaluation (D014 / WP5, docs/EXPRESSIONS.md + docs/RUNTIME.md):
//! `bindings[].expr` scripts run on the `rpt-expr` engine with the print-state
//! cursor. One engine per render; scripts compile once per render (cache by
//! source). The cursor carries the data root, the loop scopes, the resolved
//! totals and the Global/Shared variable maps across the evaluations of one
//! render — the same state the preview mirror feeds (`eval_expr`, wasm facade).
//!
//! Pass attributes (`WhilePrintingRecords`/`WhileReadingRecords`) are compile-
//! time no-ops on the script: **print-time is the default** and every binding
//! evaluates where it is placed. Reading-time scripts that walk the whole row
//! source are not a per-placement evaluation — the practical subset is: the
//! cursor exposes the print state of the current placement (page, record
//! number, previous/next row) and scripts read it through the aliases.

use crate::eval::{js_truthy, Scope};
use crate::render::{RuntimeWarning, WarningCode};
use crate::totals::TotalEngine;
use rpt_expr::{Cursor, ExprEngine, PrintState, Script};
use serde_json::Value;
use std::collections::HashMap;
use std::rc::Rc;

/// The visibility verdict of one node placement (D014 / WP7,
/// docs/FORMAT.md §Visibility): the guard script evaluates truthy → hidden.
pub(crate) enum GuardOutcome {
    Render,
    Hidden,
    /// Hidden by an unresolved guard (`expr: null`) or a script failure: the
    /// caller adds its honesty surface (the HTML comment) after the warning —
    /// the runtime never shows content the source may have suppressed.
    HiddenDegraded,
}

/// One placement's visibility guard: the lowered Rhai script evaluates truthy
/// → the node (and its subtree) is not rendered. An unresolved guard or a
/// failed script hides as well and warns (`visibilityFailed`, additive code).
pub(crate) fn visibility_outcome(
    node_id: &str,
    visibility: Option<&rpt_core::Visibility>,
    engine: &mut ExprsEngine,
    totals: &TotalEngine,
    input: ExprInput<'_>,
    warnings: &mut Vec<RuntimeWarning>,
) -> GuardOutcome {
    let Some(visibility) = visibility else {
        return GuardOutcome::Render;
    };
    let Some(expr) = &visibility.expr else {
        warnings.push(RuntimeWarning {
            node_id: node_id.to_string(),
            code: WarningCode::VisibilityFailed,
            message: format!(
                "visibility \"{node_id}\" could not be lowered to Rhai; the object stays hidden"
            ),
        });
        return GuardOutcome::HiddenDegraded;
    };
    match engine.eval(&expr.source, totals, input) {
        Ok(value) => {
            if js_truthy(Some(&value)) {
                GuardOutcome::Hidden
            } else {
                GuardOutcome::Render
            }
        }
        Err(message) => {
            warnings.push(RuntimeWarning {
                node_id: node_id.to_string(),
                code: WarningCode::VisibilityFailed,
                message: format!(
                    "visibility of \"{node_id}\" failed: {message}; the object stays hidden"
                ),
            });
            GuardOutcome::HiddenDegraded
        }
    }
}

/// The per-eval input the backends pass (docs/RUNTIME.md, practical subset).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ExprInput<'a> {
    /// Loop scopes active for the placement (innermost last).
    pub scopes: &'a [Scope<'a>],
    /// The row list of the innermost repeat — feeds Previous/Next,
    /// OnFirstRecord/OnLastRecord and RecordNumber. `None` outside a repeat.
    pub rows: Option<&'a [Value]>,
    /// The 0-based index of the current row within `rows`.
    pub row_index: Option<usize>,
    /// 1-based page number (positioned backends); `None` in flow documents.
    pub page: Option<usize>,
    /// Total page count (positioned backends); `None` elsewhere.
    pub total_pages: Option<usize>,
}

/// One engine per render: scripts compile once, the cursor carries state.
pub(crate) struct ExprsEngine {
    engine: ExprEngine,
    cursor: Cursor,
    scripts: HashMap<String, Script>,
    /// The host-provided print state (docs/RUNTIME.md): document properties
    /// like print date/report title; the per-placement state (page, record
    /// counters, previous/next rows) layers over it per evaluation.
    base_print: PrintState,
    /// Rows are borrowed from the immutable render data for the whole render,
    /// so their addresses are stable: the `Rc` conversion of a scope row is
    /// cached by address instead of deep-cloning the row at every evaluation.
    row_cache: HashMap<*const Value, Rc<Value>>,
}

impl ExprsEngine {
    pub(crate) fn new(data: &Value) -> Self {
        Self {
            engine: ExprEngine::new(),
            cursor: Cursor::new(data),
            scripts: HashMap::new(),
            base_print: PrintState::default(),
            row_cache: HashMap::new(),
        }
    }

    /// Host-provided print state (the `eval_expr` facade); the in-render
    /// backends leave it empty — the placement context fills the rest.
    pub(crate) fn with_print(&mut self, print: PrintState) {
        self.base_print = print;
    }

    /// Evaluate one script against the cursor. The Global/Shared variable maps
    /// mutated by the script persist across the evaluations of this render.
    pub(crate) fn eval(
        &mut self,
        source: &str,
        totals: &TotalEngine,
        input: ExprInput<'_>,
    ) -> Result<Value, String> {
        if !self.scripts.contains_key(source) {
            let script = self.engine.compile(source)?;
            self.scripts.insert(source.to_string(), script);
        }
        self.cursor
            .with_print(merged_print(&self.base_print, &print_state_of(&input)));
        let scopes = self.scopes_of(input.scopes);
        self.cursor.with_scopes(scopes);
        self.cursor
            .with_totals(totals_map(totals, input.scopes, input.page));
        let script = self.scripts.get(source).expect("compiled above");
        self.engine.eval(script, &self.cursor)
    }

    /// Evaluate one **row-selection** script (D014 / WP11, docs/FORMAT.md
    /// §Filters): the repeat's row filter runs against the row scope with the
    /// source row list and the source index in the cursor's print state
    /// (reading-time semantics — record selection happens while the source is
    /// read, before any placement). Totals never resolve inside a selection:
    /// the selection runs before the buckets (a `total()` call reads no value,
    /// exactly like any missing field — the honest absent value).
    fn eval_selection(
        &mut self,
        source: &str,
        scopes: &[Scope<'_>],
        rows: Option<&[Value]>,
        row_index: Option<usize>,
    ) -> Result<Value, String> {
        if !self.scripts.contains_key(source) {
            let script = self.engine.compile(source)?;
            self.scripts.insert(source.to_string(), script);
        }
        let input = ExprInput {
            scopes,
            rows,
            row_index,
            page: None,
            total_pages: None,
        };
        self.cursor.with_print(print_state_of(&input));
        let scopes = self.scopes_of(scopes);
        self.cursor.with_scopes(scopes);
        self.cursor.with_totals(rhai::Map::new());
        let script = self.scripts.get(source).expect("compiled above");
        self.engine.eval(script, &self.cursor)
    }

    /// Convert the render's borrowed scopes into the cursor's `Rc` scopes. The
    /// row data is immutable for the whole render, so the conversion of each
    /// row is cached by address (one clone per distinct row per render, not
    /// per evaluation).
    fn scopes_of(&mut self, scopes: &[Scope<'_>]) -> Vec<rpt_expr::Scope> {
        scopes
            .iter()
            .map(|(alias, row)| {
                let cached = self
                    .row_cache
                    .entry(*row as *const Value)
                    .or_insert_with(|| Rc::new((*row).clone()))
                    .clone();
                (alias.clone(), cached)
            })
            .collect()
    }
}

/// The kept row indices of one repeat's row filter (D014 / WP11,
/// docs/FORMAT.md §Filters): the lowered script evaluates truthy → the row
/// stays in the repeat's row source. A script failure drops its row and warns
/// (`filterFailed`, additive code) — fail-safe: rows the source may have
/// selected out never show, never silently (the warning carries the reason).
/// One engine per call: a selection is a pure row test — no shared state.
pub(crate) fn apply_repeat_filter<'a>(
    data: &Value,
    repeat_id: &str,
    filter: &str,
    alias: &str,
    rows: &'a [Value],
    warnings: &mut Vec<RuntimeWarning>,
) -> Vec<usize> {
    let mut engine = ExprsEngine::new(data);
    let mut kept = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let scopes: Vec<Scope<'_>> = vec![(alias.to_string(), row)];
        match engine.eval_selection(filter, &scopes, Some(rows), Some(index)) {
            Ok(value) => {
                if js_truthy(Some(&value)) {
                    kept.push(index);
                }
            }
            Err(message) => warnings.push(RuntimeWarning {
                node_id: repeat_id.to_string(),
                code: WarningCode::FilterFailed,
                message: format!(
                    "row filter of repeat \"{repeat_id}\" failed: {message}; the row stays out (fail-safe: content the source may have selected out never shows)"
                ),
            }),
        }
    }
    kept
}

/// Placement state wins when the backend knows it (page, record counters,
/// previous/next rows); the host print state fills the rest.
fn merged_print(base: &PrintState, placement: &PrintState) -> PrintState {
    let mut merged = base.clone();
    if placement.page_number.is_some() {
        merged.page_number = placement.page_number;
    }
    if placement.total_pages.is_some() {
        merged.total_pages = placement.total_pages;
    }
    if placement.record_number.is_some() {
        merged.record_number = placement.record_number;
    }
    if placement.group_number.is_some() {
        merged.group_number = placement.group_number;
    }
    if placement.first_record.is_some() {
        merged.first_record = placement.first_record;
    }
    if placement.last_record.is_some() {
        merged.last_record = placement.last_record;
    }
    if placement.previous_row.is_some() {
        merged.previous_row = placement.previous_row.clone();
    }
    if placement.next_row.is_some() {
        merged.next_row = placement.next_row.clone();
    }
    merged
}

/// The print state of one placement (docs/RUNTIME.md, practical subset):
/// page counters on positioned backends, record counters of the innermost
/// repeat, previous/next rows of the same collection. The host document
/// properties (print date, report title, …) stay absent — the runtime never
/// invents a timestamp (PDF byte-determinism). Group numbers arrive with the
/// repeat groups (WP8).
fn print_state_of(input: &ExprInput<'_>) -> PrintState {
    let rows = input.rows;
    let index = input.row_index;
    PrintState {
        page_number: input.page.map(|p| p as u64),
        total_pages: input.total_pages.map(|p| p as u64),
        record_number: index.map(|i| (i + 1) as u64),
        first_record: index.map(|i| i == 0),
        last_record: match (rows, index) {
            (Some(rows), Some(i)) => Some(!rows.is_empty() && i + 1 == rows.len()),
            _ => None,
        },
        previous_row: match (rows, index) {
            (Some(rows), Some(i)) if i > 0 => Some(Rc::new(rows[i - 1].clone())),
            _ => None,
        },
        next_row: match (rows, index) {
            (Some(rows), Some(i)) if i + 1 < rows.len() => Some(Rc::new(rows[i + 1].clone())),
            _ => None,
        },
        ..PrintState::default()
    }
}

/// The resolved totals the script can call (`total("id")`), per the same rules
/// as the display nodes: final kinds read the completed bucket, running kinds
/// prefer the current row, page scope reads the finished page bucket. An
/// unresolvable bucket is absent → `total()` returns no value (the honest
/// placeholder is the script author's to handle, as with any missing field).
fn totals_map(totals: &TotalEngine<'_>, scopes: &[Scope<'_>], page: Option<usize>) -> rhai::Map {
    let mut map = rhai::Map::new();
    for def in totals.totals() {
        if let Ok(value) = totals.resolve_total(&def.id, scopes, page) {
            map.insert(def.id.clone().into(), rpt_expr::to_dynamic(&value));
        }
    }
    map
}

/// Standalone evaluation entry (the `eval_expr` wasm facade feeds the designer
/// preview with it — one engine, no TS mirror). `scopes` are the loop scopes
/// of the placement as `[{"alias": …, "row": …}]` JSON; `print` is the optional
/// host print state (docs/RUNTIME.md). Totals resolve against the document's
/// `totals[]` exactly like the display nodes.
pub fn eval_expr(
    ir: &rpt_core::ProjectIr,
    data: &Value,
    source: &str,
    scopes: &[Value],
    print: Option<&Value>,
) -> Result<Value, String> {
    let owned_scopes: Vec<(String, Value)> = scopes
        .iter()
        .filter_map(|entry| {
            let alias = entry.get("alias")?.as_str()?.to_string();
            let row = entry.get("row").unwrap_or(&Value::Null).clone();
            Some((alias, row))
        })
        .collect();
    let borrowed: Vec<Scope<'_>> = owned_scopes
        .iter()
        .map(|(alias, row)| (alias.clone(), row))
        .collect();
    let print_state = print.map(|p| PrintState {
        page_number: p.get("pageNumber").and_then(|v| v.as_u64()),
        total_pages: p.get("totalPages").and_then(|v| v.as_u64()),
        record_number: p.get("recordNumber").and_then(|v| v.as_u64()),
        group_number: p.get("groupNumber").and_then(|v| v.as_u64()),
        first_record: p.get("firstRecord").and_then(|v| v.as_bool()),
        last_record: p.get("lastRecord").and_then(|v| v.as_bool()),
        previous_row: p.get("previousRow").map(|v| Rc::new(v.clone())),
        next_row: p.get("nextRow").map(|v| Rc::new(v.clone())),
        print_date: string_of(p, "printDate"),
        print_time: string_of(p, "printTime"),
        modification_date: string_of(p, "modificationDate"),
        modification_time: string_of(p, "modificationTime"),
        data_date: string_of(p, "dataDate"),
        data_time: string_of(p, "dataTime"),
        report_title: string_of(p, "reportTitle"),
        report_comments: string_of(p, "reportComments"),
        file_author: string_of(p, "fileAuthor"),
        file_path: string_of(p, "filePath"),
        file_creation_date: string_of(p, "fileCreationDate"),
        record_selection_formula: string_of(p, "recordSelectionFormula"),
        group_selection_formula: string_of(p, "groupSelectionFormula"),
    });
    let mut engine = ExprsEngine::new(data);
    let totals = TotalEngine::build(ir, data);
    let input = ExprInput {
        scopes: &borrowed,
        rows: None,
        row_index: None,
        page: print_state
            .as_ref()
            .and_then(|p| p.page_number)
            .map(|n| n as usize),
        total_pages: print_state
            .as_ref()
            .and_then(|p| p.total_pages)
            .map(|n| n as usize),
    };
    if let Some(print_state) = print_state {
        engine.with_print(print_state);
    }
    engine.eval(source, &totals, input)
}

fn string_of(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ir_with_expr(script: &str) -> rpt_core::ProjectIr {
        use rpt_core::*;
        let mut ir = ProjectIr {
            schema_version: IR_SCHEMA_VERSION_FLOW.to_string(),
            meta: Meta {
                importer: None,
                name: "t".to_string(),
                description: None,
            },
            page_setup: PageSetup {
                size: PageSize::Custom(CustomSize {
                    width: Mm::from_i64(10).unwrap(),
                    height: Mm::from_i64(10).unwrap(),
                }),
                margins: Margins {
                    top: Mm::from_i64(0).unwrap(),
                    right: Mm::from_i64(0).unwrap(),
                    bottom: Mm::from_i64(0).unwrap(),
                    left: Mm::from_i64(0).unwrap(),
                },
                columns: None,
                running_header: None,
                running_footer: None,
                show_page_numbers: None,
            },
            layout: Layout::Flow,
            fields: vec![
                Field {
                    path: "name".to_string(),
                    kind: FieldType::String,
                    label: None,
                    format: None,
                    prompt: None,
                    default: None,
                    multi: None,
                },
                Field {
                    path: "qty".to_string(),
                    kind: FieldType::Number,
                    label: None,
                    format: None,
                    prompt: None,
                    default: None,
                    multi: None,
                },
            ],
            document: Node {
                id: NodeId::new("root").unwrap(),
                kind: NodeKind::Section,
                text: None,
                children: Some(vec![Node::field("fx").unwrap()]),
                runs: None,
                asset_id: None,
                table: None,
                style_hints: None,
                frame: None,
                role: None,
                checkbox: None,
                barcode: None,
                crosstab: None,
                chart: None,
            },
            bindings: vec![Binding {
                node_id: NodeId::new("fx").unwrap(),
                field_path: String::new(),
                expr: Some(Expr {
                    lang: "rhai".to_string(),
                    source: script.to_string(),
                }),
            }],
            repeats: Vec::new(),
            conditions: Vec::new(),
            visibilities: Vec::new(),
            losses: Vec::new(),
            decisions: Vec::new(),
            totals: Vec::new(),
            assets: Vec::new(),
        };
        ir.validate().expect("fixture validates");
        ir
    }

    #[test]
    fn eval_expr_resolves_fields_and_params() {
        let ir = ir_with_expr("field(\"name\") + \":\" + len(field(\"name\"))");
        let data = json!({ "name": "Ada", "qty": 2 });
        let value = eval_expr(
            &ir,
            &data,
            "field(\"name\") + \":\" + len(field(\"name\"))",
            &[],
            None,
        )
        .expect("script evaluates");
        assert_eq!(value, json!("Ada:3"));
    }

    #[test]
    fn eval_expr_reaches_totals() {
        use rpt_core::*;
        let mut ir = ir_with_expr("total(\"qtySum\")");
        // The repeat node must exist for the row-source rule to bind.
        ir.document.children.as_mut().unwrap().push(Node {
            id: NodeId::new("lines").unwrap(),
            kind: NodeKind::Repeat,
            text: None,
            children: None,
            runs: None,
            asset_id: None,
            table: None,
            style_hints: None,
            frame: None,
            role: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
        });
        ir.repeats.push(Repeat {
            node_id: NodeId::new("lines").unwrap(),
            collection_path: "items".to_string(),
            alias: "item".to_string(),
            groups: Vec::new(),
            filter: None,
        });
        ir.totals.push(TotalDef {
            id: "qtySum".to_string(),
            node_ids: Vec::new(),
            kind: TotalKind::Sum,
            field_path: "item.qty".to_string(),
            scope: TotalScope::Report,
            reset_on: None,
        });
        ir.validate().expect("fixture validates");
        let data = json!({ "items": [ { "qty": 1 }, { "qty": 2 } ] });
        let value =
            eval_expr(&ir, &data, "total(\"qtySum\")", &[], None).expect("script evaluates");
        assert_eq!(value, json!(3));
    }

    #[test]
    fn eval_expr_fails_honestly_on_bad_scripts() {
        let ir = ir_with_expr("let = ;");
        let data = json!({});
        assert!(eval_expr(&ir, &data, "let = ;", &[], None).is_err());
    }

    #[test]
    fn eval_expr_reads_print_state_and_scopes() {
        let ir = ir_with_expr("record_number()");
        let data = json!({ "name": "x" });
        let scopes = json!([{ "alias": "item", "row": { "qty": 5 } }]);
        let print = json!({ "recordNumber": 7 });
        let value = eval_expr(
            &ir,
            &data,
            "record_number()",
            scopes.as_array().unwrap(),
            Some(&print),
        )
        .expect("script evaluates");
        assert_eq!(value, json!(7));
        let scopes_value = eval_expr(
            &ir,
            &data,
            "field(\"item.qty\")",
            scopes.as_array().unwrap(),
            None,
        )
        .expect("script evaluates");
        assert_eq!(scopes_value, json!(5));
    }
}
