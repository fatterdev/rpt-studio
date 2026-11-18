//! Positioned pagination ([docs/FORMAT.md](../../docs/FORMAT.md) §Positioned
//! layout): the runtime's own paginator for
//! `document.layout = "positioned"`. One placement pass, two backends (HTML
//! absolute pages in `render.rs`, PDF absolute ops in `layout.rs`) — Paged.js
//! is never used on positioned documents.
//!
//! Contract:
//! - the page box is the page size minus margins; the content box origin is the
//!   margin box top-left; every placement below is millimetres relative to it.
//! - sections with `role: "pageHeader"` / `"pageFooter"` are stamped on
//!   **every** page at their frame position (frames are content-box relative).
//! - body content stacks in sibling order: placement top = cursor + `frame.y`,
//!   cursor advances by `frame.y + frame.height` (negative `y` overlaps).
//! - a `repeat` at body level strides by its `frame.height` per row and breaks
//!   whole rows; nested repeats stack their rows inside the parent without
//!   breaking (overflow is reported, never silently clipped).
//! - a body-level repeat **with groups** (D014 / WP8, docs/FORMAT.md §Groups)
//!   sorts its rows by the group keys (stable, per-level `sort_dir`, `none`
//!   keeps the data order) and breaks at key change: closing groups print
//!   their footers (innermost first, the group's last row active), opening
//!   groups print their headers (outermost first, the group's first row
//!   active, keep-with-next against the first row); a page break inside a
//!   group re-prints the open headers (`repeatHeader`) on the next page; the
//!   last row closes every open group. Group-scope totals accumulate per
//!   instance while rows are placed.
//! - `pageSetup.columns` fills down-then-across; frames stay column-relative.
//! - items are emitted depth-first with their nesting `depth`: a container
//!   precedes its children, so backends can rebuild the box tree (HTML) or
//!   paint in sibling z-order (PDF). Every placement carries the **absolute**
//!   content-box origin (parent origins are baked in); a child's own frame
//!   stays parent-relative for the HTML box tree (docs/FORMAT.md §Positioned
//!   layout).

use crate::eval::{compare, js_truthy, resolve_path, Scope};
use crate::render::{RuntimeWarning, WarningCode};
use crate::totals::{numeric, TotalEngine};
use rpt_core::{
    ConditionOperator, Frame, Layout, PageSize, PresetSize, ProjectIr, SectionRole, SortDir,
};
use rpt_export_core::resolve::{
    known_condition, node_filter, node_id, node_visibility, resolve_document, root_children, ResolvedGroup,
    ResolvedNode,
};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashSet;

/// One absolutely placed node: origin in millimetres relative to the page
/// content box (parent origins are baked in for every depth, so both backends
/// see one absolute coordinate space — the HTML backend nests by depth and
/// emits the frame offsets, the PDF paints the origin), nesting depth (0 =
/// page-level box), the resolved node and the loop scopes active for it. Items
/// are depth-first: containers precede their children. The row context
/// (innermost repeat's rows + row index) feeds the expression print state
/// (RecordNumber/Previous/Next — docs/RUNTIME.md).
#[derive(Debug, Clone)]
pub(crate) struct Placed<'a> {
    pub page: usize,
    pub depth: usize,
    pub x: f64,
    pub y: f64,
    pub node: ResolvedNode,
    pub scopes: Vec<Scope<'a>>,
    pub rows: Option<&'a [Value]>,
    pub row_index: Option<usize>,
}

/// The paginated positioned document: header/footer stamps (expanded per page)
/// and body placements. `page_count` drives the backend page geometry.
#[derive(Debug)]
pub(crate) struct PositionedDoc<'a> {
    pub header: Vec<Placed<'a>>,
    pub footer: Vec<Placed<'a>>,
    pub body: Vec<Placed<'a>>,
    pub page_count: usize,
    pub warnings: Vec<RuntimeWarning>,
}

pub fn page_size_mm(ir: &ProjectIr) -> (f64, f64) {
    match &ir.page_setup.size {
        PageSize::Preset(preset) => match preset {
            PresetSize::A4 => (210.0, 297.0),
            PresetSize::A5 => (148.0, 210.0),
            PresetSize::Letter => (215.9, 279.4),
            PresetSize::Legal => (215.9, 355.6),
        },
        PageSize::Custom(custom) => (custom.width.as_f64(), custom.height.as_f64()),
    }
}

fn content_h(ir: &ProjectIr) -> f64 {
    let (_, page_h) = page_size_mm(ir);
    let m = &ir.page_setup.margins;
    (page_h - m.top.as_f64() - m.bottom.as_f64()).max(1.0)
}

/// Geometry of one positioned render: the content box in millimetres, the
/// reserved header/footer bands, the body box and the column grid.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PositionedGeometry {
    pub body_top: f64,
    pub body_h: f64,
    pub columns: usize,
    pub col_w: f64,
}

pub(crate) fn geometry(
    ir: &ProjectIr,
    header_extent: f64,
    footer_extent: f64,
) -> PositionedGeometry {
    let m = &ir.page_setup.margins;
    let ch = content_h(ir);
    let body_top = header_extent.min(ch);
    let body_h = (ch - body_top - footer_extent).max(1.0);
    let columns = ir.page_setup.columns.unwrap_or(1).max(1) as usize;
    let content_w = (page_size_mm(ir).0 - m.left.as_f64() - m.right.as_f64()).max(1.0);
    PositionedGeometry {
        body_top,
        body_h,
        columns,
        col_w: content_w / columns as f64,
    }
}

