//! The sparkline geometry (D018 / CE3, docs/FORMAT.md §Sparkline): one compact
//! series over the row source, drawn as a line or a bar strip in HTML SVG and
//! PDF vector ops. No axes, no labels, no legend — the compact shape is the
//! construct. The points come from the shared chart walk, so both surfaces
//! aggregate identically.

use rpt_core::v2::{SparklineDef, SparklineKind};

use crate::chart::{ChartPoints, ChartSeriesPoints};
use crate::pdf::{self, Op, Rgb};

/// Pinned flow height (mm): a flow sparkline carries no authored height.
pub const SPARKLINE_FLOW_HEIGHT_MM: f64 = 14.0;
const LINE_COLOR: Rgb = Rgb(0x44, 0x72, 0xc4);
const LINE_COLOR_HEX: &str = "#4472c4";
const LINE_WIDTH_MM: f64 = 0.7;
const MARKER_MM: f64 = 0.8;

fn numeric_f64(value: &serde_json::Value) -> Option<f64> {
    use rust_decimal::prelude::ToPrimitive;
    crate::totals::numeric(value).and_then(|d| d.to_f64())
}

/// The pinned sparkline geometry of one box (mm, top-left origin).
struct Geometry {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    lo: f64,
    hi: f64,
}

fn geometry(points: &ChartPoints, width: f64, height: f64) -> Geometry {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for series in &points.series {
        for value in series.values.iter().flatten() {
            if let Some(v) = numeric_f64(value) {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        lo = 0.0;
        hi = 1.0;
    }
    if hi <= lo {
        hi = lo + 1.0;
    }
    Geometry {
        left: 1.0,
        top: 1.0,
        width: (width - 2.0).max(1.0),
        height: (height - 2.0).max(1.0),
        lo,
        hi,
    }
}

fn y_of(g: &Geometry, value: f64) -> f64 {
    g.top + g.height - (value - g.lo) / (g.hi - g.lo) * g.height
}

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

/// The `<svg>` of a sparkline node.
pub fn sparkline_svg(
    id: &str,
    style_css: &str,
    def: &SparklineDef,
    points: &ChartPoints,
    width: f64,
    height: f64,
) -> String {
    use rpt_export_core::css::escape_html;
    let w = width.max(1.0);
    let h = height.max(1.0);
    let style_attr = if style_css.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", escape_html(style_css))
    };
    let mut out = format!(
        "<svg class=\"rs-sparkline\" data-node-id=\"{}\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {} {}\"{style_attr} role=\"img\">",
        escape_html(id),
        num2(w),
        num2(h)
    );
    let g = geometry(points, w, h);
    let series = points.series.first();
    let categories = points.categories.len();
    if categories == 0 || series.is_none() {
        out.push_str("\n</svg>");
        return out;
    }
    let series = series.expect("checked above");
    let slot = g.width / categories as f64;
    match def.kind {
        SparklineKind::Line => {
            let mut run: Vec<(f64, f64)> = Vec::new();
            for (index, value) in series.values.iter().enumerate() {
                if let Some(v) = value.as_ref().and_then(numeric_f64) {
                    run.push((g.left + (index as f64 + 0.5) * slot, y_of(&g, v)));
                } else if !run.is_empty() {
                    push_polyline_svg(&mut out, &run);
                    run.clear();
                }
            }
            if !run.is_empty() {
                push_polyline_svg(&mut out, &run);
            }
            if def.markers.unwrap_or(false) {
                for (index, value) in series.values.iter().enumerate() {
                    if let Some(v) = value.as_ref().and_then(numeric_f64) {
                        out.push_str(&format!(
                            "\n<circle cx=\"{}\" cy=\"{}\" r=\"{MARKER_MM}\" fill=\"{LINE_COLOR_HEX}\"/>",
                            num2(g.left + (index as f64 + 0.5) * slot),
                            num2(y_of(&g, v))
                        ));
                    }
                }
            }
        }
        SparklineKind::Bar => {
            let bar_w = slot * 0.8;
            let baseline = y_of(&g, 0.0_f64.clamp(g.lo, g.hi));
            for (index, value) in series.values.iter().enumerate() {
                let Some(v) = value.as_ref().and_then(numeric_f64) else {
                    continue;
                };
                let y = y_of(&g, v);
                out.push_str(&format!(
                    "\n<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{LINE_COLOR_HEX}\"/>",
                    num2(g.left + index as f64 * slot + (slot - bar_w) / 2.0),
                    num2(y.min(baseline)),
                    num2(bar_w),
                    num2((baseline - y).abs().max(0.05))
                ));
            }
        }
    }
    out.push_str("\n</svg>");
    out
}

fn push_polyline_svg(out: &mut String, points: &[(f64, f64)]) {
    let points = points
        .iter()
        .map(|(x, y)| format!("{},{}", num2(*x), num2(*y)))
        .collect::<Vec<_>>()
        .join(" ");
    out.push_str(&format!(
        "\n<polyline points=\"{points}\" fill=\"none\" stroke=\"{LINE_COLOR_HEX}\" stroke-width=\"{LINE_WIDTH_MM}\"/>"
    ));
}

/// The PDF vector ops of the same shapes.
pub fn sparkline_ops(def: &SparklineDef, points: &ChartPoints, width: f64, height: f64) -> Vec<Op> {
    let mm = pdf::PT_PER_MM;
    let w = width.max(1.0);
    let h = height.max(1.0);
    let g = geometry(points, w, h);
    let mut ops = Vec::new();
    let categories = points.categories.len();
    let Some(series) = points.series.first() else {
        return ops;
    };
    if categories == 0 {
        return ops;
    }
    let slot = g.width / categories as f64;
    match def.kind {
        SparklineKind::Line => {
            let mut previous: Option<(f64, f64)> = None;
            for (index, value) in series.values.iter().enumerate() {
                match value.as_ref().and_then(numeric_f64) {
                    Some(v) => {
                        let current = (g.left + (index as f64 + 0.5) * slot, y_of(&g, v));
                        if let Some((x0, y0)) = previous {
                            ops.push(Op::Line {
                                x1: x0 * mm,
                                y1: y0 * mm,
                                x2: current.0 * mm,
                                y2: current.1 * mm,
                                width: LINE_WIDTH_MM * mm,
                                color: LINE_COLOR,
                                dash: None,
                            });
                        }
                        previous = Some(current);
                    }
                    None => previous = None,
                }
            }
        }
        SparklineKind::Bar => {
            let bar_w = slot * 0.8;
            let baseline = y_of(&g, 0.0_f64.clamp(g.lo, g.hi));
            for (index, value) in series.values.iter().enumerate() {
                let Some(v) = value.as_ref().and_then(numeric_f64) else {
                    continue;
                };
                let y = y_of(&g, v);
                ops.push(Op::Rect {
                    x: (g.left + index as f64 * slot + (slot - bar_w) / 2.0) * mm,
                    y: y.min(baseline) * mm,
                    w: bar_w * mm,
                    h: (baseline - y).abs().max(0.05) * mm,
                    color: LINE_COLOR,
                });
            }
        }
    }
    ops
}

/// A synthetic chart def for the shared aggregation walk: one category path,
/// one value series, the declared aggregation. The sparkline construct is the
/// compact rendering of the same points.
pub fn chart_def_for(def: &SparklineDef) -> rpt_core::ChartDef {
    rpt_core::ChartDef {
        kind: rpt_core::ChartKind::Line,
        category_path: def.category_path.clone(),
        series: vec![rpt_core::ChartSeries {
            path: def.value_path.clone(),
            agg: def.agg.clone(),
        }],
        empty: false,
    }
}

/// The first (and only) series of a sparkline point set.
pub fn first_series(points: &ChartPoints) -> Option<&ChartSeriesPoints> {
    points.series.first()
}
