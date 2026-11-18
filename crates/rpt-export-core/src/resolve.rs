//! Resolve document nodes against bindings/repeats/conditions (port of `exporters/core/resolve.ts`).

use rpt_core::{
    field_format_for, Condition, ConditionOperator, Field, FieldFormat, Frame, Node, NodeKind,
    ProjectIr, SectionRole, TableDef, Visibility,
};
use std::collections::HashMap;

/// One group of a repeat (D014 / WP8, docs/FORMAT.md §Groups), bands resolved:
/// the positioned paginator reads the key/order/repeat flags and places the
/// band subtrees at the group boundaries; the exporters wrap them in the
/// target's group-start/end construct.
#[derive(Debug, Clone)]
pub struct ResolvedGroup {
    pub id: String,
    /// Row-relative key path (same head rules as `totals[].fieldPath`).
    pub key_path: String,
    pub sort_dir: rpt_core::SortDir,
    /// Re-print the header when the group continues on the next page.
    pub repeat_header: bool,
    /// Band printed when the group opens (frame relative to the repeat
    /// content box; the group's first row is the active loop scope).
    pub header: Option<ResolvedNode>,
    /// Band printed when the group closes (the last row is the active scope).
    pub footer: Option<ResolvedNode>,
}

/// The resolved grid of a table node (D014 / WP9, docs/FORMAT.md §Tables):
/// column widths (mm) and rows of spanned cells with resolved subtrees.
#[derive(Debug, Clone)]
pub struct ResolvedTable {
    pub columns: Vec<rpt_core::Mm>,
    pub rows: Vec<ResolvedTableRow>,
}

#[derive(Debug, Clone)]
pub struct ResolvedTableRow {
    pub cells: Vec<ResolvedTableCell>,
}

#[derive(Debug, Clone)]
pub struct ResolvedTableCell {
    pub children: Vec<ResolvedNode>,
    pub col_span: Option<u32>,
    pub row_span: Option<u32>,
    pub style_hints: Option<rpt_core::NodeStyle>,
}

#[derive(Debug, Clone)]
pub enum ResolvedNode {
    Section {
        id: String,
        style_hints: Option<rpt_core::NodeStyle>,
        children: Vec<ResolvedNode>,
        /// Positioned layout only (schema `"1"`); flow consumers ignore it.
        frame: Option<Frame>,
        /// Positioned layout only: `pageHeader`/`pageFooter` stamp.
        role: Option<SectionRole>,
        /// Visibility guard (`visibilities[]`, D014 / WP7): the node is hidden
        /// where the script evaluates truthy; `expr: None` = unresolved guard
        /// (hidden, honest ledger row).
        visibility: Option<Visibility>,
    },
    Text {
        id: String,
        text: String,
        /// Rich runs (D014 / WP9, docs/FORMAT.md §Runs): the alternative
        /// content shape of a text node — exactly one of `text`/`runs` is
        /// non-`None` (the IR validates it).
        runs: Option<Vec<rpt_core::TextRun>>,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
    },
    /// Embedded media leaf (D014 / WP9, docs/FORMAT.md §Images): the node
    /// references an `assets[]` entry by id; `None` = a placement without
    /// data (honest empty box, runtime warning).
    Image {
        id: String,
        asset_id: Option<String>,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
    },
    /// Grid leaf (D014 / WP9, docs/FORMAT.md §Tables): the resolved grid with
    /// full cell subtrees (cell fields resolve their bindings like any node).
    Table {
        id: String,
        table: ResolvedTable,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
    },
    Field {
        id: String,
        path: Option<String>,
        /// Lowered script (`bindings[].expr`, D014 / WP5): the node's data
        /// source is a Rhai script evaluated on the engine. `fieldPath` stays
        /// empty for script bindings (exactly one data source per node).
        expr: Option<String>,
        /// Declared display format (WP6, docs/FORMAT.md §Formatting): attached
        /// only to path-bound nodes — expr and total display nodes resolve
        /// their value elsewhere and never carry one.
        format: Option<FieldFormat>,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
    },
    /// Boolean leaf (D014 / WP10, docs/FORMAT.md §Checkbox): the value
    /// resolves through the bindings registry exactly like a field — `path`
    /// or a lowered `expr` script. No display format (the value is a boolean,
    /// never formatted).
    Checkbox {
        id: String,
        path: Option<String>,
        expr: Option<String>,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
    },
    /// Symbol leaf (D014 / WP10, docs/FORMAT.md §Barcode): the closed
    /// symbology rides the node def; the value resolves through the bindings
    /// registry exactly like a field — `path` or a lowered `expr` script. No
    /// display format (the encoder takes the raw text).
    Barcode {
        id: String,
        symbology: rpt_core::BarcodeSymbology,
        path: Option<String>,
        expr: Option<String>,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
    },
    /// Pivot leaf (D014 / WP10, docs/FORMAT.md §Crosstab): the closed def
    /// rides the node; the matrix aggregates at render time over the row
    /// source. No binding (the def paths are the data source) and no display
    /// format (the cells format by the measure path's catalog entry).
    Crosstab {
        id: String,
        def: rpt_core::CrosstabDef,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
    },
    /// Chart leaf (D014 / WP10, docs/FORMAT.md §Chart): the closed def rides
    /// the node; the points aggregate at render time over the row source. No
    /// binding (the def paths are the data source) and no display format.
    Chart {
        id: String,
        def: rpt_core::ChartDef,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
    },
    Repeat {
        id: String,
        collection_path: String,
        alias: String,
        /// Groups (D014 / WP8, docs/FORMAT.md §Groups): the repeat's group
        /// definitions in nesting order, bands resolved as full subtrees.
        groups: Vec<ResolvedGroup>,
        /// Row filter (D014 / WP11, docs/FORMAT.md §Filters): the lowered
        /// Rhai script of the source record selection — the host drops the
        /// rows where the script is not truthy. `None` = no filter (an
        /// unlowered selection stays an honest ledger row, the template never
        /// sees the source formula).
        filter: Option<String>,
        style_hints: Option<rpt_core::NodeStyle>,
        children: Vec<ResolvedNode>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
    },
    Conditional {
        id: String,
        /// `None` marks an unbound conditional (no `conditions` entry): exporters
        /// render children once + an honest placeholder comment.
        condition: Option<Condition>,
        style_hints: Option<rpt_core::NodeStyle>,
        children: Vec<ResolvedNode>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
    },
}

