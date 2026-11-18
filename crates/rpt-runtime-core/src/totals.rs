//! Totals evaluation (`docs/FORMAT.md` §Totals, D014 / WP4): one engine shared
//! by the flow renderer and the positioned paginator, so HTML and PDF resolve
//! the same aggregate values the same way.
//!
//! Contract highlights (normative in FORMAT.md):
//! - **row source**: the repeat whose `alias` — or `collectionPath` head —
//!   matches the head of `fieldPath`; otherwise the first body-level repeat in
//!   document order (the primary repeat).
//! - **row-relative field resolution**: when the head matches, it is stripped
//!   (`Orders.Order Amount` → `row["Order Amount"]`); otherwise the path is the
//!   row key as-is (`Qty` → `row["Qty"]`); a value missing from the row falls
//!   through to the data root (globals), then to no value.
//! - **final kinds** display the completed bucket value; **running kinds**
//!   (`runningValue`, `rowNumber`) display the accumulator as of the current
//!   row (row identity via pointer equality against the collected series).
//! - `page` buckets are fed by the positioned paginator while it places rows;
//!   consumers without pagination (flow, exporters) render the placeholder.
//! - `group` buckets (WP8, docs/FORMAT.md §Totals §Groups): fed by the
//!   positioned paginator for repeats that carry groups — the bucket identity
//!   is the group instance (the key values of the levels up to the total's
//!   `resetOn` key). The placed row of a group boundary (header/footer) selects
//!   the instance; consumers without the group walk (flow — groups are
//!   positioned-only — and exporters, `compute_totals`) render the placeholder.
//! - an empty bucket is not invented data: `sum`/`count`/`countDistinct`/
//!   `rowNumber` over no rows are `0`; the other kinds have **no value**.

use crate::eval::Scope;
use crate::render::{RuntimeWarning, WarningCode};
use rpt_core::{GroupDef, Node, NodeKind, ProjectIr, Repeat, TotalDef, TotalKind, TotalScope};
use rust_decimal::Decimal;
use serde_json::Value;
use std::collections::HashMap;

/// The resolved row source of one total.
#[derive(Debug, Clone)]
pub(crate) struct RowSource {
    pub(crate) collection_path: String,
    pub(crate) alias: String,
    /// Head segment of the `collectionPath` (table-qualified sources match it).
    pub(crate) collection_head: String,
    /// The repeat's node id + row filter (D014 / WP11, docs/FORMAT.md
    /// §Filters): every consumer walking the source walks the **selected**
    /// rows — a failed filter script drops its row (fail-safe, additive
    /// warning).
    pub(crate) node_id: String,
    pub(crate) filter: Option<String>,
}

/// Per-row series of a running kind: the cumulative value after each row and
/// the row identity (pointer into `data`) for display-time matching.
#[derive(Debug, Default, Clone)]
struct RunningSeries {
    values: Vec<Option<Value>>,
    rows: Vec<*const Value>,
}

/// One accumulation bucket: the rows it covers plus the row values that
/// contributed. Final values derive from it deterministically.
#[derive(Debug, Default, Clone)]
pub(crate) struct Bucket {
    pub(crate) rows: usize,
    pub(crate) values: Vec<Value>,
}

/// The identity of one group instance: the canonical JSON of the key values
/// of the group levels 1..=L (L = the level of the total's `resetOn` key).
/// Same keys = same instance, so buckets accumulate per instance and stay
/// correct across page breaks (WP8).
fn group_signature(keys: &[Value]) -> String {
    serde_json::to_string(&keys).unwrap_or_else(|_| "null".to_string())
}

/// Row-relative form of a path against a row source: the head segment is
/// stripped when it matches the repeat's alias or collection head
/// (docs/FORMAT.md §Totals). Used to match a total's `resetOn` against a
/// group's `keyPath`.
fn row_relative(path: &str, source: &RowSource) -> String {
    let head = path.split('.').next().unwrap_or("").trim();
    if (head == source.alias && !source.alias.is_empty())
        || (!source.collection_head.is_empty() && head == source.collection_head)
    {
        path.split_once('.')
            .map(|(_, rest)| rest.to_string())
            .unwrap_or_default()
    } else {
        path.to_string()
    }
}

impl Bucket {
    pub(crate) fn observe(&mut self, value: Option<&Value>) {
        self.rows += 1;
        if let Some(value) = value {
            self.values.push(value.clone());
        }
    }

