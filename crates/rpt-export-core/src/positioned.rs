//! Positioned export (docs/FORMAT.md §Positioned layout): one static walker
//! that turns a `document.layout = "positioned"` IR into placement events the
//! four exporters map onto their template syntax.
//!
//! Export semantics (the runtime owns pagination — exporters cannot paginate):
//! - the first-page layout is computed with the same stacking rule the runtime
//!   paginator uses (body_top = header extent; placement = cursor + frame.y;
//!   cursor += frame.y + height) but without page breaks;
//! - `pageHeader`/`pageFooter` role sections are emitted once at their frame
//!   position (static stamps);
//! - a repeat anchors at its frame origin (no fixed height — rows grow) and
//!   emits ONE row box (height = frame.height stride) inside the loop; row
//!   children keep their frame offsets relative to the row box, which is
//!   `position: relative`, so no per-row coordinate math is needed;
//! - `pageSetup.columns` is a paginator concern: exports emit column-relative
//!   frames (single visible column).

use crate::document::ExportDocument;
use crate::resolve::{ResolvedNode, node_id, node_visibility, root_children};
use crate::tables::CellEmit;
use rpt_core::{Condition, Frame, NodeStyle, PageSize, PresetSize, ProjectIr, SectionRole};
use std::collections::HashMap;

/// Which boundary of a group a band prints at (WP8): the header when the
/// group opens (this row starts the group), the footer when it closes (this
/// row ends it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBandKind {
    Header,
    Footer,
}

/// Placement box in millimetres (context-relative: absolute against the page
/// content box for top-level items, against the nearest positioned ancestor
/// box otherwise — CSS resolves it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxMm {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl BoxMm {
    fn from_frame(frame: &Frame, x: f64, y: f64) -> Self {
        Self {
            x,
            y,
            width: frame.width.as_f64(),
            height: frame.height.as_f64(),
        }
    }
}

/// One placement event. Containers are followed by their children events and a
/// matching [`Ev::Close`].
#[derive(Debug, Clone)]
pub enum Ev {
    /// Visibility guard wrapper (D014 / WP7, docs/FORMAT.md §Visibility):
    /// opened before the wrapped node's events and closed right after them.
    /// `expr: None` = the unresolved guard (`expr: null` in the registry): the
    /// exporter emits only the honest comment — the node is not emitted (it
    /// stays hidden, matching the runtime).
    OpenVisibility {
        id: String,
        expr: Option<String>,
    },
    /// Group band wrapper (D014 / WP8, docs/FORMAT.md §Groups): opened before
    /// the band's events and closed right after them; the target's
    /// group-start/end construct references the group id — the host computes
    /// the per-row booleans (does this row open/close the group?), the key
    /// expression never appears in the template.
    OpenGroupBand {
        group_id: String,
        kind: GroupBandKind,
    },
    /// Row filter wrapper (D014 / WP11, docs/FORMAT.md §Filters): opened
    /// before the repeat's row events and closed right after them — the
    /// target's if-construct around an engine call (the row filter script by
    /// repeat id; truthy keeps the row). The source record selection never
    /// appears in the template.
    OpenFilter {
        id: String,
        expr: String,
    },
    OpenSection {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
    },
    /// The exporter wraps the box in its conditional syntax; `None` = unbound
    /// conditional (children once + honest placeholder comment).
    OpenConditional {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
        condition: Option<Condition>,
        /// Innermost loop alias active for the condition path (Razor needs it).
        alias: Option<String>,
    },
    /// Repeat anchor; exactly one [`Ev::OpenRow`] body follows (the loop
    /// template). The anchor has no fixed height: rows grow. `enclosing`
    /// carries the outer loop alias for source-path mapping (Razor/Vue).
    OpenRepeat {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
        collection: String,
        alias: String,
        stride: f64,
        enclosing: Option<String>,
    },
    /// One row of the innermost repeat: `position: relative` box, height =
    /// stride; children place at their frame offsets inside it.
    OpenRow,
    Close,
    Text {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
        text: String,
        /// Rich runs (D014 / WP9, docs/FORMAT.md §Runs): `Some` = the text
        /// node's content shape is runs; `None` = the plain `text` above.
        runs: Option<Vec<rpt_core::TextRun>>,
    },
    /// Image leaf (D014 / WP9, docs/FORMAT.md §Images): the resolved data
    /// URI of the referenced asset, `None` = a placement without data (the
    /// exporter emits the honest placeholder).
    Image {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
        asset: Option<String>,
    },
    /// Table leaf (D014 / WP9, docs/FORMAT.md §Tables): the resolved grid;
    /// `render_positioned` builds the `<table>` with the exporter's Syntax
    /// (cell fields/expressions speak the target's syntax). `alias` is the
    /// innermost loop alias active at the table.
    Table {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
        table: crate::resolve::ResolvedTable,
        alias: Option<String>,
    },
    Field {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
        /// Binding path (`None` = unbound: honest placeholder).
        path: Option<String>,
        /// Lowered script source (`Some` = the data source is a Rhai script:
        /// the exporter emits the engine call — D014 / WP5).
        expr: Option<String>,
        /// Innermost loop alias active at this leaf, if any.
        alias: Option<String>,
        /// `Some(id)` when the node displays a `totals[]` entry: the exporter
        /// emits the engine call instead of a data expression (WP4).
        total: Option<String>,
        /// WP6: the node declares a display format — the exporter emits the
        /// format engine call instead of the plain binding (docs/FORMAT.md
        /// §Formatting).
        formatted: bool,
    },
    /// Boolean leaf (D014 / WP10, docs/FORMAT.md §Checkbox): the exporter
    /// emits the native `<input type="checkbox">` with the target's
    /// truthiness conditional over the value binding.
    Checkbox {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
        /// Binding path (`None` = unbound: honest placeholder).
        path: Option<String>,
        /// Lowered script source (`Some` = the data source is a Rhai script:
        /// the exporter emits the engine call — D014 / WP5).
        expr: Option<String>,
        /// Innermost loop alias active at this leaf, if any.
        alias: Option<String>,
    },
    /// Symbol leaf (D014 / WP10, docs/FORMAT.md §Barcode): the exporter emits
    /// the positioned wrapper box; the engine call inside resolves the
    /// node's value and symbology to the SVG — the template never encodes.
    Barcode {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
        /// Binding path (`None` = unbound: honest placeholder).
        path: Option<String>,
        /// Lowered script source (`Some` = the data source is a Rhai script:
        /// the exporter emits the engine call — D014 / WP5).
        expr: Option<String>,
        /// Innermost loop alias active at this leaf, if any.
        alias: Option<String>,
    },
    /// Pivot leaf (D014 / WP10, docs/FORMAT.md §Crosstab): the exporter emits
    /// the positioned wrapper box; the engine call inside resolves the node's
    /// def against the host data to the rendered table — the template never
    /// aggregates. No binding: the def paths are the data source.
    Crosstab {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
    },
    /// Chart leaf (D014 / WP10, docs/FORMAT.md §Chart): the exporter emits
    /// the positioned wrapper box; the engine call inside resolves the node's
    /// def against the host data to the rendered SVG — the template never
    /// aggregates. No binding: the def paths are the data source.
    Chart {
        id: String,
        box_: BoxMm,
        hints: Option<NodeStyle>,
    },
}