// path === None marks an unbound field; an empty collectionPath marks an unbound
// repeat; condition === None marks an unbound conditional. Exporters render all of
// them honestly as placeholders instead of inventing syntax.
pub fn resolve_document(ir: &ProjectIr) -> ResolvedNode {
    resolve_subtree(ir, &ir.document)
}

/// Resolves **any** node of the project (document tree, or a group-band
/// subtree of the repeats registry — WP8) against the registries. Band
/// subtrees carry their own bindings/guards; the paginator resolves them the
/// same way the document tree is resolved.
pub fn resolve_subtree(ir: &ProjectIr, node: &Node) -> ResolvedNode {
    let mut field_by_node: HashMap<String, String> = HashMap::new();
    let mut expr_by_node: HashMap<String, String> = HashMap::new();
    for binding in &ir.bindings {
        field_by_node.insert(binding.node_id.to_string(), binding.field_path.clone());
        if let Some(expr) = &binding.expr {
            expr_by_node.insert(binding.node_id.to_string(), expr.source.clone());
        }
    }
    let mut repeat_by_node: HashMap<String, (String, String)> = HashMap::new();
    for rep in &ir.repeats {
        repeat_by_node.insert(
            rep.node_id.to_string(),
            (rep.collection_path.clone(), rep.alias.clone()),
        );
    }
    let mut condition_by_node: HashMap<String, Condition> = HashMap::new();
    for cond in &ir.conditions {
        condition_by_node.insert(cond.node_id.to_string(), cond.clone());
    }
    let mut visibility_by_node: HashMap<String, Visibility> = HashMap::new();
    for visibility in &ir.visibilities {
        visibility_by_node.insert(visibility.node_id.to_string(), visibility.clone());
    }
    let mut filter_by_node: HashMap<String, String> = HashMap::new();
    for rep in &ir.repeats {
        if let Some(filter) = &rep.filter {
            filter_by_node.insert(rep.node_id.to_string(), filter.source.clone());
        }
    }
    walk(
        node,
        &ir.fields,
        &field_by_node,
        &expr_by_node,
        &repeat_by_node,
        &condition_by_node,
        &visibility_by_node,
        &filter_by_node,
        Some(&ir.repeats),
    )
}