    /// The completed bucket value (`None` = no value — the honest placeholder).
    /// Accumulation rides on `Decimal` (D014 / WP5): money never passes
    /// through binary64 (`loss.numeric.f64` is closed).
    pub(crate) fn finalize(&self, kind: &TotalKind) -> Option<Value> {
        match kind {
            TotalKind::Sum => {
                let sum = self
                    .values
                    .iter()
                    .filter_map(numeric)
                    .fold(Decimal::ZERO, |acc, v| acc + v);
                Some(number(sum))
            }
            TotalKind::Count => Some(number_int(self.rows as u64)),
            TotalKind::CountDistinct => {
                let mut seen: Vec<String> = Vec::new();
                for value in &self.values {
                    let key = value_key(value);
                    if !seen.contains(&key) {
                        seen.push(key);
                    }
                }
                Some(number_int(seen.len() as u64))
            }
            TotalKind::Avg => {
                let numbers: Vec<Decimal> = self.values.iter().filter_map(numeric).collect();
                if numbers.is_empty() {
                    return None;
                }
                let sum: Decimal = numbers.iter().fold(Decimal::ZERO, |acc, v| acc + v);
                Some(number(sum / Decimal::from(numbers.len())))
            }
            TotalKind::Min | TotalKind::Max => min_max(kind, &self.values),
            TotalKind::StDev | TotalKind::StDevP => {
                let numbers: Vec<Decimal> = self.values.iter().filter_map(numeric).collect();
                st_dev(kind, &numbers).map(number)
            }
            TotalKind::Var | TotalKind::VarP => {
                let numbers: Vec<Decimal> = self.values.iter().filter_map(numeric).collect();
                variance(kind, &numbers).map(number)
            }
            // Running kinds never finalize from a bucket.
            TotalKind::RunningValue | TotalKind::RowNumber | TotalKind::Other(_) => None,
        }
    }
}

/// A JSON number as an exact `Decimal`: the number's literal text (serde_json
/// arbitrary precision preserves it) parses losslessly — no binary64 hop.
/// Crate-shared: the positioned paginator compares and sorts group keys with
/// it (D014 — money never rides on binary64).
pub(crate) fn numeric(value: &Value) -> Option<Decimal> {
    match value {
        Value::Number(n) => {
            let text = n.to_string();
            Decimal::from_str_exact(&text)
                .ok()
                .or_else(|| n.as_f64().and_then(|f| Decimal::try_from(f).ok()))
        }
        _ => None,
    }
}

fn number(dec: Decimal) -> Value {
    serde_json::from_str::<Value>(&dec.to_string())
        .ok()
        .filter(|v| v.is_number())
        .unwrap_or(Value::Null)
}

fn number_int(v: u64) -> Value {
    Value::Number(serde_json::Number::from(v))
}