/// Display-node index (D014 / WP4): node id → the `totals[]` id it renders.
/// Shared by the positioned walker and the four exporters' flow paths so a
/// total display node never emits a data expression.
pub fn total_by_node(ir: &ProjectIr) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for total in &ir.totals {
        for node in &total.node_ids {
            out.entry(node.to_string())
                .or_insert_with(|| total.id.clone());
        }
    }
    out
}

fn page_size_mm(page_setup: &rpt_core::PageSetup) -> (f64, f64) {
    match &page_setup.size {
        PageSize::Preset(preset) => match preset {
            PresetSize::A4 => (210.0, 297.0),
            PresetSize::A5 => (148.0, 210.0),
            PresetSize::Letter => (215.9, 279.4),
            PresetSize::Legal => (215.9, 355.6),
        },
        PageSize::Custom(custom) => (custom.width.as_f64(), custom.height.as_f64()),
    }
}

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

fn extent(frame: &Frame) -> f64 {
    frame.y.as_f64() + frame.height.as_f64()
}

fn children_of(node: &ResolvedNode) -> &[ResolvedNode] {
    match node {
        ResolvedNode::Section { children, .. }
        | ResolvedNode::Repeat { children, .. }
        | ResolvedNode::Conditional { children, .. } => children,
        _ => &[],
    }
}

/// Static placement walk: the first-page layout of a positioned document.
pub fn walk(document: &ExportDocument) -> Vec<Ev> {
    let totals = &document.totals_by_node;
    let children = root_children(&document.root);
    let mut header_src: Vec<ResolvedNode> = Vec::new();
    let mut footer_src: Vec<ResolvedNode> = Vec::new();
    let mut body_src: Vec<ResolvedNode> = Vec::new();
    for node in children {
        let role = match &node {
            ResolvedNode::Section { role, .. } => *role,
            _ => None,
        };
        match role {
            Some(SectionRole::PageHeader) => header_src.push(node),
            Some(SectionRole::PageFooter) => footer_src.push(node),
            None => body_src.push(node),
        }
    }

    let (_, page_h) = page_size_mm(&document.page_setup);
    let m = &document.page_setup.margins;
    let content_h = (page_h - m.top.as_f64() - m.bottom.as_f64()).max(1.0);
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
        (content_h - lowest_footer_y).max(0.0)
    } else {
        0.0
    };
    let body_top = header_extent;
    let _ = footer_extent; // stamps keep their frame position in exports

    let mut evs: Vec<Ev> = Vec::new();
    // Image `src` values (data URIs when the bytes are available), resolved
    // once and embedded in the Ev::Image events.
    let assets = &document.assets;
    // Stamps: emitted once at their frame position (static exports do not
    // paginate; the runtime is the positioned paginator).
    for node in header_src.iter().chain(footer_src.iter()) {
        if let Some(frame) = frame_of(node) {
            emit_node(
                node,
                BoxMm::from_frame(frame, frame.x.as_f64(), frame.y.as_f64()),
                &mut evs,
                None,
                totals,
                assets,
            );
        }
    }
    // Body stack: same placement rule as the runtime paginator (no breaks).
    let mut cursor = 0.0_f64;
    for node in &body_src {
        let (fx, fy, fh) = frame_of(node)
            .map(|f| (f.x.as_f64(), f.y.as_f64(), f.height.as_f64()))
            .unwrap_or((0.0, 0.0, 0.0));
        let y = body_top + cursor + fy;
        emit_node(
            node,
            BoxMm {
                x: fx,
                y,
                width: frame_of(node).map(|f| f.width.as_f64()).unwrap_or(0.0),
                height: fh,
            },
            &mut evs,
            None,
            totals,
            assets,
        );
        cursor += fy + fh;
    }
    evs
}

