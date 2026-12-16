//! The gauge geometry (D018 / CE3, docs/FORMAT.md §Gauge): one value on a
//! declared scale, drawn in HTML SVG and PDF vector ops from the same shape
//! set. The value resolves per placement (row-relative path); the scale and
//! its bands are authoring constants — the runtime never invents a bound.

use rpt_core::v2::{GaugeDef, GaugeKind};
use serde_json::Value;

use crate::pdf::{self, Op, Rgb};
use crate::render::value_to_string;

/// Pinned flow height (mm): a flow gauge carries no authored height.
pub const GAUGE_FLOW_HEIGHT_MM: f64 = 50.0;
/// The dial sweep: -120° (lower-left) to +120° (lower-right), 0° = 12 o'clock.
const START_DEG: f64 = -120.0;
const SWEEP_DEG: f64 = 240.0;
const BAND_WIDTH_MM: f64 = 5.0;
const NEEDLE_WIDTH_MM: f64 = 0.9;
const LABEL_SIZE_MM: f64 = 2.6;
const AXIS: Rgb = Rgb(0x99, 0x99, 0x99);
const AXIS_HEX: &str = "#999999";
const TEXT: Rgb = Rgb(0x59, 0x59, 0x59);
const TEXT_HEX: &str = "#595959";
/// The pinned band color when the def declares none (the chart palette).
const DEFAULT_BAND: &str = "#4472c4";
const DEFAULT_BAND_RGB: Rgb = Rgb(0x44, 0x72, 0xc4);

/// The numeric value of the gauge: exact-Decimal parsing (the totals rule);
/// a non-numeric value is no value.
pub fn gauge_value(_def: &GaugeDef, value: Option<&Value>) -> Option<f64> {
    let raw = value?;
    let number = crate::totals::numeric(raw)?;
    use rust_decimal::prelude::ToPrimitive;
    let v = number.to_f64()?;
    v.is_finite().then_some(v)
}

fn clamped(def: &GaugeDef, v: f64) -> f64 {
    v.max(def.min).min(def.max)
}

/// One band segment on the dial/bar: start/end in the 0..1 scale plus its
/// color.
struct Band {
    from: f64,
    to: f64,
    color: String,
    rgb: Rgb,
}

fn bands_of(def: &GaugeDef) -> Vec<Band> {
    let span = (def.max - def.min).max(f64::EPSILON);
    def.bands
        .iter()
        .map(|band| {
            let color = band.color.trim();
            let color = if color.is_empty() {
                DEFAULT_BAND
            } else {
                color
            };
            Band {
                from: ((band.from - def.min) / span).clamp(0.0, 1.0),
                to: ((band.to - def.min) / span).clamp(0.0, 1.0),
                color: color.to_string(),
                rgb: parse_color(color).unwrap_or(DEFAULT_BAND_RGB),
            }
        })
        .collect()
}