/// Frame helpers over the resolved tree.
fn frame_of(node: &ResolvedNode) -> Option<&Frame> {
    match node {
        ResolvedNode::Section { frame, .. }
        | ResolvedNode::Repeat { frame, .. }
        | ResolvedNode::Conditional { frame, .. }
        | ResolvedNode::Text { frame, .. }
        | ResolvedNode::Field { frame, .. }
        | ResolvedNode::Image { frame, .. }
        | ResolvedNode::Table { frame, .. }
        | ResolvedNode::Checkbox { frame, .. }
        | ResolvedNode::Barcode { frame, .. }
        | ResolvedNode::Crosstab { frame, .. }
        | ResolvedNode::Chart { frame, .. } => frame.as_ref(),
    }
}

fn children_of(node: &ResolvedNode) -> Option<&[ResolvedNode]> {
    match node {
        ResolvedNode::Section { children, .. }
        | ResolvedNode::Repeat { children, .. }
        | ResolvedNode::Conditional { children, .. } => Some(children),
        _ => None,
    }
}

fn role_of(node: &ResolvedNode) -> Option<SectionRole> {
    match node {
        ResolvedNode::Section { role, .. } => *role,
        _ => None,
    }
}

/// Frame bottom edge (`y + height`).
fn extent(frame: &Frame) -> f64 {
    frame.y.as_f64() + frame.height.as_f64()
}

/// Paginate a positioned document against data. Every node of the document
/// comes out as a `Placed` item (depth-first); backends never recurse. The
/// totals engine accumulates page-scope buckets while rows are placed and is
/// returned sealed for display resolution.
pub(crate) fn paginate<'a>(
    ir: &ProjectIr,
    data: &'a Value,
) -> (
    PositionedDoc<'a>,
    TotalEngine<'a>,
    crate::exprs::ExprsEngine,
) {
    debug_assert_eq!(
        ir.layout,
        Layout::Positioned,
        "flow documents use the flow pipeline"
    );
    let resolved = resolve_document(ir);
    let children = root_children(&resolved);

    let mut header_src: Vec<ResolvedNode> = Vec::new();
    let mut footer_src: Vec<ResolvedNode> = Vec::new();
    let mut body_src: Vec<ResolvedNode> = Vec::new();
    for node in children {
        match role_of(&node) {
            Some(SectionRole::PageHeader) => header_src.push(node),
            Some(SectionRole::PageFooter) => footer_src.push(node),
            None => body_src.push(node),
        }
    }

    let header_extent = header_src
        .iter()
        .filter_map(frame_of)
        .map(extent)
        .fold(0.0_f64, f64::max);
    let lowest_footer_y = footer_src
        .iter()
        .filter_map(frame_of)
        .map(|f| f.y.as_f64())
        .fold(f64::INFINITY, f64::min);
    let footer_extent = if lowest_footer_y.is_finite() {
        (content_h(ir) - lowest_footer_y).max(0.0)
    } else {
        0.0
    };
    let geo = geometry(ir, header_extent, footer_extent);

    let mut warnings: Vec<RuntimeWarning> = Vec::new();
    let mut overflow_warned: HashSet<String> = HashSet::new();
    let mut header: Vec<Placed> = Vec::new();
    let mut footer: Vec<Placed> = Vec::new();
    let mut body: Vec<Placed> = Vec::new();
    let mut page_count = 1usize;
    let mut engine = TotalEngine::build(ir, data);
    // One expression engine per positioned render (D014 / WP7): the
    // visibility guards evaluate here (placement time) and the backends keep
    // evaluating the value scripts on the same engine — one cursor, one
    // Global/Shared state per render.
    let mut exprs = crate::exprs::ExprsEngine::new(data);

    // Body pagination state.
    let mut cursor = 0.0_f64; // relative to body_top
    let mut col = 0usize;
    let mut page = 0usize;

    {
        let mut walker = Walker {
            data,
            geo: &geo,
            warnings: &mut warnings,
            overflow_warned: &mut overflow_warned,
            totals: &mut engine,
            exprs: &mut exprs,
            out: &mut body,
        };
        for node in &body_src {
            walker.place_body(node, &mut cursor, &mut col, &mut page, &mut page_count);
        }
    }
    // Page-scope buckets are complete once the body walk is done.
    engine.seal_page_buckets();

    // Stamp the roles on every page the body produced, expanded depth-first.
    for p in 0..page_count {
        for (src, out) in [(&header_src, &mut header), (&footer_src, &mut footer)] {
            let mut stack: Vec<FrameJob<'_>> = src
                .iter()
                .rev()
                .map(|node| FrameJob {
                    node: node.clone(),
                    ox: 0.0,
                    oy: 0.0,
                    page: p,
                    depth: 0,
                    scopes: Vec::new(),
                    rows: None,
                    row_index: None,
                })
                .collect();
            expand_static(&mut stack, out, data, &mut warnings, &engine, &mut exprs);
        }
    }

    (
        PositionedDoc {
            header,
            footer,
            body,
            page_count,
            warnings,
        },
        engine,
        exprs,
    )
}

/// A subtree placement job for the depth-first walker.
struct FrameJob<'a> {
    node: ResolvedNode,
    ox: f64,
    oy: f64,
    page: usize,
    depth: usize,
    scopes: Vec<Scope<'a>>,
    rows: Option<&'a [Value]>,
    row_index: Option<usize>,
}

