//! The chart walk + geometry (D014 / WP10, docs/FORMAT.md §Chart): the
//! closed def aggregates over the row source into points at render time; one
//! shape set feeds the HTML SVG and the PDF vector ops, so both surfaces draw
//! the same pinned geometry (the correspondence is pinned in the goldens).

use rpt_core::{ChartDef, ChartKind, ProjectIr};
use serde_json::Value;

use crate::afm;
use crate::crosstab::{crosstab_path, def_row_source};
use crate::pdf::{self, Op, Rgb};
use crate::render::{Diagnostic, codes, value_to_string};
use crate::totals::Bucket;

/// The pinned series palette (docs/FORMAT.md §Chart): the hex rides the SVG,
/// the RGB triple the PDF ops — the same colors on both surfaces.
const PALETTE: [(&str, Rgb); 4] = [
    ("#4472c4", Rgb(0x44, 0x72, 0xc4)),
    ("#ed7d31", Rgb(0xed, 0x7d, 0x31)),
    ("#a5a5a5", Rgb(0xa5, 0xa5, 0xa5)),
    ("#ffc000", Rgb(0xff, 0xc0, 0x00)),
];
const AXIS_COLOR: Rgb = Rgb(0x99, 0x99, 0x99);
const AXIS_COLOR_HEX: &str = "#999999";
const LABEL_COLOR: Rgb = Rgb(0x59, 0x59, 0x59);
const LABEL_COLOR_HEX: &str = "#595959";
/// Pinned flow height (mm): a flow chart carries no authored height.
pub const CHART_FLOW_HEIGHT_MM: f64 = 70.0;
/// The pinned label font size in mm (≈ 7 pt).
const LABEL_SIZE_MM: f64 = 2.5;
/// The pinned line-stroke width in mm.
const LINE_WIDTH_MM: f64 = 0.6;

/// The aggregated points (docs/FORMAT.md §Chart): categories keep first-seen
/// arrival order (the same convention the crosstab walk uses); a category a
/// series never observed stays `None` — the gap, never an invented
/// zero.
pub struct ChartPoints {
    pub kind: ChartKind,
    pub categories: Vec<String>,
    pub series: Vec<ChartSeriesPoints>,
}

pub struct ChartSeriesPoints {
    pub path: String,
    /// One value per category (aligned with `ChartPoints::categories`).
    pub values: Vec<Option<Value>>,
}

fn empty_points(kind: ChartKind) -> ChartPoints {
    ChartPoints {
        kind,
        categories: Vec::new(),
        series: Vec::new(),
    }
}

