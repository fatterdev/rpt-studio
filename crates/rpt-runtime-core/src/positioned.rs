//! Positioned pagination ([docs/FORMAT.md](../../docs/FORMAT.md) §Positioned
//! layout, EXECUTIVE-PLAN §3.1 / WP3): the runtime's own paginator for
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

use crate::eval::{Scope, compare, js_truthy, resolve_path};
use crate::exprs::{ExprInput, ExprsEngine};
use crate::render::{Diagnostic, codes};
use crate::totals::{TotalEngine, numeric};
use rpt_core::{
    ConditionOperator, Frame, Layout, PageSize, PresetSize, ProjectIr, SectionRole, SortDir,
};
use rpt_export_core::resolve::{
    ResolvedGroup, ResolvedNode, known_condition, node_filter, node_id, node_visibility,
    resolve_document, root_children,
};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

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
    /// The displayed page number (1-based; group `resetPageNumber` restarts it).
    pub display_page: usize,
    pub depth: usize,
    pub x: f64,
    pub y: f64,
    pub node: ResolvedNode,
    pub scopes: Vec<Scope<'a>>,
    pub rows: Option<&'a [Value]>,
    pub row_index: Option<usize>,
    /// The effective frame height in mm (PR3 grow-to-fit): `None` = the
    /// node's authored frame height; `Some` = the measured/grown height the
    /// backends draw the box with.
    pub height: Option<f64>,
}

/// The paginated positioned document: header/footer stamps (expanded per page)
/// and body placements. `page_count` drives the backend page geometry.
#[derive(Debug)]
pub(crate) struct PositionedDoc<'a> {
    pub header: Vec<Placed<'a>>,
    pub footer: Vec<Placed<'a>>,
    pub body: Vec<Placed<'a>>,
    pub page_count: usize,
    pub diagnostics: Vec<Diagnostic>,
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
    /// Height of the report-header band on the first page. The report header
    /// sits above the page-header stamp; the page header shifts down by this
    /// extent on page 0 only and the body flow starts after both bands.
    pub report_header_extent: f64,
    pub columns: usize,
    pub col_w: f64,
}

impl PositionedGeometry {
    pub(crate) fn body_top_for(&self, page: usize) -> f64 {
        self.body_top
            + if page == 0 {
                self.report_header_extent
            } else {
                0.0
            }
    }

    pub(crate) fn body_h_for(&self, page: usize) -> f64 {
        let extra = if page == 0 {
            self.report_header_extent
        } else {
            0.0
        };
        (self.body_h - extra).max(1.0)
    }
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
        report_header_extent: 0.0,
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
        | ResolvedNode::Chart { frame, .. }
        | ResolvedNode::Gauge { frame, .. }
        | ResolvedNode::Sparkline { frame, .. }
        | ResolvedNode::Map { frame, .. } => frame.as_ref(),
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

/// The tolerance under which two millimetre lengths are the same frame.
const HEIGHT_EPSILON: f64 = 1e-9;

/// The print state and registries one grow-to-fit measurement evaluates
/// against: the placement's scopes and row cursor, the document data and the
/// shared total/expression engines.
struct MeasureCtx<'a, 'b> {
    display_page: usize,
    scopes: &'b [Scope<'a>],
    rows: Option<&'a [Value]>,
    row_index: Option<usize>,
    data: &'a Value,
    fields: &'b [rpt_core::Field],
    totals: &'b TotalEngine<'a>,
    exprs: &'b mut ExprsEngine,
}

/// The grow-to-fit height of one node (PR3, docs/FORMAT.md §Layout behavior
/// tokens): the authored frame height unless the node carries `canGrow`.
///
/// Closed semantics: a text/field leaf grows to its measured content height
/// (the shared wrap metrics the PDF painter uses, so HTML and PDF agree); an
/// image grows to its intrinsic aspect height at the frame width; a container
/// grows to its children's extent. The enclosing body/row/band box grows by
/// the same amount and the following placements shift; the paginator breaks on
/// the grown height.
fn grown_height<'a>(
    node: &ResolvedNode,
    ctx: &mut MeasureCtx<'a, '_>,
    assets: &HashMap<String, Vec<u8>>,
) -> f64 {
    let Some(frame) = frame_of(node) else {
        return 0.0;
    };
    let mut height = frame.height.as_f64();
    let Some(hints) = style_hints_of(node) else {
        return height;
    };
    if !hints.can_grow() {
        return height;
    }
    let width = frame.width.as_f64().max(0.0);
    match node {
        ResolvedNode::Text { text, runs, .. } => {
            let measured = match runs {
                Some(runs) => {
                    let resolved = measure_runs(runs, ctx);
                    crate::layout::measure_leaf_height_mm(None, Some(&resolved), Some(hints), width)
                }
                None => crate::layout::measure_leaf_height_mm(Some(text), None, Some(hints), width),
            };
            height = height.max(measured);
        }
        ResolvedNode::Field { .. } => {
            let value = measure_field_value(node, ctx);
            height = height.max(crate::layout::measure_leaf_height_mm(
                Some(&value),
                None,
                Some(hints),
                width,
            ));
        }
        ResolvedNode::Image {
            asset_id,
            data_path,
            ..
        } => {
            if let Some((w, h)) = image_dimensions(
                asset_id.as_deref(),
                data_path.as_deref(),
                ctx.scopes,
                ctx.data,
                assets,
            )
            .filter(|(w, _)| *w > 0)
            {
                height = height.max(width * h as f64 / w as f64);
            }
        }
        ResolvedNode::Section { .. } | ResolvedNode::Conditional { .. } => {
            for child in children_of(node).unwrap_or(&[]) {
                let cy = frame_of(child).map(|f| f.y.as_f64()).unwrap_or(0.0);
                height = height.max(cy + grown_height(child, ctx, assets));
            }
        }
        // A repeat's own frame is its row stride; the rows grow individually.
        _ => {}
    }
    height
}