/// Depth-first expansion of containers/leaves **without** pagination: every
/// node becomes one `Placed` item at its own frame relative to the parent box.
/// Used for the header/footer stamps (their content never reflows). The
/// visibility guard evaluates per page stamp — the page cursor is known, the
/// total page count is not (WP7).
fn expand_static<'a>(
    stack: &mut Vec<FrameJob<'a>>,
    out: &mut Vec<Placed<'a>>,
    _data: &'a Value,
    warnings: &mut Vec<RuntimeWarning>,
    totals: &TotalEngine<'a>,
    exprs: &mut crate::exprs::ExprsEngine,
) {
    while let Some(job) = stack.pop() {
        let FrameJob {
            node,
            ox,
            oy,
            page,
            depth,
            scopes,
            rows,
            row_index,
        } = job;
        // The guard hides the stamp placement (and its subtree) on this page.
        let input = crate::exprs::ExprInput {
            scopes: &scopes,
            rows,
            row_index,
            page: Some(page + 1),
            total_pages: None,
        };
        let id = node_id(&node).to_string();
        let outcome = crate::exprs::visibility_outcome(
            &id,
            node_visibility(&node),
            exprs,
            totals,
            input,
            warnings,
        );
        if !matches!(outcome, crate::exprs::GuardOutcome::Render) {
            continue;
        }
        // `ox`/`oy` are the parent box origin: the node's own frame places it,
        // and its children resolve against that placed origin.
        let fx = frame_of(&node).map(|f| f.x.as_f64()).unwrap_or(0.0);
        let fy = frame_of(&node).map(|f| f.y.as_f64()).unwrap_or(0.0);
        let x = ox + fx;
        let y = oy + fy;
        out.push(Placed {
            page,
            depth,
            x,
            y,
            node: node.clone(),
            scopes: scopes.clone(),
            rows,
            row_index,
        });
        if let Some(children) = children_of(&node) {
            for child in children.iter().rev() {
                stack.push(FrameJob {
                    node: child.clone(),
                    ox: x,
                    oy: y,
                    page,
                    depth: depth + 1,
                    scopes: scopes.clone(),
                    rows,
                    row_index,
                });
            }
        }
    }
}

struct Walker<'g, 'a, 'w> {
    data: &'a Value,
    geo: &'g PositionedGeometry,
    warnings: &'w mut Vec<RuntimeWarning>,
    overflow_warned: &'w mut HashSet<String>,
    /// The totals engine accumulates page-scope buckets while rows are placed.
    totals: &'w mut TotalEngine<'a>,
    /// The expression engine (D014 / WP7): visibility guards evaluate at
    /// placement time — a hidden subtree never reaches the backends — with
    /// the placement scopes and the page cursor. The total page count is not
    /// known yet (the placement pass computes it): guards reading it evaluate
    /// against an absent value (docs/RUNTIME.md).
    exprs: &'w mut crate::exprs::ExprsEngine,
    out: &'w mut Vec<Placed<'a>>,
}

impl<'a> Walker<'_, 'a, '_> {
    fn warn(&mut self, id: &str, code: WarningCode, message: String) {
        self.warnings.push(RuntimeWarning {
            node_id: id.to_string(),
            code,
            message,
        });
    }

