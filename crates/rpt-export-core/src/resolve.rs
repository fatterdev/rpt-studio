//! Resolve document nodes against bindings/repeats/conditions (port of `exporters/core/resolve.ts`).

use rpt_core::{
    Condition, ConditionOperator, Field, FieldFormat, Frame, Node, NodeKind, ProjectIr,
    SectionRole, TableDef, Visibility,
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
    /// Calendar-period bucketing of the key (PR5, docs/FORMAT.md §Groups):
    /// the host buckets the key value to its period start before sorting and
    /// breaking.
    pub period: Option<rpt_core::v2::GroupPeriod>,
    pub sort_dir: rpt_core::SortDir,
    /// Re-print the header when the group continues on the next page.
    pub repeat_header: bool,
    /// Group pagination options (D018 / CE3, docs/FORMAT.md §Groups).
    pub keep_together: bool,
    pub visible_groups_per_page: Option<u32>,
    pub start_new_page: bool,
    pub union: rpt_core::v2::GroupUnion,
    pub min_height_to_start_new_page: f64,
    pub reset_page_number: bool,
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
        /// (hidden, `Open` ledger row).
        visibility: Option<Visibility>,
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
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
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
    },
    /// Embedded media leaf (D014 / WP9, docs/FORMAT.md §Images): the node
    /// references an `assets[]` entry by id; `None` = a placement without
    /// data (empty box, runtime warning).
    Image {
        id: String,
        asset_id: Option<String>,
        /// Data-bound image (D018 / CE3, docs/FORMAT.md §Images): the path
        /// resolving to a `data:` URI/base64 payload per row (a blob field).
        /// `None` = a static asset reference (or a placement without data).
        data_path: Option<String>,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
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
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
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
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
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
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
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
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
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
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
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
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
    },
    /// Gauge leaf (D018 / CE3, docs/FORMAT.md §Gauge): the closed def rides
    /// the node; the value resolves per placement from its path.
    Gauge {
        id: String,
        def: rpt_core::v2::GaugeDef,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
    },
    /// Sparkline leaf (D018 / CE3, docs/FORMAT.md §Sparkline): the closed def
    /// rides the node; the points aggregate at render time.
    Sparkline {
        id: String,
        def: rpt_core::v2::SparklineDef,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
    },
    /// Map leaf (D018 / CE3, docs/FORMAT.md §Map): the closed choropleth def;
    /// the feature geometry is host data (GeoJSON polygons).
    Map {
        id: String,
        def: rpt_core::v2::MapDef,
        style_hints: Option<rpt_core::NodeStyle>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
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
        /// unlowered selection stays an `Open` ledger row, the template never
        /// sees the source formula).
        filter: Option<String>,
        style_hints: Option<rpt_core::NodeStyle>,
        children: Vec<ResolvedNode>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
    },
    Conditional {
        id: String,
        /// `None` marks an unbound conditional (no `conditions` entry): exporters
        /// fail the strict pass with `condition.operator`.
        condition: Option<Condition>,
        style_hints: Option<rpt_core::NodeStyle>,
        children: Vec<ResolvedNode>,
        frame: Option<Frame>,
        role: Option<SectionRole>,
        visibility: Option<Visibility>,
        /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles):
        /// ordered; the first truthy condition overlays its style on
        /// `style_hints` at placement time.
        style_when: Vec<rpt_core::v2::StyleWhenRule>,
    },
}

// path === None marks an unbound field; an empty collectionPath marks an unbound
// repeat; condition === None marks an unbound conditional. Exporters render all of
// them as structured `condition.operator` errors instead of inventing syntax.
pub fn resolve_document(ir: &ProjectIr) -> ResolvedNode {
    resolve_subtree(ir, &ir.document)
}