/// Deterministic value identity for `countDistinct` (canonical JSON).
fn value_key(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

/// `min`/`max` over the contributed values: numeric values compare by value;
/// when no numeric value contributed, string values compare lexicographically
/// (ISO dates sort correctly); anything else contributes nothing. An empty
/// comparison set has no value.
fn min_max(kind: &TotalKind, values: &[Value]) -> Option<Value> {
    let numbers: Vec<Decimal> = values.iter().filter_map(numeric).collect();
    if !numbers.is_empty() {
        let pick = if kind == &TotalKind::Min {
            numbers.iter().copied().fold(Decimal::MAX, Decimal::min)
        } else {
            numbers.iter().copied().fold(Decimal::MIN, Decimal::max)
        };
        return Some(number(pick));
    }
    let strings: Vec<&str> = values
        .iter()
        .filter_map(|v| match v {
            Value::String(s) => Some(s.as_str()),
            _ => None,
        })
        .collect();
    let pick = if strings.is_empty() {
        return None;
    } else if kind == &TotalKind::Min {
        strings.iter().min()
    } else {
        strings.iter().max()
    };
    pick.map(|s| Value::String((*s).to_string()))
}

/// Sample (n−1) / population statistics on `Decimal` (the `maths` ops power
/// the square root). Fewer than the required observations → no value (sample
/// variance needs 2; population variance of a single value is 0, not a guess).
fn variance(kind: &TotalKind, numbers: &[Decimal]) -> Option<Decimal> {
    let sample = kind == &TotalKind::Var;
    if sample && numbers.len() < 2 {
        return None;
    }
    if numbers.is_empty() {
        return None;
    }
    let n = Decimal::from(numbers.len());
    let mean = numbers.iter().fold(Decimal::ZERO, |acc, v| acc + v) / n;
    let squares: Decimal = numbers
        .iter()
        .map(|v| {
            let diff = *v - mean;
            diff * diff
        })
        .fold(Decimal::ZERO, |acc, v| acc + v);
    let denominator = if sample { n - Decimal::ONE } else { n };
    Some(squares / denominator)
}

fn st_dev(kind: &TotalKind, numbers: &[Decimal]) -> Option<Decimal> {
    use rust_decimal::MathematicalOps;
    variance(kind, numbers).and_then(|v| v.sqrt())
}

/// The engine for one render pass. Built once per document; page buckets are
/// fed by the positioned paginator through [`TotalEngine::observe_row`].
pub(crate) struct TotalEngine<'a> {
    data: &'a Value,
    defs: Vec<TotalDef>,
    /// display node id → total index.
    display_by_node: HashMap<String, usize>,
    row_sources: Vec<Option<RowSource>>,
    /// Report-scope final buckets (final kinds only).
    report_buckets: Vec<Option<Value>>,
    /// Running kinds: the per-row series.
    running: Vec<RunningSeries>,
    /// Page buckets fed by the paginator: (total index, page) → bucket.
    page_buckets: HashMap<(usize, usize), Bucket>,
    /// Finalized page values, sealed once placement is done.
    page_values: HashMap<(usize, usize), Option<Value>>,
    /// Group buckets fed by the paginator (WP8): `(total index, signature)` →
    /// bucket. The bucket is complete once the walk is done (backends resolve
    /// after `paginate` returns) — no separate seal step.
    group_buckets: HashMap<(usize, String), Bucket>,
    /// Group running series (runningValue/rowNumber under group scope):
    /// `(total index, signature)` → the per-row series of that instance.
    group_running: HashMap<(usize, String), RunningSeries>,
    /// The groups of every repeat by alias: a group-scope total resolves its
    /// instance keys through the row source repeat's groups.
    repeat_groups_by_alias: HashMap<String, Vec<GroupDef>>,
    /// One row-filter evaluation per repeat node id (D014 / WP11): the kept
    /// source indices, computed the first time a consumer walks the source.
    filter_cache: HashMap<String, Vec<usize>>,
}

impl<'a> TotalEngine<'a> {
    pub(crate) fn build(ir: &ProjectIr, data: &'a Value) -> Self {
        let mut display_by_node: HashMap<String, usize> = HashMap::new();
        for (index, def) in ir.totals.iter().enumerate() {
            for node in &def.node_ids {
                display_by_node.entry(node.to_string()).or_insert(index);
            }
        }
        let row_sources: Vec<Option<RowSource>> =
            ir.totals.iter().map(|def| row_source(ir, def)).collect();
        let mut engine = Self {
            data,
            defs: ir.totals.clone(),
            display_by_node,
            row_sources,
            report_buckets: vec![None; ir.totals.len()],
            running: vec![RunningSeries::default(); ir.totals.len()],
            page_buckets: HashMap::new(),
            page_values: HashMap::new(),
            group_buckets: HashMap::new(),
            group_running: HashMap::new(),
            repeat_groups_by_alias: ir
                .repeats
                .iter()
                .map(|r| (r.alias.clone(), r.groups.clone()))
                .collect(),
            filter_cache: HashMap::new(),
        };
        for (index, def) in ir.totals.iter().enumerate() {
            if def.scope != TotalScope::Report || matches!(def.kind, TotalKind::Other(_)) {
                continue;
            }
            if def.kind.is_final() {
                let mut bucket = Bucket::default();
                for row in engine.rows_of(index) {
                    bucket.observe(engine.row_value(def, row));
                }
                engine.report_buckets[index] = bucket.finalize(&def.kind);
            } else {
                engine.accumulate_running(index, def);
            }
        }
        engine
    }

    /// The total a node displays, if any.
    pub(crate) fn total_of_node(&self, node_id: &str) -> Option<&TotalDef> {
        self.display_by_node
            .get(node_id)
            .map(|&index| &self.defs[index])
    }