    fn resolve(&self, path: &str, scopes: &[Scope<'a>]) -> Option<&'a Value> {
        resolve_path(path, scopes, self.data)
    }

    /// The visibility verdict of one placement (D014 / WP7): hidden nodes —
    /// and their subtrees — never enter the placement stream.
    fn visibility_hidden(
        &mut self,
        node: &ResolvedNode,
        page: usize,
        scopes: &[Scope<'a>],
        rows: Option<&'a [Value]>,
        row_index: Option<usize>,
    ) -> bool {
        let id = node_id(node).to_string();
        let input = crate::exprs::ExprInput {
            scopes,
            rows,
            row_index,
            page: Some(page + 1),
            total_pages: None,
        };
        let mut warnings = std::mem::take(self.warnings);
        let outcome = crate::exprs::visibility_outcome(
            &id,
            node_visibility(node),
            self.exprs,
            &*self.totals,
            input,
            &mut warnings,
        );
        self.warnings.extend(warnings);
        !matches!(outcome, crate::exprs::GuardOutcome::Render)
    }

    /// Column/page advance: fill the current column down, then across, then to
    /// the next page.
    fn advance(
        &mut self,
        cursor: &mut f64,
        col: &mut usize,
        page: &mut usize,
        page_count: &mut usize,
    ) {
        *cursor = 0.0;
        if *col + 1 < self.geo.columns {
            *col += 1;
        } else {
            *col = 0;
            *page += 1;
            *page_count = (*page_count).max(*page + 1);
        }
    }

    /// Emit a row container (repeat iteration) with the row scope active; the
    /// row's children are returned as jobs for the depth-first walker.
    /// `grouped` carries the repeat's groups and the row's key values when the
    /// grouped walk placed it (WP8): the group-scope totals feed their
    /// instance buckets.
    #[allow(clippy::too_many_arguments)]
    fn emit_row_jobs(
        &mut self,
        id: &str,
        node: &ResolvedNode,
        x: f64,
        y: f64,
        page: usize,
        depth: usize,
        alias: &str,
        row: &'a Value,
        rows: Option<&'a [Value]>,
        row_index: usize,
        scopes: &[Scope<'a>],
        children: &[ResolvedNode],
        grouped: Option<(&[ResolvedGroup], &[Value])>,
    ) -> (Placed<'a>, Vec<FrameJob<'a>>) {
        // Page-scope totals accumulate per placed row (FORMAT.md §Totals).
        self.totals.observe_row(alias, row, page);
        if let Some((groups, keys)) = grouped {
            let key_paths: Vec<&str> = groups.iter().map(|g| g.key_path.as_str()).collect();
            self.totals
                .observe_grouped_row(alias, row, &key_paths, keys);
        }
        let mut row_scopes = scopes.to_vec();
        row_scopes.push((alias.to_string(), row));
        let placed = Placed {
            page,
            depth,
            x,
            y,
            node: ResolvedNode::Repeat {
                id: id.to_string(),
                collection_path: String::new(),
                alias: alias.to_string(),
                // The synthetic row box carries no groups of its own: the
                // repeat anchor's groups drove the boundary emission (WP8).
                groups: Vec::new(),
                // The synthetic row box carries no filter of its own: the
                // repeat's record selection already applied at placement (WP11).
                filter: None,
                style_hints: style_hints_of(node).cloned(),
                frame: frame_of(node).cloned(),
                role: None,
                // The synthetic row box carries no guard of its own: the
                // repeat's guard was evaluated at placement (WP7).
                visibility: None,
                children: children.to_vec(),
            },
            scopes: row_scopes.clone(),
            rows,
            row_index: Some(row_index),
        };
        let jobs = children
            .iter()
            .rev()
            .map(|c| FrameJob {
                node: c.clone(),
                // Children resolve against the row box origin (their frames
                // are relative to the row's content box).
                ox: x,
                oy: y,
                page,
                depth: depth + 1,
                scopes: row_scopes.clone(),
                rows,
                row_index: Some(row_index),
            })
            .collect();
        (placed, jobs)
    }

    /// Place one top-level body node; `cursor`/`col`/`page` carry the running
    /// body state. Body-level repeats expand into rows with break tests.
    fn place_body(
        &mut self,
        node: &ResolvedNode,
        cursor: &mut f64,
        col: &mut usize,
        page: &mut usize,
        page_count: &mut usize,
    ) {
        let id = node_id(node).to_string();
        // The guard of a body-level node (a repeat, a section) hides the whole
        // subtree (WP7).
        if self.visibility_hidden(node, *page, &[], None, None) {
            return;
        }
        if let ResolvedNode::Repeat {
            collection_path,
            alias,
            children,
            frame,
            groups,
            ..
        } = node
        {
            if collection_path.is_empty() {
                self.warn(
                    &id,
                    WarningCode::RepeatWithoutCollection,
                    format!("repeat \"{id}\" has no collectionPath; rendering children once"),
                );
                self.place_static(node, cursor, col, page, page_count);
                return;
            }
            match self.resolve(collection_path, &[]) {
                Some(Value::Array(rows)) if !rows.is_empty() => {
                    let alias = if alias.is_empty() {
                        "item"
                    } else {
                        alias.as_str()
                    };
                    // The repeat's row filter (D014 / WP11, docs/FORMAT.md
                    // §Filters): the lowered record selection drops the rows
                    // where the script is not truthy — the selection runs
                    // before the walk (grouping sorts the selected rows); a
                    // failed script drops its row with an additive warning.
                    let kept: Vec<usize> = match node_filter(node) {
                        Some(script) => crate::exprs::apply_repeat_filter(
                            self.data,
                            &id,
                            script,
                            alias,
                            rows,
                            self.warnings,
                        ),
                        None => (0..rows.len()).collect(),
                    };
                    // A selection that removed every row leaves nothing to
                    // place (honest: the collection existed, the selection is
                    // empty — no warning, the source columns still rendered).
                    if kept.is_empty() {
                        return;
                    }
                    let stride = frame
                        .as_ref()
                        .map(|f| f.height.as_f64())
                        .unwrap_or(0.0)
                        .max(0.0);
                    let fx = frame.as_ref().map(|f| f.x.as_f64()).unwrap_or(0.0);
                    let fy = frame.as_ref().map(|f| f.y.as_f64()).unwrap_or(0.0);
                    if !groups.is_empty() {
                        // WP8: the grouped walk sorts, breaks at key change,
                        // prints the bands and feeds the group buckets.
                        let collection_head =
                            collection_path.split('.').next().unwrap_or("").to_string();
                        self.place_grouped_repeat(
                            &id,
                            node,
                            groups,
                            rows,
                            &kept,
                            alias,
                            &collection_head,
                            stride,
                            fx,
                            fy,
                            children,
                            cursor,
                            col,
                            page,
                            page_count,
                        );
                        return;
                    }
                    for &index in &kept {
                        let row = &rows[index];
                        // A row never splits: it moves whole to the next
                        // column/page when it does not fit.
                        if *cursor + stride > self.geo.body_h && *cursor > 0.0 {
                            self.advance(cursor, col, page, page_count);
                        }
                        let x = *col as f64 * self.geo.col_w + fx;
                        let y = self.geo.body_top + *cursor + fy;
                        let (placed, jobs) = self.emit_row_jobs(
                            &id,
                            node,
                            x,
                            y,
                            *page,
                            0,
                            alias,
                            row,
                            Some(rows.as_slice()),
                            index,
                            &[],
                            children,
                            None,
                        );
                        self.out.push(placed);
                        let mut stack = jobs;
                        self.place_tree(&mut stack);
                        *cursor += stride;
                    }
                }
                _ => {
                    self.warn(
                        &id,
                        WarningCode::RepeatWithoutCollection,
                        format!(
                            "repeat \"{id}\" collection {collection_path:?} is not a non-empty array in the data; rendering children once"
                        ),
                    );
                    self.place_static(node, cursor, col, page, page_count);
                }
            }
            return;
        }
        self.place_static(node, cursor, col, page, page_count);
    }

    /// Place a static body node: break whole, place at
    /// (column x + frame.x, body top + cursor + frame.y), advance the stack.
    fn place_static(
        &mut self,
        node: &ResolvedNode,
        cursor: &mut f64,
        col: &mut usize,
        page: &mut usize,
        page_count: &mut usize,
    ) {
        let (fx, fy, fh) = frame_of(node)
            .map(|f| (f.x.as_f64(), f.y.as_f64(), f.height.as_f64()))
            .unwrap_or((0.0, 0.0, 0.0));
        // The guard hides the node and its subtree before it occupies the
        // cursor (WP7). The cursor advance still applies: the box is real
        // geometry the neighbours position against.
        if self.visibility_hidden(node, *page, &[], None, None) {
            *cursor += fy + fh;
            return;
        }
        if *cursor + fy + fh > self.geo.body_h && *cursor > 0.0 {
            self.advance(cursor, col, page, page_count);
        }
        let x = *col as f64 * self.geo.col_w + fx;
        let y = self.geo.body_top + *cursor + fy;
        self.out.push(Placed {
            page: *page,
            depth: 0,
            x,
            y,
            node: node.clone(),
            scopes: Vec::new(),
            rows: None,
            row_index: None,
        });
        let mut stack: Vec<FrameJob<'a>> = children_of(node)
            .map(|children| {
                children
                    .iter()
                    .rev()
                    .map(|c| FrameJob {
                        node: c.clone(),
                        // The children's frames are relative to the box we
                        // just placed (docs/FORMAT.md §Positioned layout).
                        ox: x,
                        oy: y,
                        page: *page,
                        depth: 1,
                        scopes: Vec::new(),
                        rows: None,
                        row_index: None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.place_tree(&mut stack);
        *cursor += fy + fh;
    }

    /// The grouped repeat walk (D014 / WP8, docs/FORMAT.md §Groups): the row
    /// source sorts by the group keys (stable, per-level `sort_dir`; `none`
    /// keeps the data order); the walk breaks at key change — closing groups
    /// print their footers (innermost first, the group's last row active),
    /// opening groups print their headers (outermost first, the group's first
    /// row active, keep-with-next against the first row); a page break inside
    /// a group re-prints the open headers (`repeatHeader`) on the next page;
    /// the last row closes every open group. Rows feed the page and the group
    /// totals buckets while they place.
    #[allow(clippy::too_many_arguments)]
    fn place_grouped_repeat(
        &mut self,
        id: &str,
        node: &ResolvedNode,
        groups: &[ResolvedGroup],
        rows: &'a [Value],
        kept: &[usize],
        alias: &str,
        collection_head: &str,
        stride: f64,
        fx: f64,
        fy: f64,
        children: &[ResolvedNode],
        cursor: &mut f64,
        col: &mut usize,
        page: &mut usize,
        page_count: &mut usize,
    ) {
        // Row keys: one value per level; a missing value is `null` (two rows
        // without the key belong to the same group — nothing is invented).
        // The keys ride the **selected** rows (WP11): the record selection
        // filters the source before grouping.
        let keys: Vec<Vec<Value>> = kept
            .iter()
            .map(|&source_index| {
                let row = &rows[source_index];
                groups
                    .iter()
                    .map(|g| group_key_value(g, alias, collection_head, row, self.data))
                    .collect()
            })
            .collect();

        // Stable sort by the key chain: levels with a declared direction
        // order the rows (outer key first); `none` levels never reorder.
        let mut order: Vec<usize> = (0..kept.len()).collect();
        order.sort_by(|&a, &b| {
            for (level, group) in groups.iter().enumerate() {
                let cmp = match group.sort_dir {
                    SortDir::Asc => compare_key_values(&keys[a][level], &keys[b][level]),
                    SortDir::Desc => compare_key_values(&keys[a][level], &keys[b][level]).reverse(),
                    SortDir::None | SortDir::Other(_) => Ordering::Equal,
                };
                if cmp != Ordering::Equal {
                    return cmp;
                }
            }
            Ordering::Equal
        });

        // One entry per level: the active key value, `None` when closed.
        let mut active: Vec<Option<Value>> = vec![None; groups.len()];
        let mut last_row: Option<&'a Value> = None;
        let mut last_position: Option<usize> = None;

        for position in order {
            let source_index = kept[position];
            let row = &rows[source_index];
            let row_keys = &keys[position];

            // The first level whose key changed (or that is not open) splits.
            let mut split = groups.len();
            for (level, _) in groups.iter().enumerate() {
                let changed = match active[level].as_ref() {
                    None => true,
                    Some(key) => compare_key_values(key, &row_keys[level]) != Ordering::Equal,
                };
                if changed {
                    split = level;
                    break;
                }
            }

            // Close the deeper levels: their footers print innermost first,
            // the group's last row active.
            for level in (split..groups.len()).rev() {
                if active[level].is_none() {
                    continue;
                }
                if let Some(footer) = groups[level].footer.as_ref() {
                    self.place_band(
                        footer,
                        alias,
                        last_row,
                        Some(rows),
                        last_position,
                        cursor,
                        col,
                        page,
                        page_count,
                    );
                }
                active[level] = None;
            }

            // Open the changed levels: headers print outermost first, the
            // group's first row active; keep-with-next moves the header (and
            // the re-printed outer headers) to the next page when header +
            // first row do not fit.
            for level in split..groups.len() {
                if let Some(header) = groups[level].header.as_ref() {
                    let hh = band_extent(header);
                    if *cursor + hh + stride > self.geo.body_h && *cursor > 0.0 {
                        self.advance(cursor, col, page, page_count);
                        self.reprint_open_headers(
                            &active,
                            groups,
                            level,
                            alias,
                            Some(row),
                            Some(rows),
                            Some(source_index),
                            cursor,
                            col,
                            page,
                            page_count,
                        );
                    }
                    self.place_band(
                        header,
                        alias,
                        Some(row),
                        Some(rows),
                        Some(source_index),
                        cursor,
                        col,
                        page,
                        page_count,
                    );
                }
                active[level] = Some(row_keys[level].clone());
            }

            // The row break test (a row never splits): a mid-group break
            // re-prints the open headers on the new page (`repeatHeader`). A
            // row that cannot share a page with them continues on the next
            // one — the headers stay on the previous page (a row taller than
            // the body cannot split; no endless reprint).
            if *cursor + stride > self.geo.body_h && *cursor > 0.0 {
                self.advance(cursor, col, page, page_count);
                self.reprint_open_headers(
                    &active,
                    groups,
                    groups.len(),
                    alias,
                    Some(row),
                    Some(rows),
                    Some(source_index),
                    cursor,
                    col,
                    page,
                    page_count,
                );
                if *cursor + stride > self.geo.body_h && *cursor > 0.0 {
                    self.advance(cursor, col, page, page_count);
                }
            }

            let x = *col as f64 * self.geo.col_w + fx;
            let y = self.geo.body_top + *cursor + fy;
            let (placed, jobs) = self.emit_row_jobs(
                id,
                node,
                x,
                y,
                *page,
                0,
                alias,
                row,
                Some(rows),
                source_index,
                &[],
                children,
                Some((groups, row_keys)),
            );
            self.out.push(placed);
            let mut stack = jobs;
            self.place_tree(&mut stack);
            *cursor += stride;
            last_row = Some(row);
            last_position = Some(source_index);
        }

        // Close the remaining groups (every level is open after the last
        // row): footers print innermost first, the final row active.
        for level in (0..groups.len()).rev() {
            if active[level].is_none() {
                continue;
            }
            if let Some(footer) = groups[level].footer.as_ref() {
                self.place_band(
                    footer,
                    alias,
                    last_row,
                    Some(rows),
                    last_position,
                    cursor,
                    col,
                    page,
                    page_count,
                );
            }
            active[level] = None;
        }
    }

    /// Place one group band (header/footer, WP8): break whole like a static,
    /// place at (column x + frame.x, body top + cursor + frame.y) with the
    /// boundary row active as the loop scope (the header shows the group key,
    /// the footer sits beside the last row); the band subtree places
    /// depth-first below it. The cursor advances by the band extent.
    #[allow(clippy::too_many_arguments)]
    fn place_band(
        &mut self,
        band: &ResolvedNode,
        alias: &str,
        scope_row: Option<&'a Value>,
        rows: Option<&'a [Value]>,
        row_index: Option<usize>,
        cursor: &mut f64,
        col: &mut usize,
        page: &mut usize,
        page_count: &mut usize,
    ) {
        let (fx, fy, fh) = frame_of(band)
            .map(|f| (f.x.as_f64(), f.y.as_f64(), f.height.as_f64()))
            .unwrap_or((0.0, 0.0, 0.0));
        let scopes: Vec<Scope<'a>> = scope_row
            .map(|row| vec![(alias.to_string(), row)])
            .unwrap_or_default();
        // A guarded band hides (and its subtree with it) before it occupies
        // the cursor (WP7); the advance still applies — the box is real
        // geometry the neighbours position against.
        let hidden = self.visibility_hidden(band, *page, &scopes, rows, row_index);
        if *cursor + fy + fh > self.geo.body_h && *cursor > 0.0 {
            self.advance(cursor, col, page, page_count);
        }
        if !hidden {
            let x = *col as f64 * self.geo.col_w + fx;
            let y = self.geo.body_top + *cursor + fy;
            self.out.push(Placed {
                page: *page,
                depth: 0,
                x,
                y,
                node: band.clone(),
                scopes: scopes.clone(),
                rows,
                row_index,
            });
            let mut stack: Vec<FrameJob<'a>> = children_of(band)
                .unwrap_or(&[])
                .iter()
                .rev()
                .map(|c| FrameJob {
                    node: c.clone(),
                    // Band children resolve against the band box origin.
                    ox: x,
                    oy: y,
                    page: *page,
                    depth: 1,
                    scopes: scopes.clone(),
                    rows,
                    row_index,
                })
                .collect();
            self.place_tree(&mut stack);
        }
        *cursor += fy + fh;
    }

    /// Re-print the open groups' headers (outermost first) at the top of the
    /// continuation page (WP8 `repeatHeader`, default true). Levels at or
    /// above `up_to` are about to open and print their own header.
    #[allow(clippy::too_many_arguments)]
    fn reprint_open_headers(
        &mut self,
        active: &[Option<Value>],
        groups: &[ResolvedGroup],
        up_to: usize,
        alias: &str,
        scope_row: Option<&'a Value>,
        rows: Option<&'a [Value]>,
        row_index: Option<usize>,
        cursor: &mut f64,
        col: &mut usize,
        page: &mut usize,
        page_count: &mut usize,
    ) {
        for level in 0..up_to.min(groups.len()) {
            if active[level].is_none() || !groups[level].repeat_header {
                continue;
            }
            if let Some(header) = groups[level].header.as_ref() {
                self.place_band(
                    header, alias, scope_row, rows, row_index, cursor, col, page, page_count,
                );
            }
        }
    }

    /// Depth-first placement inside a positioned container: children sit at
    /// their own frames relative to the parent box; nested repeats stack rows
    /// inside the parent (no page breaks below body level — overflow is
    /// reported); conditionals are evaluated with their active scopes.
    fn place_tree(&mut self, stack: &mut Vec<FrameJob<'a>>) {
        while let Some(job) = stack.pop() {
            let FrameJob {
                node,
                ox,
                oy,
                page,
                depth,
                scopes,
                rows,
                row_index,
            } = job;
            let id = node_id(&node).to_string();
            // The guard evaluates with the row scopes active: a row-scoped
            // suppression hides only its placement (WP7).
            if self.visibility_hidden(&node, page, &scopes, rows, row_index) {
                continue;
            }
            match &node {
                ResolvedNode::Repeat {
                    collection_path,
                    alias,
                    children,
                    frame,
                    groups,
                    ..
                } => {
                    if collection_path.is_empty() {
                        self.warn(
                            &id,
                            WarningCode::RepeatWithoutCollection,
                            format!(
                                "repeat \"{id}\" has no collectionPath; rendering children once"
                            ),
                        );
                        self.push_children(
                            &node,
                            ox,
                            oy,
                            page,
                            depth + 1,
                            scopes,
                            rows,
                            row_index,
                            stack,
                        );
                        continue;
                    }
                    match self.resolve(collection_path, &scopes) {
                        Some(Value::Array(rows)) if !rows.is_empty() => {
                            let alias = if alias.is_empty() {
                                "item"
                            } else {
                                alias.as_str()
                            };
                            let stride = frame
                                .as_ref()
                                .map(|f| f.height.as_f64())
                                .unwrap_or(0.0)
                                .max(0.0);
                            let fx = frame.as_ref().map(|f| f.x.as_f64()).unwrap_or(0.0);
                            let fy = frame.as_ref().map(|f| f.y.as_f64()).unwrap_or(0.0);
                            // Nested repeats never break pages (overlap is
                            // reported) — a nested repeat's groups cannot
                            // execute: rows render flat + the honest warning
                            // (WP8, docs/FORMAT.md §Groups).
                            if !groups.is_empty() {
                                self.warn(
                                    &id,
                                    WarningCode::GroupsUnsupported,
                                    format!(
                                        "nested repeat \"{id}\" carries groups; groups break at body level only — rendering rows flat (the group bands do not print)"
                                    ),
                                );
                            }
                            let body_bottom = self.geo.body_top + self.geo.body_h;
                            for (i, row) in rows.iter().enumerate() {
                                let row_y = oy + fy + stride * i as f64;
                                if row_y + stride > body_bottom
                                    && !self.overflow_warned.contains(&id)
                                {
                                    self.overflow_warned.insert(id.clone());
                                    self.warn(
                                        &id,
                                        WarningCode::PositionedOverflow,
                                        format!(
                                            "nested repeat \"{id}\" overflows the page body; rows keep drawing below (overlap allowed, no nested page breaks)"
                                        ),
                                    );
                                }
                                let (placed, jobs) = self.emit_row_jobs(
                                    &id,
                                    &node,
                                    ox + fx,
                                    row_y,
                                    page,
                                    depth,
                                    alias,
                                    row,
                                    Some(rows.as_slice()),
                                    i,
                                    &scopes,
                                    children,
                                    None,
                                );
                                self.out.push(placed);
                                let mut row_stack = jobs;
                                self.place_tree(&mut row_stack);
                            }
                        }
                        _ => {
                            self.warn(
                                &id,
                                WarningCode::RepeatWithoutCollection,
                                format!(
                                    "repeat \"{id}\" collection {collection_path:?} is not a non-empty array in the data; rendering children once"
                                ),
                            );
                            self.push_children(
                                &node,
                                ox,
                                oy,
                                page,
                                depth + 1,
                                scopes,
                                rows,
                                row_index,
                                stack,
                            );
                        }
                    }
                }
                ResolvedNode::Conditional {
                    condition, frame, ..
                } => {
                    let known = known_condition(condition.as_ref());
                    let Some((path, operator, expected)) = known else {
                        let message = match condition {
                            None => format!(
                                "condition \"{id}\" is unbound (no conditions entry); rendering children once"
                            ),
                            Some(c) => format!(
                                "condition \"{id}\" uses operator {:?} which is not supported here; rendering children once",
                                c.operator.as_str()
                            ),
                        };
                        self.warn(
                            &id,
                            match condition {
                                None => WarningCode::UnboundConditional,
                                Some(_) => WarningCode::UnknownOperator,
                            },
                            message,
                        );
                        self.push_children(
                            &node,
                            ox,
                            oy,
                            page,
                            depth + 1,
                            scopes,
                            rows,
                            row_index,
                            stack,
                        );
                        continue;
                    };
                    let field = self.resolve(path, &scopes);
                    let holds = match (operator, expected) {
                        (ConditionOperator::Truthy, _) => js_truthy(field),
                        (ConditionOperator::Falsy, _) => !js_truthy(field),
                        (ConditionOperator::Equals, Some(expected)) => {
                            field.is_some() && compare(field, expected)
                        }
                        (ConditionOperator::NotEquals, Some(expected)) => {
                            !(field.is_some() && compare(field, expected))
                        }
                        _ => {
                            self.warn(
                                &id,
                                WarningCode::UnboundConditional,
                                format!(
                                    "condition \"{id}\" compares without a scalar value; rendering children once"
                                ),
                            );
                            true
                        }
                    };
                    if !holds {
                        continue;
                    }
                    let fx = frame.as_ref().map(|f| f.x.as_f64()).unwrap_or(0.0);
                    let fy = frame.as_ref().map(|f| f.y.as_f64()).unwrap_or(0.0);
                    self.out.push(Placed {
                        page,
                        depth,
                        x: ox + fx,
                        y: oy + fy,
                        node: node.clone(),
                        scopes: scopes.clone(),
                        rows,
                        row_index,
                    });
                    self.push_children_raw(
                        &node,
                        ox + fx,
                        oy + fy,
                        page,
                        depth + 1,
                        scopes,
                        rows,
                        row_index,
                        stack,
                    );
                }
                _ => {
                    let fx = frame_of(&node).map(|f| f.x.as_f64()).unwrap_or(0.0);
                    let fy = frame_of(&node).map(|f| f.y.as_f64()).unwrap_or(0.0);
                    self.out.push(Placed {
                        page,
                        depth,
                        x: ox + fx,
                        y: oy + fy,
                        node: node.clone(),
                        scopes: scopes.clone(),
                        rows,
                        row_index,
                    });
                    self.push_children_raw(
                        &node,
                        ox + fx,
                        oy + fy,
                        page,
                        depth + 1,
                        scopes,
                        rows,
                        row_index,
                        stack,
                    );
                }
            }
        }
    }

    /// Push a container's children on the stack, offset by the container's own
    /// frame (children are relative to the parent content box).
    fn push_children<'s>(
        &self,
        node: &ResolvedNode,
        ox: f64,
        oy: f64,
        page: usize,
        depth: usize,
        scopes: Vec<Scope<'a>>,
        rows: Option<&'a [Value]>,
        row_index: Option<usize>,
        stack: &mut Vec<FrameJob<'a>>,
    ) {
        let fx = frame_of(node).map(|f| f.x.as_f64()).unwrap_or(0.0);
        let fy = frame_of(node).map(|f| f.y.as_f64()).unwrap_or(0.0);
        self.push_children_raw(
            node,
            ox + fx,
            oy + fy,
            page,
            depth,
            scopes,
            rows,
            row_index,
            stack,
        );
    }

    fn push_children_raw(
        &self,
        node: &ResolvedNode,
        cx: f64,
        cy: f64,
        page: usize,
        depth: usize,
        scopes: Vec<Scope<'a>>,
        rows: Option<&'a [Value]>,
        row_index: Option<usize>,
        stack: &mut Vec<FrameJob<'a>>,
    ) {
        if let Some(children) = children_of(node) {
            for child in children.iter().rev() {
                stack.push(FrameJob {
                    node: child.clone(),
                    ox: cx,
                    oy: cy,
                    page,
                    depth,
                    scopes: scopes.clone(),
                    rows,
                    row_index,
                });
            }
        }
    }
}

fn style_hints_of(node: &ResolvedNode) -> Option<&rpt_core::NodeStyle> {
    match node {
        ResolvedNode::Section { style_hints, .. }
        | ResolvedNode::Repeat { style_hints, .. }
        | ResolvedNode::Conditional { style_hints, .. }
        | ResolvedNode::Text { style_hints, .. }
        | ResolvedNode::Field { style_hints, .. }
        | ResolvedNode::Image { style_hints, .. }
        | ResolvedNode::Table { style_hints, .. }
        | ResolvedNode::Checkbox { style_hints, .. }
        | ResolvedNode::Barcode { style_hints, .. }
        | ResolvedNode::Crosstab { style_hints, .. }
        | ResolvedNode::Chart { style_hints, .. } => style_hints.as_ref(),
    }
}

/// The band extent (`y + height`) for cursor accounting (WP8 bands).
fn band_extent(node: &ResolvedNode) -> f64 {
    frame_of(node).map(extent).unwrap_or(0.0)
}

/// Group-key value of one row (docs/FORMAT.md §Groups): the key path is
/// row-relative — the head segment strips when it matches the repeat's alias
/// or collection head; a missing value is `null` (determined: two rows without
/// the key belong to the same group; nothing is invented).
fn group_key_value(
    group: &ResolvedGroup,
    alias: &str,
    collection_head: &str,
    row: &Value,
    data: &Value,
) -> Value {
    let parts: Vec<&str> = group
        .key_path
        .split('.')
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return Value::Null;
    }
    let head = parts[0];
    let key_parts: Vec<&str> = if (!alias.is_empty() && head == alias)
        || (!collection_head.is_empty() && head == collection_head)
    {
        parts[1..].to_vec()
    } else {
        parts.clone()
    };
    if key_parts.is_empty() {
        return Value::Null;
    }
    walk_key(row, &key_parts)
        .or_else(|| walk_key(data, &parts))
        .cloned()
        .unwrap_or(Value::Null)
}

fn walk_key<'v>(value: &'v Value, parts: &[&str]) -> Option<&'v Value> {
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

/// Deterministic key comparison for sorting and key-change detection (WP8):
/// numbers compare on exact `Decimal` (money-safe, D014), strings and
/// booleans lexicographically, null orders first, mixed types by canonical
/// JSON (never equal across types).
fn compare_key_values(a: &Value, b: &Value) -> Ordering {
    if let (Value::Number(_), Value::Number(_)) = (a, b) {
        return match (numeric(a), numeric(b)) {
            (Some(x), Some(y)) => x.cmp(&y),
            _ => Ordering::Equal,
        };
    }
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.cmp(b),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        (Value::Null, Value::Null) => Ordering::Equal,
        (Value::Null, _) => Ordering::Less,
        (_, Value::Null) => Ordering::Greater,
        _ => serde_json::to_string(a)
            .unwrap_or_default()
            .cmp(&serde_json::to_string(b).unwrap_or_default()),
    }
}