fn parse_color(value: &str) -> Option<Rgb> {
    crate::layout::parse_color(value)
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

fn angle_of(fraction: f64) -> f64 {
    START_DEG + fraction.clamp(0.0, 1.0) * SWEEP_DEG
}

fn point(cx: f64, cy: f64, r: f64, deg: f64) -> (f64, f64) {
    let rad = deg.to_radians();
    (cx + r * rad.sin(), cy - r * rad.cos())
}

/// The dial geometry of one box (mm, top-left origin).
struct ArcGeometry {
    cx: f64,
    cy: f64,
    r: f64,
}

fn arc_geometry(width: f64, height: f64) -> ArcGeometry {
    let w = width.max(1.0);
    let h = height.max(1.0);
    let r = ((w / 2.0 - 3.0).min(h * 0.62)).max(2.0);
    ArcGeometry {
        cx: w / 2.0,
        cy: 3.0 + r,
        r,
    }
}

/// The linear geometry of one box (mm).
struct LinearGeometry {
    x0: f64,
    x1: f64,
    y: f64,
    h: f64,
}

fn linear_geometry(width: f64, height: f64) -> LinearGeometry {
    let w = width.max(1.0);
    let h = height.max(1.0);
    let bar_h = (h * 0.28).clamp(2.0, 8.0);
    LinearGeometry {
        x0: 4.0,
        x1: (w - 4.0).max(5.0),
        y: (h * 0.45 - bar_h / 2.0).max(2.0),
        h: bar_h,
    }
}

fn value_text(_def: &GaugeDef, value: Option<f64>) -> String {
    match value {
        Some(v) => {
            let mut text = value_to_string(&Value::from(v));
            if text.chars().count() > 14 {
                text = text.chars().take(13).collect::<String>() + "…";
            }
            text
        }
        None => "–".to_string(),
    }
}

/// The `<svg>` of a gauge node: the pinned shapes as SVG primitives.
pub fn gauge_svg(
    id: &str,
    style_css: &str,
    def: &GaugeDef,
    value: Option<f64>,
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
        "<svg class=\"rs-gauge\" data-node-id=\"{}\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {} {}\"{style_attr} role=\"img\">",
        escape_html(id),
        num2(w),
        num2(h)
    );
    let bands = bands_of(def);
    let fraction =
        value.map(|v| (clamped(def, v) - def.min) / (def.max - def.min).max(f64::EPSILON));
    match def.kind {
        GaugeKind::Arc => {
            let g = arc_geometry(w, h);
            // The full scale track.
            push_arc_svg(&mut out, &g, 0.0, 1.0, AXIS_HEX, BAND_WIDTH_MM);
            for band in &bands {
                push_arc_svg(&mut out, &g, band.from, band.to, &band.color, BAND_WIDTH_MM);
            }
            if let Some(fraction) = fraction {
                let (x, y) = point(g.cx, g.cy, g.r * 0.82, angle_of(fraction));
                out.push_str(&format!(
                    "\n<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#333333\" stroke-width=\"{NEEDLE_WIDTH_MM}\"/>",
                    num2(g.cx), num2(g.cy), num2(x), num2(y)
                ));
                out.push_str(&format!(
                    "\n<circle cx=\"{}\" cy=\"{}\" r=\"1.2\" fill=\"#333333\"/>",
                    num2(g.cx),
                    num2(g.cy)
                ));
            }
            let (mx, my) = point(g.cx, g.cy, g.r + 1.5, START_DEG);
            let (xx, xy) = point(g.cx, g.cy, g.r + 1.5, START_DEG + SWEEP_DEG);
            push_text_svg(&mut out, mx, my + 3.0, "middle", &value_label(def.min));
            push_text_svg(&mut out, xx, xy + 3.0, "middle", &value_label(def.max));
            push_text_svg(
                &mut out,
                g.cx,
                (g.cy + g.r * 0.45).min(h - 1.0),
                "middle",
                &value_text(def, value),
            );
            if let Some(label) = &def.label {
                push_text_svg(&mut out, g.cx, h - 0.5, "middle", label);
            }
        }
        GaugeKind::Linear => {
            let g = linear_geometry(w, h);
            out.push_str(&format!(
                "\n<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{AXIS_HEX}\"/>",
                num2(g.x0),
                num2(g.y),
                num2(g.x1 - g.x0),
                num2(g.h)
            ));
            for band in &bands {
                let x0 = g.x0 + band.from * (g.x1 - g.x0);
                let x1 = g.x0 + band.to * (g.x1 - g.x0);
                out.push_str(&format!(
                    "\n<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
                    num2(x0),
                    num2(g.y),
                    num2(x1 - x0),
                    num2(g.h),
                    band.color
                ));
            }
            if let Some(fraction) = fraction {
                let x = g.x0 + fraction * (g.x1 - g.x0);
                out.push_str(&format!(
                    "\n<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#333333\" stroke-width=\"{NEEDLE_WIDTH_MM}\"/>",
                    num2(x),
                    num2(g.y - 1.5),
                    num2(x),
                    num2(g.y + g.h + 1.5)
                ));
            }
            push_text_svg(
                &mut out,
                g.x0,
                g.y + g.h + 4.0,
                "start",
                &value_label(def.min),
            );
            push_text_svg(
                &mut out,
                g.x1,
                g.y + g.h + 4.0,
                "end",
                &value_label(def.max),
            );
            push_text_svg(
                &mut out,
                (g.x0 + g.x1) / 2.0,
                (g.y - 2.5).max(3.0),
                "middle",
                &value_text(def, value),
            );
            if let Some(label) = &def.label {
                push_text_svg(&mut out, (g.x0 + g.x1) / 2.0, h - 0.5, "middle", label);
            }
        }
    }
    out.push_str("\n</svg>");
    out
}

fn push_arc_svg(out: &mut String, g: &ArcGeometry, from: f64, to: f64, color: &str, width: f64) {
    let steps = (((to - from) * SWEEP_DEG).abs() / 4.0).ceil().max(1.0) as usize;
    let mut points = Vec::with_capacity(steps + 1);
    for step in 0..=steps {
        let fraction = from + (to - from) * step as f64 / steps as f64;
        points.push(point(g.cx, g.cy, g.r, angle_of(fraction)));
    }
    let path = points
        .iter()
        .map(|(x, y)| format!("{},{}", num2(*x), num2(*y)))
        .collect::<Vec<_>>()
        .join(" ");
    out.push_str(&format!(
        "\n<polyline points=\"{path}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{width}\" stroke-linecap=\"butt\"/>",
        escape_attr(color)
    ));
}

fn escape_attr(value: &str) -> String {
    rpt_export_core::css::escape_html(value)
}

fn push_text_svg(out: &mut String, x: f64, y: f64, anchor: &str, text: &str) {
    out.push_str(&format!(
        "\n<text x=\"{}\" y=\"{}\" font-size=\"{LABEL_SIZE_MM}\" text-anchor=\"{anchor}\" fill=\"{TEXT_HEX}\">{}</text>",
        num2(x),
        num2(y),
        rpt_export_core::css::escape_html(text)
    ));
}