    /// Every declared total (scripts address them by id).
    pub(crate) fn totals(&self) -> &[TotalDef] {
        &self.defs
    }

    /// The paginator feeds page buckets while it places repeat rows: every row
    /// of a page-scope total's row source lands in the page's bucket.
    pub(crate) fn observe_row(&mut self, alias: &str, row: &'a Value, page: usize) {
        for (index, def) in self.defs.iter().enumerate() {
            if def.scope != TotalScope::Page || matches!(def.kind, TotalKind::Other(_)) {
                continue;
            }
            let Some(source) = &self.row_sources[index] else {
                continue;
            };
            if source.alias != alias {
                continue;
            }
            let value = self.row_value(def, row);
            let bucket = self.page_buckets.entry((index, page)).or_default();
            bucket.observe(value);
        }
    }

    /// The paginator feeds **group** buckets while it places the rows of a
    /// repeat that carries groups (WP8): every group-scope total whose row
    /// source is this repeat and whose `resetOn` names one of the repeat's
    /// group keys accumulates the row into its instance bucket. `key_paths`
    /// are the repeat's group keys in nesting order; `keys` carries each
    /// level's key value for the row (missing → null); the engine derives the
    /// instance signature itself.
    pub(crate) fn observe_grouped_row(
        &mut self,
        alias: &str,
        row: &'a Value,
        key_paths: &[&str],
        keys: &[Value],
    ) {
        for (index, def) in self.defs.iter().enumerate() {
            if def.scope != TotalScope::Group || matches!(def.kind, TotalKind::Other(_)) {
                continue;
            }
            let Some(source) = &self.row_sources[index] else {
                continue;
            };
            if source.alias != alias {
                continue;
            }
            let Some(level) = group_level_of(def, key_paths, source) else {
                continue;
            };
            let signature = group_signature(&keys[..=level.min(keys.len().saturating_sub(1))]);
            let value = self.row_value(def, row);
            if def.kind.is_final() {
                self.group_buckets
                    .entry((index, signature))
                    .or_default()
                    .observe(value);
            } else {
                // Running kinds accumulate per instance: runningValue resets
                // with the group, rowNumber counts within it.
                let series = self.group_running.entry((index, signature)).or_default();
                if matches!(def.kind, TotalKind::RunningValue) {
                    let last = series
                        .values
                        .last()
                        .and_then(|v| v.as_ref())
                        .and_then(numeric)
                        .unwrap_or(Decimal::ZERO);
                    let cumulative = last + value.and_then(numeric).unwrap_or(Decimal::ZERO);
                    series.values.push(Some(number(cumulative)));
                } else {
                    series
                        .values
                        .push(Some(number_int(series.values.len() as u64 + 1)));
                }
                series.rows.push(row as *const Value);
            }
        }
    }