/// Exact catalog format lookup: the full path first (an exact match stops even
/// when it declares no format), then the path with its first segment stripped.
/// Case-sensitive; never guesses.
fn exact_field_format(fields: &[Field], path: &str) -> Option<FieldFormat> {
    if let Some(field) = fields.iter().find(|field| field.path == path) {
        return field.format.clone();
    }
    let (_, rest) = path.split_once('.')?;
    fields
        .iter()
        .find(|field| field.path == rest)
        .and_then(|field| field.format.clone())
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
        &WalkContext {
            field_defs: &ir.fields,
            fields: &field_by_node,
            exprs: &expr_by_node,
            repeats: &repeat_by_node,
            conditions: &condition_by_node,
            visibilities: &visibility_by_node,
            filters: &filter_by_node,
            ir_repeats: Some(&ir.repeats),
        },
        node,
    )
}

/// The resolved registries one resolve pass threads through the recursive
/// walker.
struct WalkContext<'a> {
    field_defs: &'a [Field],
    fields: &'a HashMap<String, String>,
    exprs: &'a HashMap<String, String>,
    repeats: &'a HashMap<String, (String, String)>,
    conditions: &'a HashMap<String, Condition>,
    visibilities: &'a HashMap<String, Visibility>,
    filters: &'a HashMap<String, String>,
    ir_repeats: Option<&'a [rpt_core::Repeat]>,
}