fn walk(
    node: &Node,
    field_defs: &[Field],
    fields: &HashMap<String, String>,
    exprs: &HashMap<String, String>,
    repeats: &HashMap<String, (String, String)>,
    conditions: &HashMap<String, Condition>,
    visibilities: &HashMap<String, Visibility>,
    filters: &HashMap<String, String>,
    ir_repeats: Option<&[rpt_core::Repeat]>,
) -> ResolvedNode {
    let frame = node.frame.clone();
    let role = node.role;
    let visibility = visibilities.get(node.id.as_str()).cloned();
    let children = |children: &Option<Vec<Node>>| -> Vec<ResolvedNode> {
        children
            .iter()
            .flatten()
            .map(|c| {
                walk(
                    c,
                    field_defs,
                    fields,
                    exprs,
                    repeats,
                    conditions,
                    visibilities,
                    filters,
                    ir_repeats,
                )
            })
            .collect()
    };
    match node.kind {
        NodeKind::Section => ResolvedNode::Section {
            id: node.id.to_string(),
            style_hints: node.style_hints.clone(),
            children: children(&node.children),
            frame,
            role,
            visibility,
        },
        NodeKind::Repeat => {
            let (collection_path, alias) =
                repeats.get(node.id.as_str()).cloned().unwrap_or_default();
            // The groups registry (WP8): bands resolve as full subtrees (their
            // bindings/guards ride the same registries).
            let groups = ir_repeats
                .and_then(|regs| regs.iter().find(|r| r.node_id.as_str() == node.id.as_str()))
                .map(|r| {
                    r.groups
                        .iter()
                        .map(|g| ResolvedGroup {
                            id: g.id.clone(),
                            key_path: g.key_path.clone(),
                            sort_dir: g.sort_dir.clone(),
                            repeat_header: g.repeat_header,
                            header: g.header.as_ref().map(|b| {
                                walk(
                                    b,
                                    field_defs,
                                    fields,
                                    exprs,
                                    repeats,
                                    conditions,
                                    visibilities,
                                    filters,
                                    ir_repeats,
                                )
                            }),
                            footer: g.footer.as_ref().map(|b| {
                                walk(
                                    b,
                                    field_defs,
                                    fields,
                                    exprs,
                                    repeats,
                                    conditions,
                                    visibilities,
                                    filters,
                                    ir_repeats,
                                )
                            }),
                        })
                        .collect()
                })
                .unwrap_or_default();
            // The row filter (WP11, docs/FORMAT.md §Filters): the lowered
            // script travels by node id — the host drops the non-truthy rows.
            let filter = filters.get(node.id.as_str()).cloned();
            ResolvedNode::Repeat {
                id: node.id.to_string(),
                collection_path,
                alias,
                groups,
                filter,
                style_hints: node.style_hints.clone(),
                children: children(&node.children),
                frame,
                role,
                visibility,
            }
        }
        NodeKind::Conditional => ResolvedNode::Conditional {
            id: node.id.to_string(),
            condition: conditions.get(node.id.as_str()).cloned(),
            style_hints: node.style_hints.clone(),
            children: children(&node.children),
            frame,
            role,
            visibility,
        },
        NodeKind::Text => ResolvedNode::Text {
            id: node.id.to_string(),
            text: node.text.clone().unwrap_or_default(),
            runs: node.runs.clone(),
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
        },
        NodeKind::Image => ResolvedNode::Image {
            id: node.id.to_string(),
            asset_id: node.asset_id.clone(),
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
        },
        NodeKind::Table => {
            let table = node.table.clone().unwrap_or(TableDef {
                columns: Vec::new(),
                rows: Vec::new(),
            });
            ResolvedNode::Table {
                id: node.id.to_string(),
                table: ResolvedTable {
                    columns: table.columns,
                    rows: table
                        .rows
                        .into_iter()
                        .map(|row| ResolvedTableRow {
                            cells: row
                                .cells
                                .into_iter()
                                .map(|cell| ResolvedTableCell {
                                    children: cell
                                        .children
                                        .iter()
                                        .map(|c| {
                                            walk(
                                                c,
                                                field_defs,
                                                fields,
                                                exprs,
                                                repeats,
                                                conditions,
                                                visibilities,
                                                filters,
                                                ir_repeats,
                                            )
                                        })
                                        .collect(),
                                    col_span: cell.col_span,
                                    row_span: cell.row_span,
                                    style_hints: cell.style_hints,
                                })
                                .collect(),
                        })
                        .collect(),
                },
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
            }
        }
        NodeKind::Field => {
            // Empty fieldPath counts as unbound (`|| null` in the TS baseline).
            let path = fields
                .get(node.id.as_str())
                .filter(|p| !p.is_empty())
                .cloned();
            let expr = exprs.get(node.id.as_str()).cloned();
            // WP6 (docs/FORMAT.md §Formatting): a path-bound node carries the
            // declared display format (exact catalog match, then the
            // alias-stripped path); expr bindings never do.
            let format = match (&path, &expr) {
                (Some(path), None) => field_format_for(field_defs, path).cloned(),
                _ => None,
            };
            ResolvedNode::Field {
                id: node.id.to_string(),
                path,
                expr,
                format,
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
            }
        }
        NodeKind::Checkbox => {
            // D014 / WP10 (docs/FORMAT.md §Checkbox): the boolean value
            // resolves through the same bindings registry — path or expr,
            // exactly one data source (the IR validates it). No format: a
            // boolean is never run through the display-format engine.
            let path = fields
                .get(node.id.as_str())
                .filter(|p| !p.is_empty())
                .cloned();
            let expr = exprs.get(node.id.as_str()).cloned();
            ResolvedNode::Checkbox {
                id: node.id.to_string(),
                path,
                expr,
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
            }
        }
        NodeKind::Barcode => {
            // D014 / WP10 (docs/FORMAT.md §Barcode): the value resolves
            // through the same bindings registry — path or expr, exactly one
            // data source (the IR validates it). No format: the encoder takes
            // the raw text. The symbology is the closed def (validate
            // guarantees its presence; the defensive default keeps lenient
            // readers honest about the general-purpose symbology).
            let symbology = node.barcode.clone().unwrap_or_default().symbology;
            let path = fields
                .get(node.id.as_str())
                .filter(|p| !p.is_empty())
                .cloned();
            let expr = exprs.get(node.id.as_str()).cloned();
            ResolvedNode::Barcode {
                id: node.id.to_string(),
                symbology,
                path,
                expr,
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
            }
        }
        NodeKind::Crosstab => {
            // D014 / WP10 (docs/FORMAT.md §Crosstab): the def is the data
            // source (validate guarantees its presence and its shape — one
            // row key, one column key, one measure, a finalizable agg).
            ResolvedNode::Crosstab {
                id: node.id.to_string(),
                def: node.crosstab.clone().unwrap_or(rpt_core::CrosstabDef {
                    row_key_path: String::new(),
                    col_key_path: String::new(),
                    measure_path: String::new(),
                    agg: rpt_core::TotalKind::Count,
                    totals: None,
                    grid: false,
                    suppress_empty_rows: false,
                    suppress_empty_columns: false,
                }),
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
            }
        }
        NodeKind::Chart => {
            // D014 / WP10 (docs/FORMAT.md §Chart): the def is the data source
            // (validate guarantees its presence and its shape — one kind, one
            // category path, finalizable series aggs).
            ResolvedNode::Chart {
                id: node.id.to_string(),
                def: node.chart.clone().unwrap_or(rpt_core::ChartDef {
                    kind: rpt_core::ChartKind::Bar,
                    category_path: String::new(),
                    series: Vec::new(),
                }),
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
            }
        }
    }
}
pub fn root_children(root: &ResolvedNode) -> Vec<ResolvedNode> {
    match root {
        ResolvedNode::Section { children, .. } => children.clone(),
        other => vec![other.clone()],
    }
}