/// Resolve one text node's runs to literal text for measurement (PR3): the
/// same value rules the backends apply; diagnostics are discarded here (the
/// backend emits them once).
fn measure_runs<'a>(
    runs: &[rpt_core::TextRun],
    ctx: &mut MeasureCtx<'a, '_>,
) -> Vec<rpt_core::TextRun> {
    let required: HashSet<String> = HashSet::new();
    let mut scratch: Vec<Diagnostic> = Vec::new();
    crate::render::resolve_runs(runs, None, |run| {
        let path_value = run
            .field_path
            .as_deref()
            .and_then(|path| resolve_path(path, ctx.scopes, ctx.data));
        let expr_value = run.expr.as_ref().map(|expr| {
            let input = ExprInput {
                scopes: ctx.scopes,
                rows: ctx.rows,
                row_index: ctx.row_index,
                page: Some(ctx.display_page),
                total_pages: None,
                groups: &[],
                row: None,
            };
            ctx.exprs.eval(&expr.source, ctx.totals, input)
        });
        crate::render::run_value(
            ctx.fields,
            run,
            "",
            path_value,
            expr_value,
            &required,
            &mut scratch,
        )
    })
}

/// Resolve one field node's displayed text for measurement (PR3): the same
/// total/expr/path/format rules the backends apply.
fn measure_field_value<'a>(node: &ResolvedNode, ctx: &mut MeasureCtx<'a, '_>) -> String {
    let id = node_id(node).to_string();
    if let Some(def) = ctx.totals.total_of_node(&id) {
        let format = rpt_core::field_format_for(ctx.fields, &def.field_path).cloned();
        return match ctx
            .totals
            .display_value(&id, ctx.scopes, Some(ctx.display_page))
        {
            Ok(value) => crate::render::format_or_raw(format.as_ref(), &value),
            Err(_) => String::new(),
        };
    }
    let ResolvedNode::Field {
        path, expr, format, ..
    } = node
    else {
        return String::new();
    };
    if let Some(script) = expr {
        let input = ExprInput {
            scopes: ctx.scopes,
            rows: ctx.rows,
            row_index: ctx.row_index,
            page: Some(ctx.display_page),
            total_pages: None,
            groups: &[],
            row: None,
        };
        return match ctx.exprs.eval(script, ctx.totals, input) {
            Ok(value) if !value.is_null() => crate::render::value_to_string(&value),
            _ => String::new(),
        };
    }
    match path
        .as_deref()
        .and_then(|path| resolve_path(path, ctx.scopes, ctx.data))
    {
        Some(value) if !value.is_null() => crate::render::format_or_raw(format.as_ref(), value),
        _ => String::new(),
    }
}