/// Aggregate the def over the row source (docs/FORMAT.md §Chart). The row
/// source is the repeat the category path names (alias head, then collection
/// head), else the primary repeat - the same rules a crosstab's row source
/// applies. A row source that is missing or not an array warns `chartFailed`
/// and yields the empty points; zero rows yield the empty points without a
/// warning (the gap is visible, nothing failed). An explicit empty chart
/// (`def.empty`, D018 / CE6) draws the bare axes: the source carried no
/// definition, so there is nothing to aggregate. The `chart.empty` warning
/// rides the reader/validation findings (it is a source fact, not a render
/// failure).
pub fn chart_points(
    ir: &ProjectIr,
    data: &Value,
    def: &ChartDef,
    node_id: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> ChartPoints {
    if def.empty {
        return empty_points(def.kind);
    }
    let head = def
        .category_path
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let Some(source) = def_row_source(ir, &head) else {
        diagnostics.push(
            Diagnostic::error(
                codes::CHART_FAILED,
                format!(
                    "chart \"{node_id}\" has no row source (no repeat matches its category path and the document has no primary repeat)"
                ),
            )
            .at_node(node_id),
        );
        return empty_points(def.kind);
    };
    let Some(rows) = crate::eval::collection_rows(data, &source.collection_path) else {
        diagnostics.push(
            Diagnostic::error(
                codes::CHART_FAILED,
                format!(
                    "chart \"{node_id}\" row source {:?} is missing or not an array in the data",
                    source.collection_path
                ),
            )
            .at_node(node_id),
        );
        return empty_points(def.kind);
    };
    // The repeat's row filter (D014 / WP11, docs/FORMAT.md §Filters): the row
    // source is the **selected** rows — a chart over a filtered repeat
    // aggregates the same rows the placement walks.
    let kept: Vec<usize> = match &source.filter {
        Some(script) => crate::exprs::apply_repeat_filter(
            data,
            &source.node_id,
            script,
            &source.alias,
            rows,
            diagnostics,
        ),
        None => (0..rows.len()).collect(),
    };

    let mut categories: Vec<Value> = Vec::new();
    // buckets[series][category]: the series loop observes every row, so the
    // per-series bucket vecs stay aligned with the category list (resized on
    // each new category).
    let mut buckets: Vec<Vec<Bucket>> = vec![Vec::new(); def.series.len()];
    for &index in &kept {
        let row = &rows[index];
        let category = crosstab_path(&def.category_path, &source, row, data)
            .cloned()
            .unwrap_or(Value::Null);
        let cat_index = match categories.iter().position(|k| *k == category) {
            Some(index) => index,
            None => {
                categories.push(category);
                categories.len() - 1
            }
        };
        for (si, series) in def.series.iter().enumerate() {
            if buckets[si].len() <= cat_index {
                buckets[si].resize(categories.len(), Bucket::default());
            }
            let value = crosstab_path(&series.path, &source, row, data);
            buckets[si][cat_index].observe(value);
        }
    }
    ChartPoints {
        kind: def.kind,
        categories: categories.iter().map(value_to_string).collect(),
        series: def
            .series
            .iter()
            .zip(buckets)
            .map(|(series, buckets)| ChartSeriesPoints {
                path: series.path.clone(),
                values: buckets
                    .iter()
                    .map(|bucket| {
                        (bucket.rows > 0)
                            .then(|| bucket.finalize(&series.agg))
                            .flatten()
                    })
                    .collect(),
            })
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// The pinned geometry (docs/FORMAT.md §Chart): one shape set, computed in mm
// with a top-left origin, feeds the HTML SVG and the PDF vector ops. Every
// margin, size and color is fixed — a source style request never widens it.
// ---------------------------------------------------------------------------

/// One bar: top-left box in mm plus the palette index.
struct BarShape {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    color: usize,
}

/// One polyline run: the points in mm plus the palette index.
struct LineShape {
    points: Vec<(f64, f64)>,
    color: usize,
}

/// One pie slice: center, radius, start angle and sweep (degrees, clockwise
/// from 12 o'clock) plus the palette index.
struct SliceShape {
    cx: f64,
    cy: f64,
    r: f64,
    start: f64,
    sweep: f64,
    color: usize,
}

/// One text label: the baseline point in mm and the SVG text anchor
/// (`start` | `middle` | `end` — the PDF emitter measures the text and
/// applies the same alignment).
struct LabelShape {
    x: f64,
    y: f64,
    text: String,
    anchor: &'static str,
}

/// One legend entry: the swatch top-left in mm, the palette index and the text.
struct LegendShape {
    x: f64,
    y: f64,
    color: usize,
    text: String,
}

/// The pinned chart geometry for one box (`width` × `height` mm, top-left
/// origin). Empty points render the bare axes (bar/line) or nothing (pie).
pub struct ChartShapes {
    pub width: f64,
    pub height: f64,
    bars: Vec<BarShape>,
    lines: Vec<LineShape>,
    slices: Vec<SliceShape>,
    axes: Vec<(f64, f64, f64, f64)>,
    labels: Vec<LabelShape>,
    legend: Vec<LegendShape>,
}

/// The numeric core of a value through the exact-Decimal parser (the same
/// rule a total applies); non-numeric values contribute nothing.
fn numeric_f64(value: &Value) -> Option<f64> {
    use rust_decimal::prelude::ToPrimitive;
    crate::totals::numeric(value).and_then(|d| d.to_f64())
}

/// Compute the pinned geometry of one chart over its box (mm).
pub fn chart_shapes(points: &ChartPoints, width: f64, height: f64) -> ChartShapes {
    let mut shapes = ChartShapes {
        width,
        height,
        bars: Vec::new(),
        lines: Vec::new(),
        slices: Vec::new(),
        axes: Vec::new(),
        labels: Vec::new(),
        legend: Vec::new(),
    };
    let legend_w = legend_column(points);
    if points.kind == ChartKind::Pie {
        // Pie: no axes; the disc centers in the area left of the legend. The
        // legend lists the categories (one entry per observed category).
        let left = 4.0;
        let avail_w = (width - left - legend_w - 2.0).max(1.0);
        let avail_h = (height - 8.0).max(1.0);
        let cx = left + avail_w / 2.0;
        let cy = 4.0 + avail_h / 2.0;
        let r = (avail_w.min(avail_h) / 2.0 - 1.0).max(0.0);
        let values = points.series.first().map(|s| &s.values);
        if let Some(values) = values {
            let total: f64 = values
                .iter()
                .filter_map(|v| v.as_ref().and_then(numeric_f64))
                .sum();
            if total > 0.0 && r > 0.0 {
                let mut start = 0.0_f64;
                for (ci, value) in values.iter().enumerate() {
                    let Some(value) = value.as_ref().and_then(numeric_f64) else {
                        continue;
                    };
                    let sweep = value / total * 360.0;
                    if sweep <= 0.0 {
                        continue;
                    }
                    shapes.slices.push(SliceShape {
                        cx,
                        cy,
                        r,
                        start,
                        sweep,
                        color: ci % PALETTE.len(),
                    });
                    start += sweep;
                }
                for (ci, category) in points.categories.iter().enumerate() {
                    shapes.legend.push(LegendShape {
                        x: width - legend_w,
                        y: 6.0 + ci as f64 * 6.0,
                        color: ci % PALETTE.len(),
                        text: category.clone(),
                    });
                }
            }
        }
        return shapes;
    }
    chart_shapes_bar_line(&mut shapes, points, legend_w, width, height);
    shapes
}

/// The bar/line geometry over the plot box (left 8mm for the y labels, bottom
/// 6mm for the category labels): the value scale over the observed values,
/// the bars / polyline runs, the axes and the labels.
fn chart_shapes_bar_line(
    shapes: &mut ChartShapes,
    points: &ChartPoints,
    legend_w: f64,
    width: f64,
    height: f64,
) {
    let left = 8.0;
    let right = 2.0 + legend_w;
    let top = 4.0;
    let bottom = 6.0;
    let plot_x = left;
    let plot_y = top;
    let plot_w = (width - left - right).max(1.0);
    let plot_bottom = (height - bottom).max(plot_y + 1.0);
    let plot_h = (plot_bottom - plot_y).max(1.0);
    let mut lo = 0.0_f64;
    let mut hi = 0.0_f64;
    for series in &points.series {
        for value in series.values.iter().flatten() {
            if let Some(v) = numeric_f64(value) {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    if hi <= lo {
        // A degenerate span (all zero / no values) still draws bare axes.
        hi = lo + 1.0;
    }
    let y_of = |v: f64| plot_bottom - (v - lo) / (hi - lo) * plot_h;
    let baseline = y_of(0.0);
    shapes
        .axes
        .push((plot_x, baseline, plot_x + plot_w, baseline));
    shapes.axes.push((plot_x, plot_y, plot_x, plot_bottom));
    shapes.labels.push(LabelShape {
        x: plot_x - 1.0,
        y: baseline + 1.0,
        text: value_label(lo),
        anchor: "end",
    });
    shapes.labels.push(LabelShape {
        x: plot_x - 1.0,
        y: y_of(hi) + 1.0,
        text: value_label(hi),
        anchor: "end",
    });
    if lo < 0.0 {
        shapes.labels.push(LabelShape {
            x: plot_x - 1.0,
            y: y_of(lo) + 1.0,
            text: value_label(lo),
            anchor: "end",
        });
    }
    let categories = points.categories.len();
    if categories == 0 {
        return;
    }
    let slot = plot_w / categories as f64;
    for (ci, category) in points.categories.iter().enumerate() {
        shapes.labels.push(LabelShape {
            x: plot_x + (ci as f64 + 0.5) * slot,
            y: plot_bottom + 4.5,
            text: truncate_label(category),
            anchor: "middle",
        });
    }
    let series_count = points.series.len();
    if series_count == 0 {
        return;
    }
    match points.kind {
        ChartKind::Bar => {
            let bar_w = slot / series_count as f64 * 0.8;
            for (si, series) in points.series.iter().enumerate() {
                for (ci, value) in series.values.iter().enumerate() {
                    let Some(v) = value.as_ref().and_then(numeric_f64) else {
                        continue;
                    };
                    let y_value = y_of(v);
                    shapes.bars.push(BarShape {
                        x: plot_x
                            + ci as f64 * slot
                            + si as f64 * bar_w
                            + (slot - series_count as f64 * bar_w) / 2.0,
                        y: y_value.min(baseline),
                        w: bar_w,
                        h: (baseline - y_value).abs().max(0.05),
                        color: si % PALETTE.len(),
                    });
                }
            }
        }
        ChartKind::Line => {
            for (si, series) in points.series.iter().enumerate() {
                // A category the series never observed breaks the polyline —
                // the gap, never an invented zero.
                let mut run: Vec<(f64, f64)> = Vec::new();
                for (ci, value) in series.values.iter().enumerate() {
                    if let Some(v) = value.as_ref().and_then(numeric_f64) {
                        run.push((plot_x + (ci as f64 + 0.5) * slot, y_of(v)));
                    } else if !run.is_empty() {
                        shapes.lines.push(LineShape {
                            points: std::mem::take(&mut run),
                            color: si % PALETTE.len(),
                        });
                    }
                }
                if !run.is_empty() {
                    shapes.lines.push(LineShape {
                        points: run,
                        color: si % PALETTE.len(),
                    });
                }
            }
        }
        ChartKind::Pie => unreachable!("pie handled above"),
    }
    if legend_w > 0.0 {
        for (si, series) in points.series.iter().enumerate() {
            shapes.legend.push(LegendShape {
                x: width - legend_w,
                y: 6.0 + si as f64 * 6.0,
                color: si % PALETTE.len(),
                text: truncate_label(&series.path),
            });
        }
    }
}

/// The y-axis label of a scale bound: the raw number as the shortest exact
/// decimal text (no invented precision).
fn value_label(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// Category/legend labels truncate at 12 characters (pinned; the full text
/// rides the data, the drawing stays readable).
fn truncate_label(text: &str) -> String {
    const MAX: usize = 12;
    if text.chars().count() <= MAX {
        return text.to_string();
    }
    let cut: String = text.chars().take(MAX - 1).collect();
    format!("{cut}…")
}

fn palette_hex(index: usize) -> &'static str {
    PALETTE[index % PALETTE.len()].0
}

fn palette_rgb(index: usize) -> Rgb {
    PALETTE[index % PALETTE.len()].1
}

/// Two-decimal number formatting for the SVG attributes (deterministic, no
/// locale — the same numbers the PDF ops carry).
fn num2(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    let mut s = format!("{rounded:.2}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".to_string();
    }
    s
}

/// One arc point: degrees clockwise from 12 o'clock.
fn slice_point(slice: &SliceShape, degrees: f64) -> (f64, f64) {
    let rad = degrees.to_radians();
    (
        slice.cx + slice.r * rad.sin(),
        slice.cy - slice.r * rad.cos(),
    )
}

/// The SVG arc path of one slice (start → sweep clockwise from 12 o'clock).
fn slice_path(slice: &SliceShape) -> String {
    let (x0, y0) = slice_point(slice, slice.start);
    let (x1, y1) = slice_point(slice, slice.start + slice.sweep);
    let large = if slice.sweep > 180.0 { 1 } else { 0 };
    format!(
        "M {} {} L {} {} A {} {} 0 {large} 1 {} {} Z",
        num2(slice.cx),
        num2(slice.cy),
        num2(x0),
        num2(y0),
        num2(slice.r),
        num2(slice.r),
        num2(x1),
        num2(y1)
    )
}

/// The `<svg>` of a chart node (docs/FORMAT.md §Chart): the pinned shapes as
/// SVG primitives. `Some(total_width_mm)` pins the viewport width (flow:
/// content box; positioned: the frame box carries the geometry through the
/// style); `None` (a chart inside a table cell, where no width is pinned)
/// scales horizontally over 100% — the documented degradation of the cell
/// case.
pub fn chart_svg(
    id: &str,
    style_css: &str,
    shapes: &ChartShapes,
    total_width_mm: Option<f64>,
) -> String {
    use rpt_export_core::css::escape_html;
    let (w_attr, vb_w) = match total_width_mm {
        Some(w) => (format!("width=\"{w}mm\""), w),
        None => ("width=\"100%\"".to_string(), shapes.width),
    };
    let preserve = if total_width_mm.is_some() {
        ""
    } else {
        " preserveAspectRatio=\"xMinYMin meet\""
    };
    let style_attr = if style_css.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", escape_html(style_css))
    };
    let mut out = format!(
        "<svg class=\"rs-chart\" data-node-id=\"{}\" {w_attr} height=\"{}mm\" viewBox=\"0 0 {} {}\"{preserve}{style_attr} role=\"img\">",
        escape_html(id),
        num2(shapes.height),
        num2(vb_w),
        num2(shapes.height)
    );
    for (x1, y1, x2, y2) in &shapes.axes {
        out.push_str(&format!(
            "\n<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{AXIS_COLOR_HEX}\" stroke-width=\"0.3\"/>",
            num2(*x1), num2(*y1), num2(*x2), num2(*y2)
        ));
    }
    for bar in &shapes.bars {
        out.push_str(&format!(
            "\n<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
            num2(bar.x),
            num2(bar.y),
            num2(bar.w),
            num2(bar.h),
            palette_hex(bar.color)
        ));
    }
    for line in &shapes.lines {
        let points = line
            .points
            .iter()
            .map(|(x, y)| format!("{},{}", num2(*x), num2(*y)))
            .collect::<Vec<_>>()
            .join(" ");
        out.push_str(&format!(
            "\n<polyline points=\"{points}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{LINE_WIDTH_MM}\"/>",
            palette_hex(line.color)
        ));
    }
    for slice in &shapes.slices {
        out.push_str(&format!(
            "\n<path d=\"{}\" fill=\"{}\"/>",
            slice_path(slice),
            palette_hex(slice.color)
        ));
    }
    for label in &shapes.labels {
        out.push_str(&format!(
            "\n<text x=\"{}\" y=\"{}\" font-size=\"{LABEL_SIZE_MM}\" text-anchor=\"{}\" fill=\"{LABEL_COLOR_HEX}\">{}</text>",
            num2(label.x), num2(label.y), label.anchor, escape_html(&label.text)
        ));
    }
    for entry in &shapes.legend {
        out.push_str(&format!(
            "\n<rect x=\"{}\" y=\"{}\" width=\"3\" height=\"3\" fill=\"{}\"/>",
            num2(entry.x),
            num2(entry.y),
            palette_hex(entry.color)
        ));
        out.push_str(&format!(
            "\n<text x=\"{}\" y=\"{}\" font-size=\"{LABEL_SIZE_MM}\" text-anchor=\"start\" fill=\"{LABEL_COLOR_HEX}\">{}</text>",
            num2(entry.x + 4.0), num2(entry.y + 2.6), escape_html(&entry.text)
        ));
    }
    out.push_str("\n</svg>");
    out
}

/// The PDF vector ops of the same shapes (mm → pt, top-origin page
/// coordinates — the same space every Op speaks). Text anchors measure the
/// encoded string through the AFM widths, the same alignment the SVG
/// `text-anchor` applies.
pub fn chart_ops(shapes: &ChartShapes) -> Vec<Op> {
    let mm = crate::pdf::PT_PER_MM;
    let mut ops = Vec::new();
    for (x1, y1, x2, y2) in &shapes.axes {
        ops.push(Op::Line {
            x1: x1 * mm,
            y1: y1 * mm,
            x2: x2 * mm,
            y2: y2 * mm,
            width: 0.3 * mm,
            color: AXIS_COLOR,
            dash: None,
        });
    }
    for bar in &shapes.bars {
        ops.push(Op::Rect {
            x: bar.x * mm,
            y: bar.y * mm,
            w: bar.w * mm,
            h: bar.h * mm,
            color: palette_rgb(bar.color),
        });
    }
    for line in &shapes.lines {
        for pair in line.points.windows(2) {
            ops.push(Op::Line {
                x1: pair[0].0 * mm,
                y1: pair[0].1 * mm,
                x2: pair[1].0 * mm,
                y2: pair[1].1 * mm,
                width: LINE_WIDTH_MM * mm,
                color: palette_rgb(line.color),
                dash: None,
            });
        }
    }
    for slice in &shapes.slices {
        // The polygon approximates the SVG arc (center + chord steps): the
        // endpoints are the exact arc points, the sweep rides 6° chords —
        // deterministic, and the golden pins the vertex count.
        let steps = (slice.sweep / 6.0).ceil().max(1.0) as usize;
        let mut points = vec![(slice.cx, slice.cy)];
        for step in 0..=steps {
            let deg = slice.start + slice.sweep * step as f64 / steps as f64;
            points.push(slice_point(slice, deg));
        }
        ops.push(Op::Polygon {
            points: points.into_iter().map(|(x, y)| (x * mm, y * mm)).collect(),
            color: palette_rgb(slice.color),
        });
    }
    for label in &shapes.labels {
        push_text_op(
            &mut ops,
            &label.text,
            label.x,
            label.y,
            LABEL_COLOR,
            label.anchor,
        );
    }
    for entry in &shapes.legend {
        ops.push(Op::Rect {
            x: entry.x * mm,
            y: entry.y * mm,
            w: 3.0 * mm,
            h: 3.0 * mm,
            color: palette_rgb(entry.color),
        });
        push_text_op(
            &mut ops,
            &entry.text,
            entry.x + 4.0,
            entry.y + 2.6,
            LABEL_COLOR,
            "start",
        );
    }
    ops
}

fn push_text_op(ops: &mut Vec<Op>, text: &str, x_mm: f64, y_mm: f64, color: Rgb, anchor: &str) {
    let mm = crate::pdf::PT_PER_MM;
    let size = LABEL_SIZE_MM * mm;
    let enc = pdf::encode_winansi(text);
    let mut x = x_mm * mm;
    if anchor != "start" {
        let width = afm::string_width(pdf::Face::Helvetica, &enc.bytes, size, 0.0);
        if anchor == "middle" {
            x -= width / 2.0;
        } else {
            x -= width;
        }
    }
    ops.push(Op::Text {
        face: pdf::Face::Helvetica,
        size,
        x,
        y: y_mm * mm,
        bytes: enc.bytes,
        color,
        letter_spacing: 0.0,
    });
}

fn legend_column(points: &ChartPoints) -> f64 {
    if points.kind == ChartKind::Pie || points.series.len() > 1 {
        26.0
    } else {
        0.0
    }
}