    /// Resolve the displayed value for a total display node.
    ///
    /// `page` is the page the node lands on (positioned backends); `None` in
    /// consumers without pagination. `Err(message)` is the honest placeholder
    /// (the caller reports a warning and renders the inert placeholder).
    pub(crate) fn display_value(
        &self,
        node_id: &str,
        scopes: &[Scope<'a>],
        page: Option<usize>,
    ) -> Result<Value, String> {
        if self.display_by_node.get(node_id).is_none() {
            return Err("not a total display node".to_string());
        }
        self.resolve_total(node_id, scopes, page)
    }

    /// Resolve a total by **total id** (script/`computeTotals` addressing) or
    /// by display-node id — the resolution rules are identical, only the
    /// index lookup differs.
    pub(crate) fn resolve_total(
        &self,
        key: &str,
        scopes: &[Scope<'a>],
        page: Option<usize>,
    ) -> Result<Value, String> {
        let index = match self.defs.iter().position(|d| d.id == key) {
            Some(index) => index,
            None => {
                let Some(&index) = self.display_by_node.get(key) else {
                    return Err(format!("total {key:?} is not in this document"));
                };
                index
            }
        };
        let def = &self.defs[index];
        if let TotalKind::Other(kind) = &def.kind {
            return Err(format!(
                "total \"{key}\" uses kind {kind:?} which this runtime does not evaluate"
            ));
        }
        match def.scope {
            TotalScope::Other(_) => {
                return Err(format!(
                    "total \"{}\" has {} scope; this runtime cannot resolve that bucket",
                    def.id,
                    def.scope.as_str()
                ));
            }
            TotalScope::Group => {
                // WP8 (docs/FORMAT.md §Totals §Groups): the bucket identity is
                // the group instance; the placement must carry the row of the
                // grouped repeat (a header/footer boundary row — the
                // paginator's group walk), and the row source repeat must
                // carry groups.
                return self.resolve_group_total(index, def, key, scopes);
            }
            TotalScope::Page => {
                let Some(page) = page else {
                    return Err(format!(
                        "total \"{}\" has page scope; only the positioned runtime paginates, so this consumer renders the placeholder",
                        def.id
                    ));
                };
                return match self.page_values.get(&(index, page)) {
                    Some(Some(value)) => Ok(value.clone()),
                    Some(None) => Err(format!(
                        "total \"{}\" has no value for page {}",
                        def.id,
                        page + 1
                    )),
                    None => Err(format!(
                        "total \"{}\" aggregated no rows on page {}",
                        def.id,
                        page + 1
                    )),
                };
            }
            TotalScope::Report => {}
        }
        // Report scope. Running kinds prefer the current row (identity match
        // against the collected series); anywhere else the final value.
        if !def.kind.is_final() {
            let series = &self.running[index];
            if let Some(source) = &self.row_sources[index] {
                if let Some((_, row)) = scopes
                    .iter()
                    .rev()
                    .find(|(alias, _)| alias == &source.alias)
                {
                    if let Some(position) = series
                        .rows
                        .iter()
                        .position(|ptr| std::ptr::eq(*ptr, *row as *const Value))
                    {
                        return match &series.values[position] {
                            Some(value) => Ok(value.clone()),
                            None => Err(format!(
                                "total \"{}\" has no value as of row {}",
                                def.id,
                                position + 1
                            )),
                        };
                    }
                }
            }
            return match series.values.iter().rev().find_map(|v| v.as_ref()) {
                Some(value) => Ok(value.clone()),
                None => Err(format!("total \"{}\" aggregated no rows", def.id)),
            };
        }
        self.report_buckets[index]
            .clone()
            .ok_or_else(|| format!("total \"{}\" has no value", def.id))
    }

    /// Group-scope resolution (WP8): the placement's row scope selects the group
    /// instance (the key values of the levels up to the total's `resetOn`
    /// key); final kinds read the completed bucket, running kinds the
    /// per-instance series. Outside a grouped placement (flow — groups are
    /// positioned-only —, exporters, `compute_totals`) this renders the
    /// honest placeholder.
    fn resolve_group_total(
        &self,
        index: usize,
        def: &TotalDef,
        key: &str,
        scopes: &[Scope<'a>],
    ) -> Result<Value, String> {
        let Some(source) = &self.row_sources[index] else {
            return Err(format!(
                "total \"{key}\" has group scope but aggregates no row source"
            ));
        };
        let Some(groups) = self.repeat_groups_by_alias.get(&source.alias) else {
            return Err(format!(
                "total \"{key}\" has group scope; its row source repeat ({:?}) carries no groups",
                source.alias
            ));
        };
        if groups.is_empty() {
            return Err(format!(
                "total \"{key}\" has group scope; its row source repeat ({:?}) carries no groups",
                source.alias
            ));
        }
        let Some((_, row)) = scopes
            .iter()
            .rev()
            .find(|(alias, _)| alias == &source.alias)
        else {
            return Err(format!(
                "total \"{key}\" has group scope; the placement carries no row of the grouped repeat ({:?}) — group totals resolve at the group boundaries the paginator prints",
                source.alias
            ));
        };
        let key_paths: Vec<&str> = groups.iter().map(|g| g.key_path.as_str()).collect();
        let Some(level) = group_level_of(def, &key_paths, source) else {
            return Err(format!(
                "total \"{key}\" resetOn {:?} names no group key of its row source",
                def.reset_on
            ));
        };
        let mut keys: Vec<Value> = Vec::with_capacity(level + 1);
        for group in &groups[..=level] {
            keys.push(group_key_value(group, source, row, self.data));
        }
        let signature = group_signature(&keys);
        if !def.kind.is_final() {
            let Some(series) = self.group_running.get(&(index, signature)) else {
                return Err(format!("total \"{key}\" aggregated no rows for its group"));
            };
            if let Some(position) = series
                .rows
                .iter()
                .position(|ptr| std::ptr::eq(*ptr, *row as *const Value))
            {
                return match &series.values[position] {
                    Some(value) => Ok(value.clone()),
                    None => Err(format!(
                        "total \"{key}\" has no value as of row {}",
                        position + 1
                    )),
                };
            }
            return Err(format!("total \"{key}\" has no value as of the placed row"));
        }
        match self.group_buckets.get(&(index, signature)) {
            Some(bucket) => bucket
                .finalize(&def.kind)
                .ok_or_else(|| format!("total \"{key}\" has no value for its group")),
            None => Err(format!("total \"{key}\" aggregated no rows for its group")),
        }
    }

    /// Running kinds: the per-row cumulative series (`runningValue` = running
    /// sum on `Decimal`; `rowNumber` = the 1-based row index).
    fn accumulate_running(&mut self, index: usize, def: &TotalDef) {
        let mut series = RunningSeries::default();
        let mut cumulative = Decimal::ZERO;
        for row in self.rows_of(index) {
            if let TotalKind::RunningValue = def.kind {
                if let Some(value) = self.row_value(def, row).and_then(numeric) {
                    cumulative += value;
                }
                series.values.push(Some(number(cumulative)));
            } else {
                series
                    .values
                    .push(Some(number_int(series.values.len() as u64 + 1)));
            }
            series.rows.push(row as *const Value);
        }
        self.running[index] = series;
    }

    fn rows_of(&mut self, index: usize) -> Vec<&'a Value> {
        let Some(source) = &self.row_sources[index] else {
            return Vec::new();
        };
        let Some(Value::Array(rows)) = self.data.get(&source.collection_path) else {
            return Vec::new();
        };
        let Some(filter) = source.filter.clone() else {
            return rows.iter().collect();
        };
        // The repeat's row filter (D014 / WP11, docs/FORMAT.md §Filters):
        // every consumer walking the source walks the selected rows. One
        // evaluation per repeat per engine build (the selection is pure —
        // the cursor never sees page state).
        let kept = self
            .filter_cache
            .entry(source.node_id.clone())
            .or_insert_with(|| {
                let mut warnings = Vec::new();
                crate::exprs::apply_repeat_filter(
                    self.data,
                    &source.node_id,
                    &filter,
                    &source.alias,
                    rows,
                    &mut warnings,
                )
            });
        kept.iter().map(|&i| &rows[i]).collect()
    }

    /// Row-relative value of `fieldPath` against one row (FORMAT.md §Totals).
    fn row_value(&self, def: &TotalDef, row: &'a Value) -> Option<&'a Value> {
        let parts: Vec<&str> = def
            .field_path
            .split('.')
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            return None;
        }
        let head = parts[0];
        let Some(source) = self.row_source_for(def) else {
            return walk_value(row, &parts);
        };
        let key_parts: Vec<&str> = if head == source.alias || source.collection_head == head {
            parts[1..].to_vec()
        } else {
            parts.clone()
        };
        if key_parts.is_empty() {
            // Alias-only path: the row itself (count of that repeat's rows).
            return Some(row);
        }
        walk_value(row, &key_parts).or_else(|| walk_value(self.data, &parts))
    }

    fn row_source_for(&self, def: &TotalDef) -> Option<&RowSource> {
        self.defs
            .iter()
            .position(|d| d.id == def.id)
            .and_then(|index| self.row_sources.get(index).and_then(|s| s.as_ref()))
    }

    /// Freezes the page buckets after placement (the paginator calls this once
    /// the body walk is done; display resolution then reads `page_values`).
    pub(crate) fn seal_page_buckets(&mut self) {
        let keys: Vec<(usize, usize)> = self.page_buckets.keys().copied().collect();
        for (index, page) in keys {
            let def = &self.defs[index];
            let value = self.page_buckets[&(index, page)].finalize(&def.kind);
            self.page_values.insert((index, page), value);
        }
    }
}

/// The row source of one total (FORMAT.md §Totals): alias head, then
/// collection head, then the primary repeat (first body-level repeat in
/// document order).
fn row_source(ir: &ProjectIr, def: &TotalDef) -> Option<RowSource> {
    let head = def
        .field_path
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if !head.is_empty() {
        if let Some(repeat) = ir
            .repeats
            .iter()
            .find(|r| !r.alias.is_empty() && r.alias == head)
        {
            return Some(source_of(repeat));
        }
        if let Some(repeat) = ir.repeats.iter().find(|r| {
            r.collection_path
                .split('.')
                .next()
                .is_some_and(|c| c == head)
        }) {
            return Some(source_of(repeat));
        }
    }
    let primary = primary_repeat(&ir.document)?;
    ir.repeats
        .iter()
        .find(|r| r.node_id.as_str() == primary.id.as_str())
        .map(source_of)
}

pub(crate) fn source_of(repeat: &Repeat) -> RowSource {
    RowSource {
        collection_head: repeat
            .collection_path
            .split('.')
            .next()
            .unwrap_or("")
            .to_string(),
        alias: repeat.alias.clone(),
        collection_path: repeat.collection_path.clone(),
        node_id: repeat.node_id.to_string(),
        filter: repeat.filter.as_ref().map(|e| e.source.clone()),
    }
}

/// The first body-level `repeat` node in document order (page header/footer
/// roles are not body).
pub(crate) fn primary_repeat(node: &Node) -> Option<&Node> {
    if node.kind == NodeKind::Repeat && node.role.is_none() {
        return Some(node);
    }
    if node.role.is_some() {
        return None;
    }
    node.children.iter().flatten().find_map(primary_repeat)
}

pub(crate) fn walk_value<'a>(value: &'a Value, parts: &[&str]) -> Option<&'a Value> {
    let mut current = value;
    for part in parts {
        current = match current {
            Value::Object(map) => map.get(*part)?,
            Value::Array(list) => {
                let index: usize = part.parse().ok()?;
                list.get(index)?
            }
            _ => return None,
        };
    }
    Some(current)
}
/// The repeat's group level a total's `resetOn` names: the group whose
/// row-relative key path equals the row-relative `resetOn` (alias/collection
/// heads stripped on both sides). `key_paths` are the row source repeat's
/// group keys in nesting order.
fn group_level_of(def: &TotalDef, key_paths: &[&str], source: &RowSource) -> Option<usize> {
    let reset_on = def.reset_on.as_deref()?;
    let normalized = row_relative(reset_on, source);
    key_paths
        .iter()
        .position(|path| row_relative(path, source) == normalized)
}