/// The intrinsic pixel size of a positioned image (PR3): a static asset's
/// bytes or the row's data-bound image value. `None` = no resolvable bytes
/// (the image renders the empty box; there is no content to fit).
fn image_dimensions(
    asset_id: Option<&str>,
    data_path: Option<&str>,
    scopes: &[Scope<'_>],
    data: &Value,
    assets: &HashMap<String, Vec<u8>>,
) -> Option<(u32, u32)> {
    let bytes_for_path = |path: &str| -> Option<Vec<u8>> {
        let value = resolve_path(path, scopes, data)?;
        let uri = crate::images::image_src_from_value(value)?;
        crate::images::bytes_from_data_uri(&uri)
    };
    if let Some(path) = data_path {
        return bytes_for_path(path).and_then(|bytes| crate::images::dimensions(&bytes));
    }
    let asset = asset_id?;
    if let Some(path) = asset.strip_prefix(rpt_core::v2::IMAGE_DATA_PATH_PREFIX) {
        return bytes_for_path(path).and_then(|bytes| crate::images::dimensions(&bytes));
    }
    crate::images::dimensions(assets.get(asset)?)
}

/// Paginate a positioned document against data. Every node of the document
/// comes out as a `Placed` item (depth-first); backends never recurse. The
/// totals engine accumulates page-scope buckets while rows are placed and is
/// returned sealed for display resolution.
pub(crate) fn paginate<'a>(
    ir: &ProjectIr,
    data: &'a Value,
    variables: &[rpt_core::v2::VariableDef],
    special: &std::collections::HashMap<String, rpt_core::v2::Node>,
    style_when: &std::collections::HashMap<String, Vec<rpt_core::v2::StyleWhenRule>>,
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
    let mut resolved = resolve_document(ir);
    crate::render::apply_special_kinds(&mut resolved, special);
    crate::render::apply_style_when(&mut resolved, style_when);
    let children = root_children(&resolved);

    let mut header_src: Vec<ResolvedNode> = Vec::new();
    let mut footer_src: Vec<ResolvedNode> = Vec::new();
    let mut body_src: Vec<ResolvedNode> = Vec::new();
    for node in children {
        match role_of(&node) {
            Some(SectionRole::PageHeader) => header_src.push(node),
            Some(SectionRole::PageFooter) => footer_src.push(node),
            _ => body_src.push(node),
        }
    }

    let mut engine = TotalEngine::build(ir, data);
    // One expression engine per positioned render (D014 / WP7): the
    // visibility guards evaluate here (placement time) and the backends keep
    // evaluating the value scripts on the same engine — one cursor, one
    // Global/Shared state per render.
    let mut exprs = crate::exprs::ExprsEngine::new(data);
    exprs.with_variables(variables.to_vec());
    // PR3: the static asset bytes feed the image grow-to-fit measurement.
    let assets: HashMap<String, Vec<u8>> = ir
        .assets
        .iter()
        .filter_map(|asset| {
            rpt_core::b64::decode(&asset.data_base64).map(|bytes| (asset.id.clone(), bytes))
        })
        .collect();
    let fields = ir.fields.as_slice();

    let header_extent = header_src
        .iter()
        .map(|node| {
            let y = frame_of(node).map(|f| f.y.as_f64()).unwrap_or(0.0);
            y + grown_height(
                node,
                &mut MeasureCtx {
                    display_page: 1,
                    scopes: &[],
                    rows: None,
                    row_index: None,
                    data,
                    fields,
                    totals: &engine,
                    exprs: &mut exprs,
                },
                &assets,
            )
        })
        .fold(0.0_f64, f64::max);
    let report_header_extent = body_src
        .iter()
        .filter(|node| matches!(role_of(node), Some(SectionRole::ReportHeader)))
        .map(|node| {
            let y = frame_of(node).map(|f| f.y.as_f64()).unwrap_or(0.0);
            y + grown_height(
                node,
                &mut MeasureCtx {
                    display_page: 1,
                    scopes: &[],
                    rows: None,
                    row_index: None,
                    data,
                    fields,
                    totals: &engine,
                    exprs: &mut exprs,
                },
                &assets,
            )
        })
        .fold(0.0_f64, f64::max)
        .min(content_h(ir));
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
    let mut geo = geometry(ir, header_extent, footer_extent);
    geo.report_header_extent = report_header_extent;

    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let mut overflow_warned: HashSet<String> = HashSet::new();
    let mut header: Vec<Placed> = Vec::new();
    let mut footer: Vec<Placed> = Vec::new();
    let mut body: Vec<Placed> = Vec::new();

    // Body pagination state.
    let mut cursor = Cursor {
        y: 0.0, // relative to body_top
        col: 0,
        page: 0,
        page_count: 1,
    };
    let display_pages: Vec<usize>;

    {
        let mut walker = Walker {
            data,
            geo: &geo,
            fields,
            assets: &assets,
            diagnostics: &mut diagnostics,
            overflow_warned: &mut overflow_warned,
            totals: &mut engine,
            exprs: &mut exprs,
            out: &mut body,
            display_pages: vec![1],
            reset_page: 0,
        };
        for node in &body_src {
            walker.place_body(node, &mut cursor);
        }
        display_pages = walker.display_pages.clone();
    }
    // Page-scope buckets are complete once the body walk is done.
    engine.seal_page_buckets();

    // Stamp the roles on every page the body produced, expanded depth-first.
    for p in 0..cursor.page_count {
        let display_page = display_pages.get(p).copied().unwrap_or(p + 1);
        for (src, out, is_header) in [
            (&header_src, &mut header, true),
            (&footer_src, &mut footer, false),
        ] {
            let oy = if is_header && p == 0 {
                report_header_extent
            } else {
                0.0
            };
            let mut stack: Vec<FrameJob<'_>> = src
                .iter()
                .rev()
                .map(|node| FrameJob {
                    node: node.clone(),
                    ox: 0.0,
                    oy,
                    page: p,
                    depth: 0,
                    scopes: Vec::new(),
                    rows: None,
                    row_index: None,
                })
                .collect();
            let mut ctx = StaticCtx {
                data,
                fields,
                assets: &assets,
                diagnostics: &mut diagnostics,
                totals: &engine,
                exprs: &mut exprs,
                display_page,
            };
            expand_static(&mut stack, out, &mut ctx);
        }
    }

    (
        PositionedDoc {
            header,
            footer,
            body,
            page_count: cursor.page_count,
            diagnostics,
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

/// The body placement cursor: the vertical offset inside the current column,
/// the column, the physical page and the page count.
struct Cursor {
    y: f64,
    col: usize,
    page: usize,
    page_count: usize,
}

/// The row scope a band or a synthetic row places under: the active row (a
/// band may place outside a row), the row list it belongs to and its index.
#[derive(Clone, Copy)]
struct RowScope<'a> {
    row: Option<&'a Value>,
    rows: Option<&'a [Value]>,
    row_index: Option<usize>,
}

/// One grouped repeat being placed: the anchor, its selected rows and the box
/// geometry the group walk needs.
#[derive(Clone, Copy)]
struct RepeatSpec<'n, 'a> {
    id: &'n str,
    node: &'n ResolvedNode,
    groups: &'n [ResolvedGroup],
    rows: &'a [Value],
    kept: &'n [usize],
    alias: &'n str,
    collection_head: &'n str,
    stride: f64,
    fx: f64,
    fy: f64,
    children: &'n [ResolvedNode],
}

/// One synthetic row placement: the repeat it belongs to, the row box origin
/// and page, and the scope state its children inherit.
struct RowJob<'n, 'a, 'k> {
    id: &'n str,
    node: &'n ResolvedNode,
    x: f64,
    y: f64,
    page: usize,
    depth: usize,
    alias: &'n str,
    row: &'a Value,
    rows: Option<&'a [Value]>,
    row_index: usize,
    scopes: &'n [Scope<'a>],
    children: &'n [ResolvedNode],
    grouped: Option<(&'n [ResolvedGroup], &'k [Value])>,
    grown: f64,
}

/// The children expansion of one container: the placed origin and the stack
/// state every child job inherits.
struct ChildJobs<'n, 'a> {
    node: &'n ResolvedNode,
    x: f64,
    y: f64,
    page: usize,
    depth: usize,
    scopes: Vec<Scope<'a>>,
    rows: Option<&'a [Value]>,
    row_index: Option<usize>,
    stack: &'n mut Vec<FrameJob<'a>>,
}

/// The stamp-expansion context: the registries, the diagnostics sink and the
/// displayed page number every job on the stack expands against.
struct StaticCtx<'a, 'w> {
    data: &'a Value,
    fields: &'w [rpt_core::Field],
    assets: &'w HashMap<String, Vec<u8>>,
    diagnostics: &'w mut Vec<Diagnostic>,
    totals: &'w TotalEngine<'a>,
    exprs: &'w mut crate::exprs::ExprsEngine,
    display_page: usize,
}