pub fn node_id(node: &ResolvedNode) -> &str {
    match node {
        ResolvedNode::Section { id, .. }
        | ResolvedNode::Text { id, .. }
        | ResolvedNode::Field { id, .. }
        | ResolvedNode::Repeat { id, .. }
        | ResolvedNode::Conditional { id, .. }
        | ResolvedNode::Image { id, .. }
        | ResolvedNode::Table { id, .. }
        | ResolvedNode::Checkbox { id, .. }
        | ResolvedNode::Barcode { id, .. }
        | ResolvedNode::Crosstab { id, .. }
        | ResolvedNode::Chart { id, .. } => id,
    }
}

/// The visibility guard of a node (`visibilities[]`, D014 / WP7): `None` = no
/// guard (always visible); `Some(visibility)` — `expr: Some(script)` = the
/// lowered hide-when script, `expr: None` = unresolved guard (hidden, honest
/// ledger row).
pub fn node_visibility(node: &ResolvedNode) -> Option<&Visibility> {
    match node {
        ResolvedNode::Section { visibility, .. }
        | ResolvedNode::Text { visibility, .. }
        | ResolvedNode::Field { visibility, .. }
        | ResolvedNode::Repeat { visibility, .. }
        | ResolvedNode::Conditional { visibility, .. }
        | ResolvedNode::Image { visibility, .. }
        | ResolvedNode::Table { visibility, .. }
        | ResolvedNode::Checkbox { visibility, .. }
        | ResolvedNode::Barcode { visibility, .. }
        | ResolvedNode::Crosstab { visibility, .. }
        | ResolvedNode::Chart { visibility, .. } => visibility.as_ref(),
    }
}