/// Emit one node at its placement box; `alias` is the innermost active loop
/// alias (row children and their conditions carry it). `assets` maps asset
/// ids to data URIs for image leaves (WP9).
#[allow(clippy::too_many_arguments)]
fn emit_node(
    node: &ResolvedNode,
    box_: BoxMm,
    evs: &mut Vec<Ev>,
    alias: Option<&str>,
    totals: &HashMap<String, String>,
    assets: &HashMap<String, String>,
) {
    let id = match node {
        ResolvedNode::Section { id, .. }
        | ResolvedNode::Repeat { id, .. }
        | ResolvedNode::Conditional { id, .. }
        | ResolvedNode::Text { id, .. }
        | ResolvedNode::Field { id, .. }
        | ResolvedNode::Image { id, .. }
        | ResolvedNode::Table { id, .. }
        | ResolvedNode::Checkbox { id, .. }
        | ResolvedNode::Barcode { id, .. }
        | ResolvedNode::Crosstab { id, .. }
        | ResolvedNode::Chart { id, .. } => id.clone(),
    };
    let hints = match node {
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
        | ResolvedNode::Chart { style_hints, .. } => style_hints.clone(),
    };
    // Visibility guard (D014 / WP7, docs/FORMAT.md §Visibility): the lowered
    // script wraps the node's events (OpenVisibility … Close); an unresolved
    // guard emits only the honest comment — the node is not emitted at all
    // (it stays hidden, matching the runtime).
    let guard = node_visibility(node).map(|v| v.expr.as_ref().map(|e| e.source.clone()));
    if let Some(guard) = &guard {
        evs.push(Ev::OpenVisibility {
            id: id.clone(),
            expr: guard.clone(),
        });
        if guard.is_none() {
            return;
        }
    }
    match node {
        ResolvedNode::Section { .. } => {
            evs.push(Ev::OpenSection { id, box_, hints });
            emit_children(node, evs, alias, totals, assets);
            evs.push(Ev::Close);
        }
        ResolvedNode::Conditional { condition, .. } => {
            evs.push(Ev::OpenConditional {
                id,
                box_,
                hints,
                condition: condition.clone(),
                alias: alias.map(str::to_string),
            });
            emit_children(node, evs, alias, totals, assets);
            evs.push(Ev::Close);
        }
        ResolvedNode::Repeat {
            collection_path,
            alias: loop_alias,
            groups,
            filter,
            ..
        } => {
            let stride = box_.height;
            evs.push(Ev::OpenRepeat {
                id: id.clone(),
                box_: BoxMm {
                    height: 0.0, // anchors grow with the rows
                    ..box_
                },
                hints,
                collection: collection_path.clone(),
                alias: loop_alias.clone(),
                stride,
                enclosing: alias.map(str::to_string),
            });
            let row_alias = if loop_alias.is_empty() {
                "item"
            } else {
                loop_alias.as_str()
            };
            // Group bands (D014 / WP8, docs/FORMAT.md §Groups): headers in
            // nesting order before the row template, footers innermost-first
            // after it — each wrapped in the target's group-start/end
            // construct (the host computes the per-row booleans; the key
            // expression never appears in the template). The band box anchors
            // at its frame position relative to the repeat box.
            for group in groups {
                if let Some(header) = &group.header {
                    evs.push(Ev::OpenGroupBand {
                        group_id: group.id.clone(),
                        kind: GroupBandKind::Header,
                    });
                    emit_node(
                        header,
                        band_box(header),
                        evs,
                        Some(row_alias),
                        totals,
                        assets,
                    );
                    evs.push(Ev::Close);
                }
            }
            // Row filter (D014 / WP11, docs/FORMAT.md §Filters): the lowered
            // record selection wraps the row template in the target's
            // if-construct over an engine call — the host drops the
            // non-truthy rows; the source formula never appears in the
            // template. Group bands stay outside the filter: the record
            // selection happens before grouping.
            if let Some(expr) = &filter {
                evs.push(Ev::OpenFilter {
                    id: id.clone(),
                    expr: expr.clone(),
                });
            }
            // One row template; children are row-relative (row box = the
            // repeat's frame box; the row div is position: relative).
            evs.push(Ev::OpenRow);
            for child in children_of(node) {
                let child_box = frame_of(child)
                    .map(|f| BoxMm::from_frame(f, f.x.as_f64(), f.y.as_f64()))
                    .unwrap_or(BoxMm {
                        x: 0.0,
                        y: 0.0,
                        width: 0.0,
                        height: 0.0,
                    });
                emit_node(child, child_box, evs, Some(row_alias), totals, assets);
            }
            evs.push(Ev::Close); // row
            if filter.is_some() {
                evs.push(Ev::Close); // row filter
            }
            for group in groups.iter().rev() {
                if let Some(footer) = &group.footer {
                    evs.push(Ev::OpenGroupBand {
                        group_id: group.id.clone(),
                        kind: GroupBandKind::Footer,
                    });
                    emit_node(
                        footer,
                        band_box(footer),
                        evs,
                        Some(row_alias),
                        totals,
                        assets,
                    );
                    evs.push(Ev::Close);
                }
            }
            evs.push(Ev::Close); // repeat anchor
        }
        ResolvedNode::Text { text, runs, .. } => {
            evs.push(Ev::Text {
                id,
                box_,
                hints,
                text: text.clone(),
                runs: runs.clone(),
            });
        }
        ResolvedNode::Image { asset_id, .. } => {
            evs.push(Ev::Image {
                id,
                box_,
                hints,
                asset: asset_id.as_deref().and_then(|a| assets.get(a).cloned()),
            });
        }
        ResolvedNode::Table { table, .. } => {
            evs.push(Ev::Table {
                id,
                box_,
                hints,
                table: table.clone(),
                alias: alias.map(str::to_string),
            });
        }
        ResolvedNode::Field {
            path, expr, format, ..
        } => {
            let total = totals.get(&id).cloned();
            evs.push(Ev::Field {
                id,
                box_,
                hints,
                path: path.clone(),
                expr: expr.clone(),
                alias: alias.map(str::to_string),
                total,
                formatted: format.is_some(),
            });
        }
        ResolvedNode::Checkbox { path, expr, .. } => {
            // D014 / WP10 (docs/FORMAT.md §Checkbox): the native input with
            // the target's truthiness conditional over the value binding.
            evs.push(Ev::Checkbox {
                id,
                box_,
                hints,
                path: path.clone(),
                expr: expr.clone(),
                alias: alias.map(str::to_string),
            });
        }
        ResolvedNode::Barcode { path, expr, .. } => {
            // D014 / WP10 (docs/FORMAT.md §Barcode): the wrapper box carries
            // the geometry; the engine call resolves the node's value and
            // symbology to the SVG (the template never encodes).
            evs.push(Ev::Barcode {
                id,
                box_,
                hints,
                path: path.clone(),
                expr: expr.clone(),
                alias: alias.map(str::to_string),
            });
        }
        ResolvedNode::Crosstab { .. } => {
            // D014 / WP10 (docs/FORMAT.md §Crosstab): the wrapper box carries
            // the geometry; the engine call resolves the node's def against
            // the host data to the rendered table (the template never
            // aggregates).
            evs.push(Ev::Crosstab { id, box_, hints });
        }
        ResolvedNode::Chart { .. } => {
            // D014 / WP10 (docs/FORMAT.md §Chart): the wrapper box carries
            // the geometry; the engine call resolves the node's def against
            // the host data to the rendered SVG (the template never
            // aggregates).
            evs.push(Ev::Chart { id, box_, hints });
        }
    }
    // Close the visibility wrapper opened above (unresolved guards returned
    // early — the comment replaced the node).
    if let Some(Some(_)) = &guard {
        evs.push(Ev::Close);
    }
}