/// Depth-first expansion of containers/leaves **without** pagination: every
/// node becomes one `Placed` item at its own frame relative to the parent box.
/// Used for the header/footer stamps (their content never reflows). The
/// visibility guard evaluates per page stamp — the page cursor is known, the
/// total page count is not (WP7).
fn expand_static<'a>(
    stack: &mut Vec<FrameJob<'a>>,
    out: &mut Vec<Placed<'a>>,
    ctx: &mut StaticCtx<'a, '_>,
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
            page: Some(ctx.display_page),
            total_pages: None,
            groups: &[],
            row: None,
        };
        let id = node_id(&node).to_string();
        let outcome = crate::exprs::visibility_outcome(
            &id,
            node_visibility(&node),
            ctx.exprs,
            ctx.totals,
            input,
            ctx.diagnostics,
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
        // PR3: a growable stamp leaf/container draws at its grown height.
        let frame_h = frame_of(&node).map(|f| f.height.as_f64()).unwrap_or(0.0);
        let grown = grown_height(
            &node,
            &mut MeasureCtx {
                display_page: ctx.display_page,
                scopes: &scopes,
                rows,
                row_index,
                data: ctx.data,
                fields: ctx.fields,
                totals: ctx.totals,
                exprs: &mut *ctx.exprs,
            },
            ctx.assets,
        );
        out.push(Placed {
            page,
            display_page: ctx.display_page,
            depth,
            x,
            y,
            node: node.clone(),
            scopes: scopes.clone(),
            rows,
            row_index,
            height: ((grown - frame_h).abs() > HEIGHT_EPSILON).then_some(grown),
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
    /// The document fields (PR3 measurement formats).
    fields: &'g [rpt_core::Field],
    /// The static asset bytes (PR3 image grow-to-fit).
    assets: &'g HashMap<String, Vec<u8>>,
    diagnostics: &'w mut Vec<Diagnostic>,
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
    /// Displayed page numbers per physical page (D018 / CE3): a group with
    /// `resetPageNumber` restarts them at its first page.
    display_pages: Vec<usize>,
    /// The physical page of the last `resetPageNumber` group open.
    reset_page: usize,
}

impl<'a> Walker<'_, 'a, '_> {
    fn error(&mut self, id: &str, code: &str, message: String) {
        self.diagnostics
            .push(Diagnostic::error(code, message).at_node(id));
    }

    fn warn(&mut self, id: &str, code: &str, message: String) {
        self.diagnostics
            .push(Diagnostic::warning(code, message).at_node(id));
    }

    fn resolve(&self, path: &str, scopes: &[Scope<'a>]) -> Option<&'a Value> {
        resolve_path(path, scopes, self.data)
    }

    /// The effective height of one node (PR3 grow-to-fit), measured with the
    /// placement's scopes and print state.
    fn grown_height(
        &mut self,
        node: &ResolvedNode,
        scopes: &[Scope<'a>],
        rows: Option<&'a [Value]>,
        row_index: Option<usize>,
        page: usize,
    ) -> f64 {
        let display_page = self.display_page(page);
        grown_height(
            node,
            &mut MeasureCtx {
                display_page,
                scopes,
                rows,
                row_index,
                data: self.data,
                fields: self.fields,
                totals: &*self.totals,
                exprs: &mut *self.exprs,
            },
            self.assets,
        )
    }

    /// The grown height of one repeat row (PR3): the repeat's stride, or the
    /// extent of a growable child (measured with the row alias active) when
    /// larger.
    fn row_grown_height(
        &mut self,
        node: &ResolvedNode,
        alias: &str,
        row: &'a Value,
        rows: Option<&'a [Value]>,
        row_index: usize,
        page: usize,
    ) -> f64 {
        let stride = frame_of(node)
            .map(|f| f.height.as_f64())
            .unwrap_or(0.0)
            .max(0.0);
        let mut height = stride;
        let scopes = [(alias.to_string(), row)];
        for child in children_of(node).unwrap_or(&[]) {
            let cy = frame_of(child).map(|f| f.y.as_f64()).unwrap_or(0.0);
            height =
                height.max(cy + self.grown_height(child, &scopes, rows, Some(row_index), page));
        }
        height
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
            page: Some(self.display_page(page)),
            total_pages: None,
            groups: &[],
            row: None,
        };
        let mut diagnostics = std::mem::take(self.diagnostics);
        let outcome = crate::exprs::visibility_outcome(
            &id,
            node_visibility(node),
            self.exprs,
            &*self.totals,
            input,
            &mut diagnostics,
        );
        self.diagnostics.extend(diagnostics);
        !matches!(outcome, crate::exprs::GuardOutcome::Render)
    }

    /// Column/page advance: fill the current column down, then across, then to
    /// the next page.
    fn advance(&mut self, cursor: &mut Cursor) {
        cursor.y = 0.0;
        if cursor.col + 1 < self.geo.columns {
            cursor.col += 1;
        } else {
            cursor.col = 0;
            cursor.page += 1;
            cursor.page_count = cursor.page_count.max(cursor.page + 1);
            while self.display_pages.len() <= cursor.page {
                let physical = self.display_pages.len();
                let display = physical.saturating_sub(self.reset_page) + 1;
                self.display_pages.push(display);
            }
        }
    }

    /// The displayed number of a physical page (1-based).
    fn display_page(&self, page: usize) -> usize {
        self.display_pages
            .get(page)
            .copied()
            .unwrap_or_else(|| page.saturating_sub(self.reset_page) + 1)
    }

    /// Emit a row container (repeat iteration) with the row scope active; the
    /// row's children are returned as jobs for the depth-first walker.
    /// `grouped` carries the repeat's groups and the row's key values when the
    /// grouped walk placed it (WP8): the group-scope totals feed their
    /// instance buckets.
    fn emit_row_jobs(&mut self, job: RowJob<'_, 'a, '_>) -> (Placed<'a>, Vec<FrameJob<'a>>) {
        let RowJob {
            id,
            node,
            x,
            y,
            page,
            depth,
            alias,
            row,
            rows,
            row_index,
            scopes,
            children,
            grouped,
            grown,
        } = job;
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
            display_page: self.display_page(page),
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
                // The row box's paint is the repeat's; conditional rules ride
                // the anchor and its children, not the synthetic row.
                style_when: Vec::new(),
                children: children.to_vec(),
            },
            scopes: row_scopes.clone(),
            rows,
            row_index: Some(row_index),
            height: ((grown - frame_of(node).map(|f| f.height.as_f64()).unwrap_or(0.0)).abs()
                > HEIGHT_EPSILON)
                .then_some(grown),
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

    /// Place one top-level body node; `cursor` carries the running body state.
    /// Body-level repeats expand into rows with break tests.
    fn place_body(&mut self, node: &ResolvedNode, cursor: &mut Cursor) {
        let id = node_id(node).to_string();
        // The guard of a body-level node (a repeat, a section) hides the whole
        // subtree (WP7).
        if self.visibility_hidden(node, cursor.page, &[], None, None) {
            return;
        }
        // Crystal's report header prints once, above the page header on the
        // first page (page 0). It is placed relative to the content box top
        // and does not advance the body cursor; the page header stamp and the
        // body flow start below it on page 0.
        if matches!(role_of(node), Some(SectionRole::ReportHeader)) {
            let (fx, fy) = frame_of(node)
                .map(|f| (f.x.as_f64(), f.y.as_f64()))
                .unwrap_or((0.0, 0.0));
            let x = cursor.col as f64 * self.geo.col_w + fx;
            let y = fy;
            self.out.push(Placed {
                page: 0,
                display_page: self.display_page(0),
                depth: 0,
                x,
                y,
                node: node.clone(),
                scopes: Vec::new(),
                rows: None,
                row_index: None,
                height: None,
            });
            let mut stack: Vec<FrameJob<'a>> = children_of(node)
                .map(|children| {
                    children
                        .iter()
                        .rev()
                        .map(|child| FrameJob {
                            node: child.clone(),
                            ox: x,
                            oy: y,
                            page: 0,
                            depth: 1,
                            scopes: Vec::new(),
                            rows: None,
                            row_index: None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.place_tree(&mut stack);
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
                self.error(
                    &id,
                    codes::REPEAT_COLLECTION,
                    format!("repeat \"{id}\" has no collectionPath"),
                );
                self.place_static(node, cursor);
                return;
            }
            match self.resolve(collection_path, &[]) {
                Some(Value::Array(rows)) if rows.is_empty() => {
                    // An empty collection renders zero rows (same contract as
                    // the flow runtime: no warning, no error, no static
                    // fallback copy of the band).
                }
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
                            self.diagnostics,
                        ),
                        None => (0..rows.len()).collect(),
                    };
                    // A selection that removed every row leaves nothing to
                    // place (explicit: the collection existed, the selection is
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
                            &RepeatSpec {
                                id: &id,
                                node,
                                groups,
                                rows,
                                kept: &kept,
                                alias,
                                collection_head: &collection_head,
                                stride,
                                fx,
                                fy,
                                children,
                            },
                            cursor,
                        );
                        return;
                    }
                    for &index in &kept {
                        let row = &rows[index];
                        // PR3 grow-to-fit: a row with a growable child takes
                        // the grown height for the break test, the box and the
                        // cursor stride.
                        let row_grown = self.row_grown_height(
                            node,
                            alias,
                            row,
                            Some(rows.as_slice()),
                            index,
                            cursor.page,
                        );
                        // A row never splits: it moves whole to the next
                        // column/page when it does not fit.
                        if cursor.y + row_grown > self.geo.body_h_for(cursor.page) && cursor.y > 0.0
                        {
                            self.advance(cursor);
                        }
                        let x = cursor.col as f64 * self.geo.col_w + fx;
                        let y = self.geo.body_top_for(cursor.page) + cursor.y + fy;
                        let (placed, jobs) = self.emit_row_jobs(RowJob {
                            id: &id,
                            node,
                            x,
                            y,
                            page: cursor.page,
                            depth: 0,
                            alias,
                            row,
                            rows: Some(rows.as_slice()),
                            row_index: index,
                            scopes: &[],
                            children,
                            grouped: None,
                            grown: row_grown,
                        });
                        self.out.push(placed);
                        let mut stack = jobs;
                        self.place_tree(&mut stack);
                        cursor.y += row_grown;
                    }
                }
                _ => {
                    self.error(
                        &id,
                        codes::REPEAT_SOURCE,
                        format!(
                            "repeat \"{id}\" collection {collection_path:?} is missing or not an array in the data"
                        ),
                    );
                    self.place_static(node, cursor);
                }
            }
            return;
        }
        self.place_static(node, cursor);
    }

    /// Place a static body node: break whole, place at
    /// (column x + frame.x, body top + cursor + frame.y), advance the stack.
    fn place_static(&mut self, node: &ResolvedNode, cursor: &mut Cursor) {
        let (fx, fy, frame_h) = frame_of(node)
            .map(|f| (f.x.as_f64(), f.y.as_f64(), f.height.as_f64()))
            .unwrap_or((0.0, 0.0, 0.0));
        // The guard hides the node and its subtree before it occupies the
        // cursor (WP7). A hidden node is not measured (its value scripts never
        // run); the authored box still reserves its slot — the box is real
        // geometry the neighbours position against.
        let hidden = self.visibility_hidden(node, cursor.page, &[], None, None);
        let fh = if hidden {
            frame_h
        } else {
            // PR3 grow-to-fit: the effective height replaces the authored one
            // for the break test, the cursor advance and the backend box.
            self.grown_height(node, &[], None, None, cursor.page)
        };
        if hidden {
            cursor.y += fy + fh;
            return;
        }
        if cursor.y + fy + fh > self.geo.body_h_for(cursor.page) && cursor.y > 0.0 {
            self.advance(cursor);
        }
        let x = cursor.col as f64 * self.geo.col_w + fx;
        let y = self.geo.body_top_for(cursor.page) + cursor.y + fy;
        self.out.push(Placed {
            page: cursor.page,
            display_page: self.display_page(cursor.page),
            depth: 0,
            x,
            y,
            node: node.clone(),
            scopes: Vec::new(),
            rows: None,
            row_index: None,
            height: ((fh - frame_h).abs() > HEIGHT_EPSILON).then_some(fh),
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
                        page: cursor.page,
                        depth: 1,
                        scopes: Vec::new(),
                        rows: None,
                        row_index: None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.place_tree(&mut stack);
        cursor.y += fy + fh;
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
    fn place_grouped_repeat(&mut self, repeat: &RepeatSpec<'_, 'a>, cursor: &mut Cursor) {
        let RepeatSpec {
            id,
            node,
            groups,
            rows,
            kept,
            alias,
            collection_head,
            stride,
            fx,
            fy,
            children,
        } = *repeat;
        // Row keys: one value per level; a missing value is `null` (two rows
        // without the key belong to the same group — nothing is invented).
        // A `period` level buckets the value to its period-start ISO date
        // (PR5, docs/FORMAT.md §Groups); a non-date value keeps the raw key
        // and warns once per level. The keys ride the **selected** rows
        // (WP11): the record selection filters the source before grouping.
        let mut keys: Vec<Vec<Value>> = Vec::with_capacity(kept.len());
        let mut period_failed = vec![false; groups.len()];
        for &source_index in kept {
            let row = &rows[source_index];
            let mut row_keys = Vec::with_capacity(groups.len());
            for (level, group) in groups.iter().enumerate() {
                let raw = group_key_value(group, alias, collection_head, row, self.data);
                let key = match group.period {
                    Some(period) => match period.bucket(&raw) {
                        Some(bucket) => bucket,
                        None => {
                            if !raw.is_null() {
                                period_failed[level] = true;
                            }
                            raw
                        }
                    },
                    None => raw,
                };
                row_keys.push(key);
            }
            keys.push(row_keys);
        }
        for (level, failed) in period_failed.iter().enumerate() {
            if *failed {
                self.diagnostics.push(
                    Diagnostic::warning(
                        codes::GROUP_PERIOD,
                        format!(
                            "group \"{}\" period key is not an ISO date; rows keep the raw key",
                            groups[level].id
                        ),
                    )
                    .at_node(&groups[level].id),
                );
            }
        }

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
        // Group pagination options (D018 / CE3): instance counts per level on
        // the current page, and the page they belong to.
        let mut instance_counts: Vec<u32> = vec![0; groups.len()];
        let mut counts_page = 0usize;

        for (order_index, position) in order.iter().copied().enumerate() {
            if cursor.page != counts_page {
                instance_counts = vec![0; groups.len()];
                counts_page = cursor.page;
            }
            let source_index = kept[position];
            let row = &rows[source_index];
            let row_keys = &keys[position];
            // PR3 grow-to-fit: the row's effective height (stride or a
            // growable child's measured extent).
            let row_grown =
                self.row_grown_height(node, alias, row, Some(rows), source_index, cursor.page);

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
                        RowScope {
                            row: last_row,
                            rows: Some(rows),
                            row_index: last_position,
                        },
                        cursor,
                    );
                }
                active[level] = None;
            }

            // Open the changed levels: headers print outermost first, the
            // group's first row active; keep-with-next moves the header (and
            // the re-printed outer headers) to the next page when header +
            // first row do not fit. The group pagination options apply here
            // (D018 / CE3, docs/FORMAT.md §Groups).
            for level in split..groups.len() {
                let group = &groups[level];
                let first_of_report = order_index == 0 && cursor.page == 0 && cursor.y == 0.0;
                // startNewPage: every instance starts on a fresh page.
                if group.start_new_page && !first_of_report && cursor.y > 0.0 {
                    self.advance(cursor);
                    instance_counts = vec![0; groups.len()];
                    counts_page = cursor.page;
                }
                // visibleGroupsPerPage: the cap is per level, per page.
                if let Some(cap) = group.visible_groups_per_page
                    && instance_counts[level] >= cap
                    && cursor.y > 0.0
                {
                    self.advance(cursor);
                    instance_counts = vec![0; groups.len()];
                    counts_page = cursor.page;
                }
                // minHeightToStartNewPage: not enough room to open here.
                if group.min_height_to_start_new_page > 0.0
                    && cursor.y > 0.0
                    && self.geo.body_h_for(cursor.page) - cursor.y
                        < group.min_height_to_start_new_page
                {
                    self.advance(cursor);
                    instance_counts = vec![0; groups.len()];
                    counts_page = cursor.page;
                }
                // resetPageNumber: the displayed page number restarts here —
                // before the header prints (the header shows the new number).
                if group.reset_page_number {
                    self.reset_page = cursor.page;
                    if let Some(slot) = self.display_pages.get_mut(cursor.page) {
                        *slot = 1;
                    }
                }
                if let Some(header) = group.header.as_ref() {
                    let hh = band_extent(header);
                    // keepTogether: the whole instance must fit one page (a
                    // group taller than the page body still splits).
                    if group.keep_together {
                        let instance_rows = order[order_index..]
                            .iter()
                            .take_while(|&&p| {
                                compare_key_values(&keys[p][level], &row_keys[level])
                                    == Ordering::Equal
                            })
                            .count();
                        let footer_extent = group.footer.as_ref().map(band_extent).unwrap_or(0.0);
                        let instance_h = hh + instance_rows as f64 * stride + footer_extent;
                        if instance_h <= self.geo.body_h_for(cursor.page)
                            && cursor.y + instance_h > self.geo.body_h_for(cursor.page)
                            && cursor.y > 0.0
                        {
                            self.advance(cursor);
                            instance_counts = vec![0; groups.len()];
                            counts_page = cursor.page;
                        }
                    }
                    if cursor.y + hh + row_grown > self.geo.body_h_for(cursor.page)
                        && cursor.y > 0.0
                    {
                        self.advance(cursor);
                        instance_counts = vec![0; groups.len()];
                        counts_page = cursor.page;
                        self.reprint_open_headers(
                            &active,
                            groups,
                            level,
                            alias,
                            RowScope {
                                row: Some(row),
                                rows: Some(rows),
                                row_index: Some(source_index),
                            },
                            cursor,
                        );
                    }
                    self.place_band(
                        header,
                        alias,
                        RowScope {
                            row: Some(row),
                            rows: Some(rows),
                            row_index: Some(source_index),
                        },
                        cursor,
                    );
                }
                instance_counts[level] += 1;
                active[level] = Some(row_keys[level].clone());
            }

            // The row break test (a row never splits): a mid-group break
            // re-prints the open headers on the new page (`repeatHeader`). A
            // row that cannot share a page with them continues on the next
            // one — the headers stay on the previous page (a row taller than
            // the body cannot split; no endless reprint).
            if cursor.y + row_grown > self.geo.body_h_for(cursor.page) && cursor.y > 0.0 {
                self.advance(cursor);
                self.reprint_open_headers(
                    &active,
                    groups,
                    groups.len(),
                    alias,
                    RowScope {
                        row: Some(row),
                        rows: Some(rows),
                        row_index: Some(source_index),
                    },
                    cursor,
                );
                if cursor.y + row_grown > self.geo.body_h_for(cursor.page) && cursor.y > 0.0 {
                    self.advance(cursor);
                }
            }

            let x = cursor.col as f64 * self.geo.col_w + fx;
            let y = self.geo.body_top_for(cursor.page) + cursor.y + fy;
            let (placed, jobs) = self.emit_row_jobs(RowJob {
                id,
                node,
                x,
                y,
                page: cursor.page,
                depth: 0,
                alias,
                row,
                rows: Some(rows),
                row_index: source_index,
                scopes: &[],
                children,
                grouped: Some((groups, row_keys)),
                grown: row_grown,
            });
            self.out.push(placed);
            let mut stack = jobs;
            self.place_tree(&mut stack);
            cursor.y += row_grown;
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
                    RowScope {
                        row: last_row,
                        rows: Some(rows),
                        row_index: last_position,
                    },
                    cursor,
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
    fn place_band(
        &mut self,
        band: &ResolvedNode,
        alias: &str,
        scope: RowScope<'a>,
        cursor: &mut Cursor,
    ) {
        let (fx, fy, frame_h) = frame_of(band)
            .map(|f| (f.x.as_f64(), f.y.as_f64(), f.height.as_f64()))
            .unwrap_or((0.0, 0.0, 0.0));
        let scopes: Vec<Scope<'a>> = scope
            .row
            .map(|row| vec![(alias.to_string(), row)])
            .unwrap_or_default();
        // A guarded band hides (and its subtree with it) before it occupies
        // the cursor (WP7); a hidden band is not measured. The authored box
        // still reserves its slot — the neighbours position against it.
        let hidden =
            self.visibility_hidden(band, cursor.page, &scopes, scope.rows, scope.row_index);
        // PR3 grow-to-fit: a band grows to its children's extent.
        let fh = if hidden {
            frame_h
        } else {
            self.grown_height(band, &scopes, scope.rows, scope.row_index, cursor.page)
        };
        if cursor.y + fy + fh > self.geo.body_h_for(cursor.page) && cursor.y > 0.0 {
            self.advance(cursor);
        }
        if !hidden {
            let x = cursor.col as f64 * self.geo.col_w + fx;
            let y = self.geo.body_top_for(cursor.page) + cursor.y + fy;
            self.out.push(Placed {
                page: cursor.page,
                display_page: self.display_page(cursor.page),
                depth: 0,
                x,
                y,
                node: band.clone(),
                scopes: scopes.clone(),
                rows: scope.rows,
                row_index: scope.row_index,
                height: ((fh - frame_h).abs() > HEIGHT_EPSILON).then_some(fh),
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
                    page: cursor.page,
                    depth: 1,
                    scopes: scopes.clone(),
                    rows: scope.rows,
                    row_index: scope.row_index,
                })
                .collect();
            self.place_tree(&mut stack);
        }
        cursor.y += fy + fh;
    }

    /// Re-print the open groups' headers (outermost first) at the top of the
    /// continuation page (WP8 `repeatHeader`, default true). Levels at or
    /// above `up_to` are about to open and print their own header.
    fn reprint_open_headers(
        &mut self,
        active: &[Option<Value>],
        groups: &[ResolvedGroup],
        up_to: usize,
        alias: &str,
        scope: RowScope<'a>,
        cursor: &mut Cursor,
    ) {
        for level in 0..up_to.min(groups.len()) {
            let group = &groups[level];
            let reprints =
                group.repeat_header || group.union == rpt_core::v2::GroupUnion::OnEveryPage;
            if active[level].is_none() || !reprints {
                continue;
            }
            if let Some(header) = groups[level].header.as_ref() {
                self.place_band(header, alias, scope, cursor);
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
                        self.error(
                            &id,
                            codes::REPEAT_COLLECTION,
                            format!("repeat \"{id}\" has no collectionPath"),
                        );
                        self.push_children(ChildJobs {
                            node: &node,
                            x: ox,
                            y: oy,
                            page,
                            depth: depth + 1,
                            scopes,
                            rows,
                            row_index,
                            stack,
                        });
                        continue;
                    }
                    match self.resolve(collection_path, &scopes) {
                        Some(Value::Array(rows)) if rows.is_empty() => {
                            // Zero rows: place nothing (no error, no static
                            // fallback copy of the nested band).
                        }
                        Some(Value::Array(rows)) if !rows.is_empty() => {
                            let alias = if alias.is_empty() {
                                "item"
                            } else {
                                alias.as_str()
                            };
                            let fx = frame.as_ref().map(|f| f.x.as_f64()).unwrap_or(0.0);
                            let fy = frame.as_ref().map(|f| f.y.as_f64()).unwrap_or(0.0);
                            // Nested repeats never break pages (overlap is
                            // reported) — a nested repeat's groups cannot
                            // execute: rows render flat + the warning
                            // (WP8, docs/FORMAT.md §Groups).
                            if !groups.is_empty() {
                                self.error(
                                    &id,
                                    codes::GROUPS_UNSUPPORTED,
                                    format!(
                                        "nested repeat \"{id}\" carries groups; groups break at body level only (the group bands cannot execute here)"
                                    ),
                                );
                            }
                            let body_bottom =
                                self.geo.body_top_for(page) + self.geo.body_h_for(page);
                            let mut row_y = oy + fy;
                            for (i, row) in rows.iter().enumerate() {
                                // PR3: a nested row grows with its children
                                // (the following rows shift by the grown
                                // height; no page breaks below body level).
                                let row_grown = self.row_grown_height(
                                    &node,
                                    alias,
                                    row,
                                    Some(rows.as_slice()),
                                    i,
                                    page,
                                );
                                if row_y + row_grown > body_bottom
                                    && !self.overflow_warned.contains(&id)
                                {
                                    self.overflow_warned.insert(id.clone());
                                    self.warn(
                                        &id,
                                        codes::LAYOUT_OVERFLOW,
                                        format!(
                                            "nested repeat \"{id}\" overflows the page body; rows keep drawing below (overlap allowed, no nested page breaks)"
                                        ),
                                    );
                                }
                                let (placed, jobs) = self.emit_row_jobs(RowJob {
                                    id: &id,
                                    node: &node,
                                    x: ox + fx,
                                    y: row_y,
                                    page,
                                    depth,
                                    alias,
                                    row,
                                    rows: Some(rows.as_slice()),
                                    row_index: i,
                                    scopes: &scopes,
                                    children,
                                    grouped: None,
                                    grown: row_grown,
                                });
                                self.out.push(placed);
                                let mut row_stack = jobs;
                                self.place_tree(&mut row_stack);
                                row_y += row_grown;
                            }
                        }
                        _ => {
                            self.error(
                                &id,
                                codes::REPEAT_SOURCE,
                                format!(
                                    "repeat \"{id}\" collection {collection_path:?} is missing or not an array in the data"
                                ),
                            );
                            self.push_children(ChildJobs {
                                node: &node,
                                x: ox,
                                y: oy,
                                page,
                                depth: depth + 1,
                                scopes,
                                rows,
                                row_index,
                                stack,
                            });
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
                        self.error(
                            &id,
                            match condition {
                                None => codes::CONDITION_UNBOUND,
                                Some(_) => codes::CONDITION_OPERATOR,
                            },
                            message,
                        );
                        self.push_children(ChildJobs {
                            node: &node,
                            x: ox,
                            y: oy,
                            page,
                            depth: depth + 1,
                            scopes,
                            rows,
                            row_index,
                            stack,
                        });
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
                            self.error(
                                &id,
                                codes::CONDITION_UNBOUND,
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
                    let frame_h = frame.as_ref().map(|f| f.height.as_f64()).unwrap_or(0.0);
                    let grown = self.grown_height(&node, &scopes, rows, row_index, page);
                    self.out.push(Placed {
                        page,
                        display_page: self.display_page(page),
                        depth,
                        x: ox + fx,
                        y: oy + fy,
                        node: node.clone(),
                        scopes: scopes.clone(),
                        rows,
                        row_index,
                        height: ((grown - frame_h).abs() > HEIGHT_EPSILON).then_some(grown),
                    });
                    self.push_children_raw(ChildJobs {
                        node: &node,
                        x: ox + fx,
                        y: oy + fy,
                        page,
                        depth: depth + 1,
                        scopes,
                        rows,
                        row_index,
                        stack,
                    });
                }
                _ => {
                    let fx = frame_of(&node).map(|f| f.x.as_f64()).unwrap_or(0.0);
                    let fy = frame_of(&node).map(|f| f.y.as_f64()).unwrap_or(0.0);
                    let frame_h = frame_of(&node).map(|f| f.height.as_f64()).unwrap_or(0.0);
                    let grown = self.grown_height(&node, &scopes, rows, row_index, page);
                    self.out.push(Placed {
                        page,
                        display_page: self.display_page(page),
                        depth,
                        x: ox + fx,
                        y: oy + fy,
                        node: node.clone(),
                        scopes: scopes.clone(),
                        rows,
                        row_index,
                        height: ((grown - frame_h).abs() > HEIGHT_EPSILON).then_some(grown),
                    });
                    self.push_children_raw(ChildJobs {
                        node: &node,
                        x: ox + fx,
                        y: oy + fy,
                        page,
                        depth: depth + 1,
                        scopes,
                        rows,
                        row_index,
                        stack,
                    });
                }
            }
        }
    }

    /// Push a container's children on the stack, offset by the container's own
    /// frame (children are relative to the parent content box).
    fn push_children(&self, mut job: ChildJobs<'_, 'a>) {
        let fx = frame_of(job.node).map(|f| f.x.as_f64()).unwrap_or(0.0);
        let fy = frame_of(job.node).map(|f| f.y.as_f64()).unwrap_or(0.0);
        job.x += fx;
        job.y += fy;
        self.push_children_raw(job);
    }

    fn push_children_raw(&self, job: ChildJobs<'_, 'a>) {
        let ChildJobs {
            node,
            x,
            y,
            page,
            depth,
            scopes,
            rows,
            row_index,
            stack,
        } = job;
        if let Some(children) = children_of(node) {
            for child in children.iter().rev() {
                stack.push(FrameJob {
                    node: child.clone(),
                    ox: x,
                    oy: y,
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
        | ResolvedNode::Chart { style_hints, .. }
        | ResolvedNode::Gauge { style_hints, .. }
        | ResolvedNode::Sparkline { style_hints, .. }
        | ResolvedNode::Map { style_hints, .. } => style_hints.as_ref(),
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
    crate::eval::walk_segments(value, parts)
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