fn walk(ctx: &WalkContext<'_>, node: &Node) -> ResolvedNode {
    let frame = node.frame.clone();
    let role = node.role;
    let visibility = ctx.visibilities.get(node.id.as_str()).cloned();
    let children = |children: &Option<Vec<Node>>| -> Vec<ResolvedNode> {
        children.iter().flatten().map(|c| walk(ctx, c)).collect()
    };
    match node.kind {
        NodeKind::Section => ResolvedNode::Section {
            id: node.id.to_string(),
            style_hints: node.style_hints.clone(),
            children: children(&node.children),
            frame,
            role,
            visibility,
            style_when: Vec::new(),
        },
        NodeKind::Repeat => {
            let (collection_path, alias) = ctx
                .repeats
                .get(node.id.as_str())
                .cloned()
                .unwrap_or_default();
            // The groups registry (WP8): bands resolve as full subtrees (their
            // bindings/guards ride the same registries).
            let groups = ctx
                .ir_repeats
                .and_then(|regs| regs.iter().find(|r| r.node_id.as_str() == node.id.as_str()))
                .map(|r| {
                    r.groups
                        .iter()
                        .map(|g| ResolvedGroup {
                            id: g.id.clone(),
                            key_path: g.key_path.clone(),
                            period: g.period,
                            sort_dir: g.sort_dir.clone(),
                            repeat_header: g.repeat_header,
                            keep_together: g.keep_together.unwrap_or(false),
                            visible_groups_per_page: g
                                .visible_groups_per_page
                                .filter(|cap| *cap > 0),
                            start_new_page: g.start_new_page.unwrap_or(false),
                            union: g.union.unwrap_or(rpt_core::v2::GroupUnion::None),
                            min_height_to_start_new_page: g
                                .min_height_to_start_new_page
                                .as_ref()
                                .map(|mm| mm.as_f64())
                                .unwrap_or(0.0),
                            reset_page_number: g.reset_page_number.unwrap_or(false),
                            header: g.header.as_ref().map(|b| walk(ctx, b)),
                            footer: g.footer.as_ref().map(|b| walk(ctx, b)),
                        })
                        .collect()
                })
                .unwrap_or_default();
            // The row filter (WP11, docs/FORMAT.md §Filters): the lowered
            // script travels by node id — the host drops the non-truthy rows.
            let filter = ctx.filters.get(node.id.as_str()).cloned();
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
                style_when: Vec::new(),
            }
        }
        NodeKind::Conditional => ResolvedNode::Conditional {
            id: node.id.to_string(),
            condition: ctx.conditions.get(node.id.as_str()).cloned(),
            style_hints: node.style_hints.clone(),
            children: children(&node.children),
            frame,
            role,
            visibility,
            style_when: Vec::new(),
        },
        NodeKind::Text => ResolvedNode::Text {
            id: node.id.to_string(),
            text: node.text.clone().unwrap_or_default(),
            runs: node.runs.clone(),
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
            style_when: Vec::new(),
        },
        NodeKind::Image => ResolvedNode::Image {
            id: node.id.to_string(),
            asset_id: node.asset_id.clone(),
            data_path: None,
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
            style_when: Vec::new(),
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
                                    children: cell.children.iter().map(|c| walk(ctx, c)).collect(),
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
                style_when: Vec::new(),
            }
        }
        NodeKind::Field => {
            // Empty fieldPath counts as unbound (`|| null` in the TS baseline).
            let path = ctx
                .fields
                .get(node.id.as_str())
                .filter(|p| !p.is_empty())
                .cloned();
            let expr = ctx.exprs.get(node.id.as_str()).cloned();
            // WP6 (docs/FORMAT.md §Formatting): a path-bound node carries the
            // declared display format from an exact catalog path match (or the
            // first-segment-stripped path); exact matches stop even without a
            // format, and the lookup is case-sensitive. Expr bindings never
            // carry a format.
            let format = match (&path, &expr) {
                (Some(path), None) => exact_field_format(ctx.field_defs, path),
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
                style_when: Vec::new(),
            }
        }
        NodeKind::Checkbox => {
            // D014 / WP10 (docs/FORMAT.md §Checkbox): the boolean value
            // resolves through the same bindings registry — path or expr,
            // exactly one data source (the IR validates it). No format: a
            // boolean is never run through the display-format engine.
            let path = ctx
                .fields
                .get(node.id.as_str())
                .filter(|p| !p.is_empty())
                .cloned();
            let expr = ctx.exprs.get(node.id.as_str()).cloned();
            ResolvedNode::Checkbox {
                id: node.id.to_string(),
                path,
                expr,
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
                style_when: Vec::new(),
            }
        }
        NodeKind::Barcode => {
            // D014 / WP10 (docs/FORMAT.md §Barcode): the value resolves
            // through the same bindings registry — path or expr, exactly one
            // data source (the IR validates it). No format: the encoder takes
            // the raw text. The symbology is the closed def (validate
            // guarantees its presence; the defensive default keeps lenient
            // readers report the general-purpose symbology explicitly).
            let symbology = node.barcode.clone().unwrap_or_default().symbology;
            let path = ctx
                .fields
                .get(node.id.as_str())
                .filter(|p| !p.is_empty())
                .cloned();
            let expr = ctx.exprs.get(node.id.as_str()).cloned();
            ResolvedNode::Barcode {
                id: node.id.to_string(),
                symbology,
                path,
                expr,
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
                style_when: Vec::new(),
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
                    row_keys: Vec::new(),
                    col_keys: Vec::new(),
                }),
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
                style_when: Vec::new(),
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
                    empty: false,
                }),
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
                style_when: Vec::new(),
            }
        }
        // D018 / CE3: gauge/sparkline/map are v2-only kinds (the legacy model
        // has no payload for them, and the legacy validation rejects them).
        // An unvalidated legacy document reaches this arm as an empty box —
        // no consumer of a validated document ever sees it.
        NodeKind::Gauge | NodeKind::Sparkline | NodeKind::Map => ResolvedNode::Section {
            id: node.id.to_string(),
            style_hints: node.style_hints.clone(),
            children: Vec::new(),
            frame,
            role,
            visibility,
            style_when: Vec::new(),
        },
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
        | ResolvedNode::Chart { id, .. }
        | ResolvedNode::Gauge { id, .. }
        | ResolvedNode::Sparkline { id, .. }
        | ResolvedNode::Map { id, .. } => id,
    }
}

/// The visibility guard of a node (`visibilities[]`, D014 / WP7): `None` = no
/// guard (always visible); `Some(visibility)` — `expr: Some(script)` = the
/// lowered hide-when script, `expr: None` = unresolved guard (hidden; the strict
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
        | ResolvedNode::Chart { visibility, .. }
        | ResolvedNode::Gauge { visibility, .. }
        | ResolvedNode::Sparkline { visibility, .. }
        | ResolvedNode::Map { visibility, .. } => visibility.as_ref(),
    }
}