/// Children of a static container: their frames are relative to the container
/// content box (docs/FORMAT.md §Positioned layout), so the emitted box carries
/// the frame offsets only — the container div is the CSS containing block.
fn emit_children(
    node: &ResolvedNode,
    evs: &mut Vec<Ev>,
    alias: Option<&str>,
    totals: &HashMap<String, String>,
    assets: &HashMap<String, String>,
) {
    for child in children_of(node) {
        let child_box = frame_of(child)
            .map(|f| BoxMm::from_frame(f, f.x.as_f64(), f.y.as_f64()))
            .unwrap_or(BoxMm {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            });
        emit_node(child, child_box, evs, alias, totals, assets);
    }
}

/// The band box of a group band: its frame position relative to the repeat
/// box (the band's own frame origin — the export keeps the source geometry).
fn band_box(band: &ResolvedNode) -> BoxMm {
    match frame_of(band) {
        Some(f) => BoxMm::from_frame(f, f.x.as_f64(), f.y.as_f64()),
        None => BoxMm {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        },
    }
}

/// Per-exporter template syntax hooks. The repeat/conditional hooks receive
/// the ready `<div …>` open tag so attribute-carrying targets (Vue `v-for`,
/// Razor blocks) compose without re-deriving classes/styles.
pub struct Syntax {
    /// Lines opening one repeat loop (the div tag included, in order) plus the
    /// matching close line.
    pub open_repeat:
        fn(enclosing: Option<&str>, collection: &str, alias: &str, div: &str) -> Vec<String>,
    pub close_repeat: fn() -> String,
    /// `(open lines, close line)`; `None` → unbound/unsupported condition (the
    /// caller renders the honest placeholder instead).
    pub open_condition:
        fn(condition: &Condition, alias: Option<&str>, div: &str) -> Option<(Vec<String>, String)>,
    /// Visibility guard wrapper (D014 / WP7, docs/FORMAT.md §Visibility):
    /// `(open lines, close line)` — the shared walker wraps the guarded node's
    /// events between them. The engine call references the node id; the guard
    /// script itself never appears in the template.
    pub open_visibility: fn(node_id: &str, expr: &str) -> (Vec<String>, String),
    /// Group band wrapper (D014 / WP8, docs/FORMAT.md §Groups):
    /// `(open lines, close line)` around the band's events — the target's
    /// group-start/end test referencing the group id (the host computes the
    /// per-row booleans with the same break rules the runtime paginator
    /// applies); the key expression never appears in the template.
    pub open_group_band: fn(group_id: &str, kind: GroupBandKind) -> (Vec<String>, String),
    /// Row filter wrapper (D014 / WP11, docs/FORMAT.md §Filters):
    /// `(open lines, close line)` around the repeat's row events — the
    /// target's if-construct over the engine call by repeat id (truthy keeps
    /// the row); the source record selection never appears in the template.
    pub open_filter: fn(node_id: &str) -> (Vec<String>, String),
    /// The leaf template expression for a bound field (`None` → placeholder).
    pub field: fn(path: &str, alias: Option<&str>) -> Option<String>,
    /// The engine call for a script binding (`bindings[].expr`, D014 WP5): the
    /// target references the engine-computed value by node id — never the
    /// source formula string.
    pub expr: fn(node_id: &str) -> String,
    /// The engine call for a `totals[]` display node (D014 WP4): the target
    /// references the engine-computed value by total id.
    pub total: fn(total_id: &str) -> String,
    /// The engine call for a formatted field (WP6, docs/FORMAT.md §Formatting):
    /// the target references the engine-formatted value by node id — never the
    /// plain binding or an in-template re-implementation of the pattern.
    pub format_field: fn(node_id: &str) -> String,
    /// Leaf literal text already output-ready (Razor needs `@@` escaping).
    pub text: fn(text: &str) -> String,
    /// The native checkbox `checked` slot (D014 / WP10, docs/FORMAT.md
    /// §Checkbox): the target's truthiness conditional over the value binding
    /// (leading space included). An empty string = unbound — the caller emits
    /// the honest placeholder comment next to the unchecked input.
    pub checkbox:
        fn(node_id: &str, path: Option<&str>, expr: Option<&str>, alias: Option<&str>) -> String,
    /// The engine call for a barcode leaf (D014 / WP10, docs/FORMAT.md
    /// §Barcode): the host resolves the node's value and symbology to the
    /// SVG markup by node id — the template never encodes, never re-derives
    /// the module matrix.
    pub barcode: fn(node_id: &str) -> String,
    /// The engine call for a crosstab leaf (D014 / WP10, docs/FORMAT.md
    /// §Crosstab): the host resolves the node's def against the data to the
    /// rendered table markup by node id — the template never aggregates,
    /// never re-derives the matrix.
    pub crosstab: fn(node_id: &str) -> String,
    /// The engine call for a chart leaf (D014 / WP10, docs/FORMAT.md
    /// §Chart): the host resolves the node's def against the data to the
    /// rendered SVG markup by node id — the template never aggregates, never
    /// re-derives the geometry.
    pub chart: fn(node_id: &str) -> String,
}