/// Row-relative value of a group `keyPath` against one row (same rules as
/// `row_value`): head stripped when it matches the row source, the value falls
/// through to the data root, and a missing value is `null` (determined, not
/// invented — two rows without the key belong to the same group).
fn group_key_value(group: &GroupDef, source: &RowSource, row: &Value, data: &Value) -> Value {
    let parts: Vec<&str> = group
        .key_path
        .split('.')
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return Value::Null;
    }
    let head = parts[0];
    let key_parts: Vec<&str> = if head == source.alias || source.collection_head == head {
        parts[1..].to_vec()
    } else {
        parts.clone()
    };
    if key_parts.is_empty() {
        return Value::Null;
    }
    walk_value(row, &key_parts)
        .or_else(|| walk_value(data, &parts))
        .cloned()
        .unwrap_or(Value::Null)
}

/// The public engine entry for hosts (the `@rpt-studio/runtime` glue feeds the
/// exporter engine calls with it): the report-scope values of every total,
/// keyed by total id. Page-scope buckets need pagination - the positioned
/// runtime computes them while rendering, never here; group scope needs the
/// repeat groups (WP8). Both come back as `UnresolvedTotal` warnings instead
/// of guessed values.
pub fn compute_totals(ir: &ProjectIr, data: &Value) -> ComputeTotalsResult {
    let engine = TotalEngine::build(ir, data);
    let mut values = std::collections::BTreeMap::new();
    let mut warnings = Vec::new();
    for def in &ir.totals {
        match engine.resolve_total(&def.id, &[], None) {
            Ok(value) => {
                values.insert(def.id.clone(), value);
            }
            Err(message) => {
                warnings.push(RuntimeWarning {
                    node_id: def
                        .node_ids
                        .first()
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| def.id.clone()),
                    code: WarningCode::UnresolvedTotal,
                    message,
                });
            }
        }
    }
    ComputeTotalsResult { values, warnings }
}

/// The `computeTotals` envelope: report-scope values keyed by total id plus
/// the same honest warnings the renderer reports.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputeTotalsResult {
    pub values: std::collections::BTreeMap<String, Value>,
    pub warnings: Vec<RuntimeWarning>,
}
