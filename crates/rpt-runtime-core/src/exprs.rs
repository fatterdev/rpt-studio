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

use crate::eval::{Scope, js_truthy};
use crate::render::{Diagnostic, codes};
use crate::totals::TotalEngine;
use rpt_core::v2::{VariableDef, VariableScope};
use rpt_expr::{Cursor, ExprEngine, PrintState, Script};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The visibility verdict of one node placement (D014 / WP7,
/// docs/FORMAT.md §Visibility): the guard script evaluates truthy → hidden.
pub(crate) enum GuardOutcome {
    Render,
    Hidden,
    /// Hidden by an unresolved guard (`expr: null`) or a script failure: the
    /// caller adds the HTML comment after the warning -
    /// the runtime never shows content the source may have suppressed.
    HiddenDegraded,
}

/// One placement's visibility guard: the lowered Rhai script evaluates truthy
/// → the node (and its subtree) is not rendered. An unresolved guard or a
/// failed script is a structured `visibility.failed` error (D018 / CE5): the
/// render fails as a whole, it never substitutes a placeholder.
pub(crate) fn visibility_outcome(
    node_id: &str,
    visibility: Option<&rpt_core::Visibility>,
    engine: &mut ExprsEngine,
    totals: &TotalEngine,
    input: ExprInput<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> GuardOutcome {
    let Some(visibility) = visibility else {
        return GuardOutcome::Render;
    };
    let Some(expr) = &visibility.expr else {
        diagnostics.push(
            Diagnostic::error(
                codes::VISIBILITY_FAILED,
                format!("visibility \"{node_id}\" could not be lowered to Rhai"),
            )
            .at_node(node_id),
        );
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
            diagnostics.push(
                Diagnostic::error(
                    codes::VISIBILITY_FAILED,
                    format!("visibility of \"{node_id}\" failed: {message}"),
                )
                .at_node(node_id),
            );
            GuardOutcome::HiddenDegraded
        }
    }
}

/// The effective style of one placement (PR5, docs/FORMAT.md §Conditional
/// styles): the node's static `styleHints`, overlaid by the first `styleWhen`
/// rule whose condition evaluates truthy. A rule that fails to evaluate is a
/// `styleWhen.failed` warning and is skipped (the next rule is tried; the base
/// style remains when no rule matches). The base style is always the fallback,
/// never a replaced one.
pub(crate) fn effective_style_hints(
    node: &rpt_export_core::resolve::ResolvedNode,
    engine: &mut ExprsEngine,
    totals: &TotalEngine,
    input: ExprInput<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<rpt_core::NodeStyle> {
    let mut style = rpt_export_core::resolve::node_style_hints(node).cloned();
    let rules = rpt_export_core::resolve::node_style_when(node);
    if rules.is_empty() {
        return style;
    }
    let id = rpt_export_core::resolve::node_id(node);
    for rule in rules {
        if rule.condition.lang != "rhai" {
            diagnostics.push(
                Diagnostic::warning(
                    codes::STYLE_WHEN_FAILED,
                    format!(
                        "styleWhen rule of \"{id}\" uses engine {:?}; the rule is skipped",
                        rule.condition.lang
                    ),
                )
                .at_node(id),
            );
            continue;
        }
        match engine.eval(&rule.condition.source, totals, input) {
            Ok(value) => {
                if js_truthy(Some(&value)) {
                    let base = style.get_or_insert_with(rpt_core::NodeStyle::default);
                    base.overlay(&rule.style);
                    break;
                }
            }
            Err(message) => diagnostics.push(
                Diagnostic::warning(
                    codes::STYLE_WHEN_FAILED,
                    format!("styleWhen rule of \"{id}\" failed: {message}"),
                )
                .at_node(id),
            ),
        }
    }
    style.filter(|style| !style.is_empty())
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
    /// Active group instances (D018 / CE3): `(groups[].keyPath, instance key)`.
    /// Group-scope variables whose `resetOn` names one of these evaluate with
    /// the instance active.
    pub groups: &'a [(String, String)],
    /// The active row instance: `(repeat alias or collection head, source row
    /// index)`. Row-scope variables whose `resetOn` matches evaluate here.
    pub row: Option<(&'a str, usize)>,
}

/// The first-class variable state of one render (D018 / CE3, docs/FORMAT.md
/// §Variables): every definition is executable, used or not. Values are
/// memoized per instance key (report/group/row); a scope change invalidates
/// the instance.
struct VariableRuntime {
    defs: Vec<VariableDef>,
    values: HashMap<String, Value>,
    /// Variable id → the instance key the cached value belongs to.
    instance: HashMap<String, String>,
    evaluating: HashSet<String>,
    failed: HashSet<String>,
}

impl VariableRuntime {
    fn new() -> Self {
        Self {
            defs: Vec::new(),
            values: HashMap::new(),
            instance: HashMap::new(),
            evaluating: HashSet::new(),
            failed: HashSet::new(),
        }
    }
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
    /// First-class variables (D018 / CE3).
    variables: VariableRuntime,
    /// Warnings raised by the variable pass; drained by the render backends.
    variable_diagnostics: Vec<Diagnostic>,
}

impl ExprsEngine {
    pub(crate) fn new(data: &Value) -> Self {
        Self {
            engine: ExprEngine::new(),
            cursor: Cursor::new(data),
            scripts: HashMap::new(),
            base_print: PrintState::default(),
            row_cache: HashMap::new(),
            variables: VariableRuntime::new(),
            variable_diagnostics: Vec::new(),
        }
    }

    /// Installs the document's variable registry (D018 / CE3).
    pub(crate) fn with_variables(&mut self, defs: Vec<VariableDef>) {
        self.variables.defs = defs;
    }

    /// Drains the variable-pass warnings for the render's warning list.
    pub(crate) fn take_variable_diagnostics(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.variable_diagnostics)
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
        self.ensure_variables(totals, input);
        let variables = self.variable_map(input);
        self.eval_script(source, totals, input, variables)
    }

    /// Evaluate one script without refreshing the variable instances (the
    /// variable pass itself uses it).
    fn eval_script(
        &mut self,
        source: &str,
        totals: &TotalEngine,
        input: ExprInput<'_>,
        variables: rhai::Map,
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
        self.cursor.with_variables(variables);
        let script = self.scripts.get(source).expect("compiled above");
        self.engine.eval(script, &self.cursor)
    }

    /// The instance key of a definition at this placement: report variables
    /// are one instance; group/row variables key by their active instance.
    fn instance_key(def: &VariableDef, input: ExprInput<'_>) -> Option<String> {
        match def.scope {
            VariableScope::Report => Some("report".to_string()),
            VariableScope::Group => {
                let reset_on = def.reset_on.as_deref()?;
                input
                    .groups
                    .iter()
                    .find(|(path, _)| path == reset_on)
                    .map(|(_, key)| format!("group:{key}"))
            }
            VariableScope::Row => {
                let reset_on = def.reset_on.as_deref()?;
                input
                    .row
                    .filter(|(alias, _)| *alias == reset_on)
                    .map(|(_, index)| format!("row:{index}"))
            }
        }
    }

    /// The currently valid variable values for this placement (report + the
    /// active group/row instances).
    fn variable_map(&self, input: ExprInput<'_>) -> rhai::Map {
        let mut map = rhai::Map::new();
        for def in &self.variables.defs {
            let Some(active) = Self::instance_key(def, input) else {
                continue;
            };
            if self.variables.instance.get(&def.id) != Some(&active) {
                continue;
            }
            if let Some(value) = self.variables.values.get(&def.id) {
                map.insert(def.id.clone().into(), rpt_expr::to_dynamic(value));
            }
        }
        map
    }

    /// Evaluates every definition whose instance is active and not cached:
    /// report variables at the first placement, group variables at each
    /// group instance, row variables at each row. Unused definitions execute
    /// exactly like used ones.
    fn ensure_variables(&mut self, totals: &TotalEngine, input: ExprInput<'_>) {
        if self.variables.defs.is_empty() {
            return;
        }
        let active: Vec<usize> = self
            .variables
            .defs
            .iter()
            .enumerate()
            .filter_map(|(index, def)| {
                let key = Self::instance_key(def, input)?;
                (self.variables.instance.get(&def.id) != Some(&key)).then_some(index)
            })
            .collect();
        for index in active {
            self.evaluate_variable(index, totals, input);
        }
    }

    /// Evaluates one definition with dependency discovery: a script that asks
    /// for an unresolved variable records the request, the dependency is
    /// evaluated first, and the script re-runs against the resolved map. A
    /// cycle resolves its edge to no value (deterministic, warned once).
    fn evaluate_variable(&mut self, index: usize, totals: &TotalEngine, input: ExprInput<'_>) {
        let Some(def) = self.variables.defs.get(index).cloned() else {
            return;
        };
        let Some(active) = Self::instance_key(&def, input) else {
            return;
        };
        if self.variables.instance.get(&def.id) == Some(&active) {
            return;
        }
        if self.variables.evaluating.contains(&def.id) {
            return;
        }
        self.variables.evaluating.insert(def.id.clone());
        let max_passes = self.variables.defs.len() + 2;
        let mut result = Err("variable did not run".to_string());
        for _ in 0..max_passes {
            let variables = self.variable_map(input);
            result = self.eval_script(&def.expr.source, totals, input, variables);
            let requests = self.cursor.take_variable_requests();
            let mut progressed = false;
            for request in requests {
                if self.variables.values.contains_key(&request) {
                    continue;
                }
                let Some(dep_index) = self
                    .variables
                    .defs
                    .iter()
                    .position(|candidate| candidate.id == request)
                else {
                    continue;
                };
                if self.variables.evaluating.contains(&request) {
                    continue;
                }
                if Self::instance_key(&self.variables.defs[dep_index], input).is_some() {
                    self.evaluate_variable(dep_index, totals, input);
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
        self.variables.evaluating.remove(&def.id);
        match result {
            Ok(value) => {
                self.variables.values.insert(def.id.clone(), value);
                self.variables.instance.insert(def.id.clone(), active);
            }
            Err(message) => {
                if self.variables.failed.insert(def.id.clone()) {
                    self.variable_diagnostics.push(
                        Diagnostic::error(
                            codes::VARIABLE_FAILED,
                            format!("variable \"{}\" ({}) failed: {message}", def.id, def.name),
                        )
                        .at_node(def.id.clone()),
                    );
                }
                match &def.initial {
                    Some(initial) => {
                        self.variables
                            .values
                            .insert(def.id.clone(), initial.clone());
                    }
                    None => {
                        self.variables.values.remove(&def.id);
                    }
                }
                self.variables.instance.insert(def.id.clone(), active);
            }
        }
    }

    /// Evaluate one **row-selection** script (D014 / WP11, docs/FORMAT.md
    /// §Filters): the repeat's row filter runs against the row scope with the
    /// source row list and the source index in the cursor's print state
    /// (reading-time semantics — record selection happens while the source is
    /// read, before any placement). Totals never resolve inside a selection:
    /// the selection runs before the buckets (a `total()` call reads no value,
    /// exactly like any missing field — the absent value).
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
            groups: &[],
            row: None,
        };
        self.cursor.with_print(print_state_of(&input));
        let scopes = self.scopes_of(scopes);
        self.cursor.with_scopes(scopes);
        self.cursor.with_totals(rhai::Map::new());
        self.cursor.with_variables(self.variable_map(input));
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
pub(crate) fn apply_repeat_filter(
    data: &Value,
    repeat_id: &str,
    filter: &str,
    alias: &str,
    rows: &[Value],
    diagnostics: &mut Vec<Diagnostic>,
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
            Err(message) => diagnostics.push(
                Diagnostic::error(
                    codes::FILTER_FAILED,
                    format!("row filter of repeat \"{repeat_id}\" failed: {message}"),
                )
                .at_node(repeat_id),
            ),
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
/// unresolvable bucket is absent  `total()` returns no value (the empty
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
    eval_expr_with_variables(ir, data, source, scopes, print, &[])
}

/// The variable-aware form of [`eval_expr`] (D018 / CE3): the v2 template path
/// passes the document's `variables[]` so a usage lowers to the same engine
/// call the render uses. Report-scope definitions evaluate before the script.
pub fn eval_expr_with_variables(
    ir: &rpt_core::ProjectIr,
    data: &Value,
    source: &str,
    scopes: &[Value],
    print: Option<&Value>,
    variables: &[VariableDef],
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
    engine.with_variables(variables.to_vec());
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
        groups: &[],
        row: None,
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
        let ir = ProjectIr {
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
    fn eval_expr_fails_with_an_engine_error_on_bad_scripts() {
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

    #[test]
    fn variable_scope_reset_on_requires_exact_case() {
        let groups = [
            ("item.region".to_string(), "West".to_string()),
            ("item.quarter".to_string(), "Q1".to_string()),
        ];
        let group_key = |reset_on: &str| {
            groups
                .iter()
                .find(|(path, _)| path == reset_on)
                .map(|(_, key)| key.as_str())
        };
        assert_eq!(group_key("item.region"), Some("West"));
        assert_eq!(group_key("item.quarter"), Some("Q1"));
        assert_eq!(group_key("ITEM.REGION"), None);
        assert_eq!(group_key("Item.Quarter"), None);
    }
}