/// Renders the positioned events to an HTML body with the shared conventions
/// (rs-* classes, absolute mm boxes). Exporters embed it in their document
/// shell unchanged.
pub fn render_positioned(document: &ExportDocument, syntax: &Syntax) -> String {
    let events = walk(document);
    let mut out: Vec<String> = Vec::new();
    // Open-wrapper stack: (kind, stride, extra close line) with kind
    // 0 = section/row, 1 = conditional, 2 = repeat (stride = row height),
    // 3 = visibility guard (no div of its own — the guard wraps in the
    // target's if-construct), 4 = group band (no div of its own — the
    // target's group-start/end construct wraps the band's events), 5 = row
    // filter (no div of its own — the target's if-construct over the engine
    // call wraps the row events).
    let mut wrappers: Vec<(u8, f64, String)> = Vec::new();
    for ev in events {
        match ev {
            Ev::OpenGroupBand { group_id, kind } => {
                let (open, close) = (syntax.open_group_band)(&group_id, kind);
                out.extend(open);
                wrappers.push((4, 0.0, close));
            }
            Ev::OpenFilter { id, expr: _ } => {
                // The filter wraps the row events in the target's if-construct
                // over the engine call by repeat id (WP11, docs/FORMAT.md
                // §Filters); the script never appears in the template.
                let (open, close) = (syntax.open_filter)(&id);
                out.extend(open);
                wrappers.push((5, 0.0, close));
            }
            Ev::OpenVisibility { id, expr } => match expr {
                Some(expr) => {
                    let (open, close) = (syntax.open_visibility)(&id, &expr);
                    out.extend(open);
                    wrappers.push((3, 0.0, close));
                }
                None => {
                    // Unresolved guard (`expr: null`): the node stays hidden
                    // behind the honest comment — nothing else is emitted.
                    out.push(format!(
                        "<!-- rpt-studio: visibility \"{id}\" could not be lowered to Rhai; the object stays hidden -->"
                    ));
                }
            },
            Ev::OpenSection { id, box_, hints } => {
                out.push(format!(
                    "<div class=\"rs-abs rs-section\" data-node-id=\"{}\"{}>",
                    html_escape(&id),
                    style_tag(box_, &hints, true)
                ));
                wrappers.push((0, 0.0, String::new()));
            }
            Ev::OpenConditional {
                id,
                box_,
                hints,
                condition,
                alias,
            } => {
                let cond_div = format!(
                    "<div class=\"rs-abs rs-conditional\" data-node-id=\"{}\"{}>",
                    html_escape(&id),
                    style_tag(box_, &hints, true)
                );
                let extra_close = match &condition {
                    Some(c) => match (syntax.open_condition)(c, alias.as_deref(), &cond_div) {
                        Some((lines, close)) => {
                            out.extend(lines);
                            close
                        }
                        None => {
                            // Unsupported operator: children once + honest comment.
                            out.push(format!(
                                "<!-- rpt-studio: condition \"{id}\" uses an operator this exporter does not support; rendering children once -->"
                            ));
                            out.push(cond_div);
                            String::new()
                        }
                    },
                    None => {
                        out.push(format!(
                            "<!-- rpt-studio: condition \"{id}\" is unbound (no conditions entry); rendering children once -->"
                        ));
                        out.push(cond_div);
                        String::new()
                    }
                };
                wrappers.push((1, 0.0, extra_close));
            }
            Ev::OpenRepeat {
                id,
                box_,
                hints,
                collection,
                alias,
                stride,
                enclosing,
            } => {
                let alias = if alias.is_empty() { "item" } else { &alias };
                let div = format!(
                    "<div class=\"rs-abs rs-repeat\" data-node-id=\"{}\"{}>",
                    html_escape(&id),
                    style_tag(box_, &hints, false)
                );
                if collection.is_empty() {
                    out.push(format!(
                        "<!-- rpt-studio: repeat \"{id}\" has no collectionPath; rendering children once -->"
                    ));
                    out.push(div);
                    wrappers.push((0, 0.0, String::new()));
                } else {
                    let lines =
                        (syntax.open_repeat)(enclosing.as_deref(), &collection, alias, &div);
                    out.extend(lines);
                    wrappers.push((2, stride, (syntax.close_repeat)()));
                }
            }
            Ev::OpenRow => {
                // The row height is the innermost repeat's stride.
                let stride = wrappers
                    .iter()
                    .rev()
                    .find(|(kind, _, _)| *kind == 2)
                    .map(|(_, stride, _)| *stride)
                    .unwrap_or(0.0);
                out.push(format!(
                    "<div class=\"rs-row\" style=\"position:relative;height:{}mm;\">",
                    mm_num(stride)
                ));
                wrappers.push((0, 0.0, String::new()));
            }
            Ev::Close => {
                if let Some((kind, _, extra)) = wrappers.pop() {
                    // A visibility guard, group band or row filter opens no
                    // box of its own: its Close emits only the target's
                    // construct-close.
                    if kind != 3 && kind != 4 && kind != 5 {
                        out.push("</div>".to_string());
                    }
                    if !extra.is_empty() {
                        out.push(extra);
                    }
                }
            }
            Ev::Text {
                id,
                box_,
                hints,
                text,
                runs,
            } => {
                let body = match &runs {
                    // Rich runs (D014 / WP9, docs/FORMAT.md §Runs): the shared
                    // generator (spans + `<br>` for the `"\n"` runs).
                    Some(runs) => crate::css::runs_to_html(runs),
                    None => html_escape(&text),
                };
                out.push(format!(
                    "<p class=\"rs-abs rs-text\" data-node-id=\"{}\"{}>{}</p>",
                    html_escape(&id),
                    style_tag(box_, &hints, false),
                    body
                ));
            }
            Ev::Image {
                id,
                box_,
                hints,
                asset,
            } => {
                // D014 / WP9 (docs/FORMAT.md §Images): the data URI is already
                // resolved by the walker; a placement without data emits the
                // honest comment and an empty box.
                let style = style_tag(box_, &hints, true);
                out.push(match asset {
                    Some(uri) => format!(
                        "<img class=\"rs-abs rs-image\" data-node-id=\"{}\" src=\"{}\"{}>",
                        html_escape(&id),
                        html_escape(&uri),
                        style
                    ),
                    None => format!(
                        "<!-- rpt-studio: image \"{id}\" carries no asset data; the box renders empty -->\n<img class=\"rs-abs rs-image\" data-node-id=\"{}\"{}>",
                        html_escape(&id),
                        style
                    ),
                });
            }
            Ev::Table {
                id,
                box_,
                hints,
                table,
                alias,
            } => {
                // D014 / WP9 (docs/FORMAT.md §Tables): the grid renders through
                // the shared builder; cell fields/expressions speak the
                // target's syntax via the Syntax hooks.
                let mut emit = PositionedCellEmit {
                    syntax,
                    alias: alias.as_deref(),
                    assets: &document.assets,
                    totals: &document.totals_by_node,
                };
                let style = style_tag(box_, &hints, true);
                out.push(crate::tables::table_html(&id, &table, &mut emit, &style));
            }
            Ev::Field {
                id,
                box_,
                hints,
                path,
                expr,
                alias,
                total,
                formatted,
            } => {
                let tag = format!(
                    "<span class=\"rs-abs rs-field\" data-node-id=\"{}\"{}>",
                    html_escape(&id),
                    style_tag(box_, &hints, true)
                );
                if let Some(total_id) = &total {
                    // Engine call, never a re-implementation and never the
                    // source string (docs/FORMAT.md §Totals, D014 WP4).
                    out.push(format!("{tag}{}</span>", (syntax.total)(total_id)));
                    continue;
                }
                if expr.is_some() {
                    // Engine call (docs/FORMAT.md §Expressions, D014 WP5): the
                    // host computes the script value by node id.
                    out.push(format!("{tag}{}</span>", (syntax.expr)(&id)));
                    continue;
                }
                if formatted && path.is_some() {
                    // Engine call (docs/FORMAT.md §Formatting, WP6): the host
                    // formats the value by node id.
                    out.push(format!("{tag}{}</span>", (syntax.format_field)(&id)));
                    continue;
                }
                match &path {
                    Some(path) => match (syntax.field)(path, alias.as_deref()) {
                        Some(expr) => out.push(format!("{tag}{expr}</span>")),
                        None => out.push(format!(
                            "{tag}</span><!-- rpt-studio: field \"{id}\" path could not be mapped -->"
                        )),
                    },
                    None => out.push(format!(
                        "<!-- rpt-studio: field \"{id}\" is not bound to a data field -->{tag}</span>"
                    )),
                }
            }
            Ev::Checkbox {
                id,
                box_,
                hints,
                path,
                expr,
                alias,
            } => {
                // D014 / WP10 (docs/FORMAT.md §Checkbox): the native input with
                // the target's truthiness conditional over the value binding —
                // unbound emits the honest comment + unchecked box.
                let slot =
                    (syntax.checkbox)(&id, path.as_deref(), expr.as_deref(), alias.as_deref());
                let slot = if slot.is_empty() {
                    out.push(format!(
                        "<!-- rpt-studio: checkbox \"{id}\" is not bound to a data field -->"
                    ));
                    String::new()
                } else {
                    slot
                };
                out.push(crate::checkbox::checkbox_html(
                    &id,
                    &style_decls(box_, &hints, true),
                    &slot,
                ));
            }
            Ev::Barcode {
                id,
                box_,
                hints,
                path,
                expr,
                alias: _,
            } => {
                // D014 / WP10 (docs/FORMAT.md §Barcode): the wrapper box
                // carries the geometry; the engine call inside resolves the
                // node's value and symbology to the SVG. Unbound emits the
                // honest comment + empty box.
                let style = style_tag(box_, &hints, true);
                if path.is_none() && expr.is_none() {
                    out.push(format!(
                        "<!-- rpt-studio: barcode \"{id}\" is not bound to a data field -->\n<div class=\"rs-abs rs-barcode\" data-node-id=\"{id}\"{style}></div>"
                    ));
                } else {
                    out.push(format!(
                        "<div class=\"rs-abs rs-barcode\" data-node-id=\"{id}\"{style}>{}</div>",
                        (syntax.barcode)(&id)
                    ));
                }
            }
            Ev::Crosstab { id, box_, hints } => {
                // D014 / WP10 (docs/FORMAT.md §Crosstab): the wrapper box
                // carries the geometry; the engine call inside resolves the
                // node's def against the host data to the rendered table.
                let style = style_tag(box_, &hints, true);
                out.push(format!(
                    "<div class=\"rs-abs rs-crosstab\" data-node-id=\"{id}\"{style}>{}</div>",
                    (syntax.crosstab)(&id)
                ));
            }
            Ev::Chart { id, box_, hints } => {
                // D014 / WP10 (docs/FORMAT.md §Chart): the wrapper box
                // carries the geometry; the engine call inside resolves the
                // node's def against the host data to the rendered SVG.
                let style = style_tag(box_, &hints, true);
                out.push(format!(
                    "<div class=\"rs-abs rs-chart\" data-node-id=\"{id}\"{style}>{}</div>",
                    (syntax.chart)(&id)
                ));
            }
        }
    }
    out.join("\n")
}