fn value_label(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// The PDF vector ops of the same shapes (mm → pt, top-origin).
pub fn gauge_ops(def: &GaugeDef, value: Option<f64>, width: f64, height: f64) -> Vec<Op> {
    let mm = pdf::PT_PER_MM;
    let w = width.max(1.0);
    let h = height.max(1.0);
    let mut ops = Vec::new();
    let bands = bands_of(def);
    let fraction =
        value.map(|v| (clamped(def, v) - def.min) / (def.max - def.min).max(f64::EPSILON));
    match def.kind {
        GaugeKind::Arc => {
            let g = arc_geometry(w, h);
            push_arc_ops(&mut ops, &g, 0.0, 1.0, AXIS, BAND_WIDTH_MM * mm);
            for band in &bands {
                push_arc_ops(
                    &mut ops,
                    &g,
                    band.from,
                    band.to,
                    band.rgb,
                    BAND_WIDTH_MM * mm,
                );
            }
            if let Some(fraction) = fraction {
                let (x, y) = point(g.cx, g.cy, g.r * 0.82, angle_of(fraction));
                ops.push(Op::Line {
                    x1: g.cx * mm,
                    y1: g.cy * mm,
                    x2: x * mm,
                    y2: y * mm,
                    width: NEEDLE_WIDTH_MM * mm,
                    color: Rgb(0x33, 0x33, 0x33),
                    dash: None,
                });
            }
            let (mx, my) = point(g.cx, g.cy, g.r + 1.5, START_DEG);
            let (xx, xy) = point(g.cx, g.cy, g.r + 1.5, START_DEG + SWEEP_DEG);
            push_text(
                &mut ops,
                &value_label(def.min),
                mx,
                my + 3.0,
                TEXT,
                "middle",
            );
            push_text(
                &mut ops,
                &value_label(def.max),
                xx,
                xy + 3.0,
                TEXT,
                "middle",
            );
            push_text(
                &mut ops,
                &value_text(def, value),
                g.cx,
                (g.cy + g.r * 0.45).min(h - 1.0),
                TEXT,
                "middle",
            );
            if let Some(label) = &def.label {
                push_text(&mut ops, label, g.cx, h - 0.5, TEXT, "middle");
            }
        }
        GaugeKind::Linear => {
            let g = linear_geometry(w, h);
            ops.push(Op::Rect {
                x: g.x0 * mm,
                y: g.y * mm,
                w: (g.x1 - g.x0) * mm,
                h: g.h * mm,
                color: AXIS,
            });
            for band in &bands {
                let x0 = g.x0 + band.from * (g.x1 - g.x0);
                let x1 = g.x0 + band.to * (g.x1 - g.x0);
                ops.push(Op::Rect {
                    x: x0 * mm,
                    y: g.y * mm,
                    w: (x1 - x0) * mm,
                    h: g.h * mm,
                    color: band.rgb,
                });
            }
            if let Some(fraction) = fraction {
                let x = g.x0 + fraction * (g.x1 - g.x0);
                ops.push(Op::Line {
                    x1: x * mm,
                    y1: (g.y - 1.5) * mm,
                    x2: x * mm,
                    y2: (g.y + g.h + 1.5) * mm,
                    width: NEEDLE_WIDTH_MM * mm,
                    color: Rgb(0x33, 0x33, 0x33),
                    dash: None,
                });
            }
            push_text(
                &mut ops,
                &value_label(def.min),
                g.x0,
                g.y + g.h + 4.0,
                TEXT,
                "start",
            );
            push_text(
                &mut ops,
                &value_label(def.max),
                g.x1,
                g.y + g.h + 4.0,
                TEXT,
                "end",
            );
            push_text(
                &mut ops,
                &value_text(def, value),
                (g.x0 + g.x1) / 2.0,
                (g.y - 2.5).max(3.0),
                TEXT,
                "middle",
            );
            if let Some(label) = &def.label {
                push_text(
                    &mut ops,
                    label,
                    (g.x0 + g.x1) / 2.0,
                    h - 0.5,
                    TEXT,
                    "middle",
                );
            }
        }
    }
    ops
}

fn push_arc_ops(ops: &mut Vec<Op>, g: &ArcGeometry, from: f64, to: f64, color: Rgb, width: f64) {
    let mm = pdf::PT_PER_MM;
    let steps = (((to - from) * SWEEP_DEG).abs() / 4.0).ceil().max(1.0) as usize;
    let mut previous = point(g.cx, g.cy, g.r, angle_of(from));
    for step in 1..=steps {
        let fraction = from + (to - from) * step as f64 / steps as f64;
        let current = point(g.cx, g.cy, g.r, angle_of(fraction));
        ops.push(Op::Line {
            x1: previous.0 * mm,
            y1: previous.1 * mm,
            x2: current.0 * mm,
            y2: current.1 * mm,
            width,
            color,
            dash: None,
        });
        previous = current;
    }
}

fn push_text(ops: &mut Vec<Op>, text: &str, x_mm: f64, y_mm: f64, color: Rgb, anchor: &str) {
    let mm = pdf::PT_PER_MM;
    let size = LABEL_SIZE_MM * mm;
    let enc = pdf::encode_winansi(text);
    let mut x = x_mm * mm;
    if anchor != "start" {
        let width = crate::afm::string_width(pdf::Face::Helvetica, &enc.bytes, size, 0.0);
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