/// The conditional-style rules of a node (`styleWhen[]`, PR5, docs/FORMAT.md
/// §Conditional styles): ordered, first truthy match wins. Empty = no
/// conditional style (the static `styleHints` is the whole style).
pub fn node_style_when(node: &ResolvedNode) -> &[rpt_core::v2::StyleWhenRule] {
    match node {
        ResolvedNode::Section { style_when, .. }
        | ResolvedNode::Text { style_when, .. }
        | ResolvedNode::Field { style_when, .. }
        | ResolvedNode::Repeat { style_when, .. }
        | ResolvedNode::Conditional { style_when, .. }
        | ResolvedNode::Image { style_when, .. }
        | ResolvedNode::Table { style_when, .. }
        | ResolvedNode::Checkbox { style_when, .. }
        | ResolvedNode::Barcode { style_when, .. }
        | ResolvedNode::Crosstab { style_when, .. }
        | ResolvedNode::Chart { style_when, .. }
        | ResolvedNode::Gauge { style_when, .. }
        | ResolvedNode::Sparkline { style_when, .. }
        | ResolvedNode::Map { style_when, .. } => style_when,
    }
}

/// Collects every node id that carries `styleWhen` rules (document tree,
/// table cells and group bands) — the exporters' engine-call key set.
pub fn collect_style_when_ids(node: &ResolvedNode, out: &mut std::collections::HashSet<String>) {
    if !node_style_when(node).is_empty() {
        out.insert(node_id(node).to_string());
    }
    match node {
        ResolvedNode::Section { children, .. }
        | ResolvedNode::Repeat { children, .. }
        | ResolvedNode::Conditional { children, .. } => {
            for child in children {
                collect_style_when_ids(child, out);
            }
        }
        ResolvedNode::Table { table, .. } => {
            for row in &table.rows {
                for cell in &row.cells {
                    for child in &cell.children {
                        collect_style_when_ids(child, out);
                    }
                }
            }
        }
        _ => {}
    }
    if let ResolvedNode::Repeat { groups, .. } = node {
        for group in groups {
            if let Some(band) = &group.header {
                collect_style_when_ids(band, out);
            }
            if let Some(band) = &group.footer {
                collect_style_when_ids(band, out);
            }
        }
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
        | ResolvedNode::Chart { style_hints, .. }
        | ResolvedNode::Gauge { style_hints, .. }
        | ResolvedNode::Sparkline { style_hints, .. }
        | ResolvedNode::Map { style_hints, .. } => style_hints.as_ref(),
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
        | ResolvedNode::Chart { frame, .. }
        | ResolvedNode::Gauge { frame, .. }
        | ResolvedNode::Sparkline { frame, .. }
        | ResolvedNode::Map { frame, .. } => frame.as_ref(),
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
/// operator (the strict pass reports `condition.operator`).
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

#[cfg(test)]
mod tests {
    use super::exact_field_format;
    use rpt_core::{Field, FieldFormat, FieldType, FormatKind};

    fn field(path: &str, pattern: Option<&str>) -> Field {
        let mut field = Field::new(path, FieldType::Number);
        field.format = pattern.map(|pattern| FieldFormat::new(FormatKind::Number, pattern));
        field
    }

    #[test]
    fn format_lookup_exact_then_first_segment_stripped() {
        let fields = vec![field("qty", Some("0.00"))];
        assert_eq!(
            exact_field_format(&fields, "qty").map(|f| f.pattern),
            Some("0.00".to_string())
        );
        assert_eq!(
            exact_field_format(&fields, "orders.qty").map(|f| f.pattern),
            Some("0.00".to_string()),
            "first segment (loop alias/table qualifier) is stripped"
        );
        assert!(
            exact_field_format(&fields, "QTY").is_none(),
            "case-sensitive"
        );
    }

    #[test]
    fn format_lookup_exact_match_without_format_stops_fallthrough() {
        let fields = vec![field("orders.qty", None), field("qty", Some("0.00"))];
        assert!(
            exact_field_format(&fields, "orders.qty").is_none(),
            "an exact full-path match declaring no format must not fall through"
        );
        let fields = vec![field("qty", None)];
        assert!(exact_field_format(&fields, "orders.qty").is_none());
    }
}