/// The cell emitter for positioned tables (D014 / WP9, docs/FORMAT.md
/// §Tables): cell leaves speak the target's Syntax (field/expr/format/total)
/// with the loop alias active at the table; a container child inside a cell
/// renders the honest comment (cells carry leaf content — the runtime's
/// positioned backend evaluates leaves the same way).
struct PositionedCellEmit<'s> {
    syntax: &'s Syntax,
    alias: Option<&'s str>,
    assets: &'s HashMap<String, String>,
    totals: &'s HashMap<String, String>,
}

impl CellEmit for PositionedCellEmit<'_> {
    fn cell_guard(&mut self, node: &ResolvedNode) -> (String, String) {
        match node_visibility(node) {
            // The Syntax hook returns `(open lines, close line)` for a lowered
            // guard; the unresolved case never reaches here (cell_html emits
            // the hidden comment instead).
            Some(v) if v.expr.is_some() => {
                let expr = v
                    .expr
                    .as_ref()
                    .map(|e| e.source.clone())
                    .unwrap_or_default();
                let (open, close) = (self.syntax.open_visibility)(node_id(node), &expr);
                (open.join("\n"), close)
            }
            _ => (String::new(), String::new()),
        }
    }

    fn cell_child(&mut self, node: &ResolvedNode, out: &mut Vec<String>) {
        match node {
            ResolvedNode::Text { text, runs, .. } => match runs {
                Some(runs) => out.push(crate::css::runs_to_html(runs)),
                None => out.push((self.syntax.text)(text)),
            },
            ResolvedNode::Field {
                id,
                path,
                expr,
                format,
                ..
            } => {
                if let Some(total_id) = self.totals.get(id.as_str()) {
                    out.push((self.syntax.total)(total_id));
                } else if expr.is_some() {
                    out.push((self.syntax.expr)(id));
                } else if format.is_some() && path.is_some() {
                    out.push((self.syntax.format_field)(id));
                } else {
                    match path {
                        Some(path) => match (self.syntax.field)(path, self.alias) {
                            Some(value) => out.push(value),
                            None => out.push(format!(
                                "<!-- rpt-studio: field \"{id}\" path could not be mapped -->"
                            )),
                        },
                        None => out.push(format!(
                            "<!-- rpt-studio: field \"{id}\" is not bound to a data field -->"
                        )),
                    }
                }
            }
            ResolvedNode::Image { id, asset_id, .. } => {
                let uri = asset_id.as_deref().and_then(|a| self.assets.get(a));
                out.push(crate::tables::image_html(id, uri.map(String::as_str), ""));
            }
            ResolvedNode::Table { id, table, .. } => {
                out.push(crate::tables::table_html(id, table, self, ""));
            }
            ResolvedNode::Checkbox { id, path, expr, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Checkbox): the native input in
                // cells too — same Syntax hook, no cell style.
                let slot = (self.syntax.checkbox)(id, path.as_deref(), expr.as_deref(), self.alias);
                let slot = if slot.is_empty() {
                    out.push(format!(
                        "<!-- rpt-studio: checkbox \"{id}\" is not bound to a data field -->"
                    ));
                    String::new()
                } else {
                    slot
                };
                out.push(crate::checkbox::checkbox_html(id, "", &slot));
            }
            ResolvedNode::Barcode { id, path, expr, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Barcode): the engine call in
                // cells too — the host resolves the value and symbology to
                // the SVG sized to the node's frame; unbound emits the honest
                // comment.
                if path.is_none() && expr.is_none() {
                    out.push(format!(
                        "<!-- rpt-studio: barcode \"{id}\" is not bound to a data field -->"
                    ));
                } else {
                    out.push((self.syntax.barcode)(id));
                }
            }
            ResolvedNode::Crosstab { id, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Crosstab): the engine call in
                // cells too — the host resolves the def against the data to
                // the rendered table.
                out.push((self.syntax.crosstab)(id));
            }
            ResolvedNode::Chart { id, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Chart): the engine call in
                // cells too — the host resolves the def against the data to
                // the rendered SVG.
                out.push((self.syntax.chart)(id));
            }
            ResolvedNode::Section { .. }
            | ResolvedNode::Repeat { .. }
            | ResolvedNode::Conditional { .. } => {
                out.push(format!(
                    "<!-- rpt-studio: a {} inside a table cell renders once, flat (cells carry leaf content) -->",
                    match node {
                        ResolvedNode::Section { .. } => "section",
                        ResolvedNode::Repeat { .. } => "repeat",
                        _ => "conditional",
                    }
                ));
            }
        }
    }
}