pub fn node_style_hints(node: &ResolvedNode) -> Option<&rpt_core::NodeStyle> {
    match node {
        ResolvedNode::Section { style_hints, .. }
        | ResolvedNode::Text { style_hints, .. }
        | ResolvedNode::Field { style_hints, .. }
        | ResolvedNode::Repeat { style_hints, .. }
        | ResolvedNode::Conditional { style_hints, .. }
        | ResolvedNode::Image { style_hints, .. }
        | ResolvedNode::Table { style_hints, .. }
        | ResolvedNode::Checkbox { style_hints, .. }
        | ResolvedNode::Barcode { style_hints, .. }
        | ResolvedNode::Crosstab { style_hints, .. }
        | ResolvedNode::Chart { style_hints, .. } => style_hints.as_ref(),
    }
}

/// The lowered script of a field node, if its binding is a script
/// (D014 / WP5 — the exporters emit an engine call for these).
pub fn node_expr(node: &ResolvedNode) -> Option<&str> {
    match node {
        ResolvedNode::Field { expr, .. } => expr.as_deref(),
        _ => None,
    }
}

/// The row filter of a repeat (D014 / WP11, docs/FORMAT.md §Filters): the
/// lowered Rhai script the host evaluates per row — truthy keeps the row.
/// `None` on every other node kind and on repeats without a filter.
pub fn node_filter(node: &ResolvedNode) -> Option<&str> {
    match node {
        ResolvedNode::Repeat { filter, .. } => filter.as_deref(),
        _ => None,
    }
}

/// The declared display format of a field node (WP6, docs/FORMAT.md
/// §Formatting): path-bound nodes only — `None` on expr bindings and every
/// other node kind.
pub fn node_format(node: &ResolvedNode) -> Option<&FieldFormat> {
    match node {
        ResolvedNode::Field { format, .. } => format.as_ref(),
        _ => None,
    }
}

/// Positioned layout fields (schema `"1"`); `None` on flow documents.
pub fn node_frame(node: &ResolvedNode) -> Option<&Frame> {
    match node {
        ResolvedNode::Section { frame, .. }
        | ResolvedNode::Text { frame, .. }
        | ResolvedNode::Field { frame, .. }
        | ResolvedNode::Repeat { frame, .. }
        | ResolvedNode::Conditional { frame, .. }
        | ResolvedNode::Image { frame, .. }
        | ResolvedNode::Table { frame, .. }
        | ResolvedNode::Checkbox { frame, .. }
        | ResolvedNode::Barcode { frame, .. }
        | ResolvedNode::Crosstab { frame, .. }
        | ResolvedNode::Chart { frame, .. } => frame.as_ref(),
    }
}

/// The rich runs of a text node (D014 / WP9, docs/FORMAT.md §Runs): `None` on
/// plain text and every other node kind.
pub fn node_runs(node: &ResolvedNode) -> Option<&[rpt_core::TextRun]> {
    match node {
        ResolvedNode::Text { runs, .. } => runs.as_deref(),
        _ => None,
    }
}

/// The asset id an image node references (D014 / WP9, docs/FORMAT.md
/// §Images): `None` on every other kind and on placements without data.
pub fn node_asset_id(node: &ResolvedNode) -> Option<&str> {
    match node {
        ResolvedNode::Image { asset_id, .. } => asset_id.as_deref(),
        _ => None,
    }
}

/// The resolved grid of a table node (D014 / WP9, docs/FORMAT.md §Tables).
pub fn node_table(node: &ResolvedNode) -> Option<&ResolvedTable> {
    match node {
        ResolvedNode::Table { table, .. } => Some(table),
        _ => None,
    }
}

pub fn node_role(node: &ResolvedNode) -> Option<SectionRole> {
    match node {
        ResolvedNode::Section { role, .. } => *role,
        _ => None,
    }
}

/// Condition emission pre-dispatch: `None` when unbound or carried by an unknown
/// operator (exporters then render children once + an honest placeholder).
pub fn known_condition(
    condition: Option<&Condition>,
) -> Option<(&str, &ConditionOperator, Option<&serde_json::Value>)> {
    let condition = condition?;
    if condition.field_path.trim().is_empty() {
        return None;
    }
    match &condition.operator {
        ConditionOperator::Other(_) => None,
        op => Some((condition.field_path.as_str(), op, condition.value.as_ref())),
    }
}