fn style_tag(box_: BoxMm, hints: &Option<NodeStyle>, with_height: bool) -> String {
    let css = style_decls(box_, hints, with_height);
    if css.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", html_escape(&css))
    }
}

/// The style declarations of a positioned box (no `style="…"` wrapper) — the
/// shared checkbox input composes them through `checkbox_html` (D014 / WP10).
fn style_decls(box_: BoxMm, hints: &Option<NodeStyle>, with_height: bool) -> String {
    let mut css = format!(
        "left:{}mm;top:{}mm;width:{}mm;",
        mm_num(box_.x),
        mm_num(box_.y),
        mm_num(box_.width)
    );
    if with_height {
        css.push_str(&format!("height:{}mm;", mm_num(box_.height)));
    }
    if let Some(hints) = hints {
        let decls = crate::css::style_hints_to_css(Some(hints));
        if !decls.is_empty() {
            css.push_str(&decls);
            css.push(';');
        }
    }
    css
}

/// mm numbers with JS String() semantics (integral → no decimals).
pub fn mm_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn html_escape(text: &str) -> String {
    crate::css::escape_html(text)
}

/// CSS rules appended to the `@page` shell when a document is positioned:
/// absolute mm boxes against the page content box; repeat rows stack in flow
/// inside the (absolute) repeat anchor and are `position: relative` boxes so
/// row children resolve against the row.
pub const EXPORT_CSS: &str = "\n.rs-abs { position: absolute; box-sizing: border-box; margin: 0; }\n.rs-abs.rs-text { white-space: pre-wrap; overflow: hidden; }\n.rs-row { position: relative; }\n";
