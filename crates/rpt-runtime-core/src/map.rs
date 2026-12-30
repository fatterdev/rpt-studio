//! The map walk + geometry (D018 / CE3, docs/FORMAT.md §Map): a choropleth
//! over a host-supplied feature collection. The report declares where the
//! features, their names, their values and their GeoJSON geometry live; the
//! geography itself is host data (never embedded in the IR). One shape set
//! feeds the HTML SVG and the PDF vector ops.

use rpt_core::ProjectIr;
use rpt_core::v2::MapDef;
use serde_json::Value;

use crate::crosstab::{crosstab_path, def_row_source};
use crate::pdf::{self, Op, Rgb};
use crate::render::{Diagnostic, codes};

/// Pinned flow height (mm): a flow map carries no authored height.
pub const MAP_FLOW_HEIGHT_MM: f64 = 80.0;
const DEFAULT_PALETTE: [(&str, Rgb); 5] = [
    ("#dbe5f1", Rgb(0xdb, 0xe5, 0xf1)),
    ("#b8cce4", Rgb(0xb8, 0xcc, 0xe4)),
    ("#95b3d7", Rgb(0x95, 0xb3, 0xd7)),
    ("#4f81bd", Rgb(0x4f, 0x81, 0xbd)),
    ("#1f497d", Rgb(0x1f, 0x49, 0x7d)),
];
const EMPTY_FILL: &str = "#dddddd";
const EMPTY_FILL_RGB: Rgb = Rgb(0xdd, 0xdd, 0xdd);
const BORDER: &str = "#ffffff";
const BORDER_RGB: Rgb = Rgb(0xff, 0xff, 0xff);
const LABEL_COLOR: Rgb = Rgb(0x59, 0x59, 0x59);
const LABEL_COLOR_HEX: &str = "#595959";
const LABEL_SIZE_MM: f64 = 2.4;

/// One feature of the collection: the region name, its value and the GeoJSON
/// rings (lon/lat pairs) of every polygon part.
pub struct MapRegion {
    pub name: String,
    pub value: Option<f64>,
    pub rings: Vec<Vec<(f64, f64)>>,
}

fn numeric_f64(value: &Value) -> Option<f64> {
    use rust_decimal::prelude::ToPrimitive;
    crate::totals::numeric(value).and_then(|d| d.to_f64())
}

/// Parses a GeoJSON geometry object (`Polygon`/`MultiPolygon`) into polygon
/// rings. Unsupported geometry yields no rings (the caller warns).
fn parse_geometry(value: &Value) -> Vec<Vec<(f64, f64)>> {
    let Some(kind) = value.get("type").and_then(Value::as_str) else {
        return Vec::new();
    };
    let Some(coordinates) = value.get("coordinates").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut rings = Vec::new();
    let mut push_ring = |ring: &Value| {
        let Some(points) = ring.as_array() else {
            return;
        };
        let mut out = Vec::with_capacity(points.len());
        for point in points {
            let Some(pair) = point.as_array() else {
                continue;
            };
            let (Some(x), Some(y)) = (
                pair.first().and_then(Value::as_f64),
                pair.get(1).and_then(Value::as_f64),
            ) else {
                continue;
            };
            out.push((x, y));
        }
        if out.len() >= 3 {
            rings.push(out);
        }
    };
    match kind {
        "Polygon" => {
            for ring in coordinates {
                push_ring(ring);
            }
        }
        "MultiPolygon" => {
            for polygon in coordinates {
                let Some(parts) = polygon.as_array() else {
                    continue;
                };
                for ring in parts {
                    push_ring(ring);
                }
            }
        }
        _ => {}
    }
    rings
}

/// The regions of a map def over the host data (docs/FORMAT.md §Map): the
/// feature collection is the row source the def's `regionsPath` head names
/// (alias/collection head, else the primary repeat — the chart rule). A
/// missing source warns `mapFailed`; an unparsable geometry warns
/// `mapFailed` once per feature and the region renders no shape.
pub fn map_regions(
    ir: &ProjectIr,
    data: &Value,
    def: &MapDef,
    node_id: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<MapRegion> {
    let head = def
        .regions_path
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let Some(source) = def_row_source(ir, &head) else {
        diagnostics.push(
            Diagnostic::error(
                codes::MAP_FAILED,
                format!(
                    "map \"{node_id}\" has no row source (no repeat matches its regions path and the document has no primary repeat)"
                ),
            )
            .at_node(node_id),
        );
        return Vec::new();
    };
    let Some(rows) = crate::eval::collection_rows(data, &source.collection_path) else {
        diagnostics.push(
            Diagnostic::error(
                codes::MAP_FAILED,
                format!(
                    "map \"{node_id}\" feature source {:?} is missing or not an array in the data",
                    source.collection_path
                ),
            )
            .at_node(node_id),
        );
        return Vec::new();
    };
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
    let mut regions = Vec::new();
    for index in kept {
        let row = &rows[index];
        let name = crosstab_path(&def.name_path, &source, row, data)
            .map(crate::render::value_to_string)
            .unwrap_or_default();
        let value = crosstab_path(&def.value_path, &source, row, data).and_then(numeric_f64);
        let geometry = crosstab_path(&def.geometry_path, &source, row, data);
        let rings = geometry.map(parse_geometry).unwrap_or_default();
        if rings.is_empty() {
            diagnostics.push(
                Diagnostic::error(
                    codes::MAP_FAILED,
                    format!(
                        "map \"{node_id}\" feature {name:?} has no Polygon/MultiPolygon geometry at {:?}",
                        def.geometry_path
                    ),
                )
                .at_node(node_id),
            );
        }
        regions.push(MapRegion { name, value, rings });
    }
    regions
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

fn palette_of(def: &MapDef) -> Vec<(String, Rgb)> {
    if def.palette.is_empty() {
        return DEFAULT_PALETTE
            .iter()
            .map(|(hex, rgb)| ((*hex).to_string(), *rgb))
            .collect();
    }
    def.palette
        .iter()
        .map(|color| {
            let rgb = crate::layout::parse_color(color).unwrap_or(DEFAULT_PALETTE[2].1);
            (color.clone(), rgb)
        })
        .collect()
}

fn value_span(regions: &[MapRegion]) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for region in regions {
        if let Some(value) = region.value {
            lo = lo.min(value);
            hi = hi.max(value);
        }
    }
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

fn fill_index(value: Option<f64>, span: Option<(f64, f64)>, palette_len: usize) -> Option<usize> {
    let (Some(value), Some((lo, hi))) = (value, span) else {
        return None;
    };
    if palette_len == 0 {
        return None;
    }
    if hi <= lo {
        return Some(palette_len / 2);
    }
    let fraction = ((value - lo) / (hi - lo)).clamp(0.0, 1.0);
    Some(((fraction * (palette_len - 1) as f64).round() as usize).min(palette_len - 1))
}

fn bounds(regions: &[MapRegion]) -> Option<(f64, f64, f64, f64)> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for region in regions {
        for ring in &region.rings {
            for (x, y) in ring {
                min_x = min_x.min(*x);
                min_y = min_y.min(*y);
                max_x = max_x.max(*x);
                max_y = max_y.max(*y);
            }
        }
    }
    (min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite())
        .then_some((min_x, min_y, max_x, max_y))
}

/// The projected rings of one region (mm, top-left origin).
fn project(
    rings: &[Vec<(f64, f64)>],
    bbox: (f64, f64, f64, f64),
    box_: (f64, f64, f64, f64),
) -> Vec<Vec<(f64, f64)>> {
    let (min_x, min_y, max_x, max_y) = bbox;
    let (bx, by, bw, bh) = box_;
    let span_x = (max_x - min_x).max(f64::EPSILON);
    let span_y = (max_y - min_y).max(f64::EPSILON);
    let scale = (bw / span_x).min(bh / span_y);
    let draw_w = span_x * scale;
    let draw_h = span_y * scale;
    let ox = bx + (bw - draw_w) / 2.0;
    let oy = by + (bh - draw_h) / 2.0;
    rings
        .iter()
        .map(|ring| {
            ring.iter()
                .map(|(x, y)| {
                    (
                        ox + (x - min_x) * scale,
                        // Latitude grows north; the box grows down.
                        oy + draw_h - (y - min_y) * scale,
                    )
                })
                .collect()
        })
        .collect()
}

fn layout_box(def: &MapDef, width: f64, height: f64) -> (f64, f64, f64, f64, bool) {
    let w = width.max(1.0);
    let h = height.max(1.0);
    let legend = def.legend.unwrap_or(true) && w >= 45.0;
    let legend_w = if legend { 26.0_f64.min(w * 0.4) } else { 0.0 };
    (
        2.0,
        2.0,
        (w - legend_w - 4.0).max(1.0),
        (h - 4.0).max(1.0),
        legend,
    )
}

/// The `<svg>` of a map node.
pub fn map_svg(
    id: &str,
    style_css: &str,
    def: &MapDef,
    regions: &[MapRegion],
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
        "<svg class=\"rs-map\" data-node-id=\"{}\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {} {}\"{style_attr} role=\"img\">",
        escape_html(id),
        num2(w),
        num2(h)
    );
    let Some(bbox) = bounds(regions) else {
        out.push_str("\n</svg>");
        return out;
    };
    let palette = palette_of(def);
    let span = value_span(regions);
    let (bx, by, bw, bh, legend) = layout_box(def, w, h);
    for region in regions {
        let fill = match fill_index(region.value, span, palette.len()) {
            Some(index) => palette[index].0.as_str(),
            None => EMPTY_FILL,
        };
        for ring in project(&region.rings, bbox, (bx, by, bw, bh)) {
            let points = ring
                .iter()
                .map(|(x, y)| format!("{},{}", num2(*x), num2(*y)))
                .collect::<Vec<_>>()
                .join(" ");
            out.push_str(&format!(
                "\n<polygon points=\"{points}\" fill=\"{}\" stroke=\"{BORDER}\" stroke-width=\"0.2\"/>",
                escape_html(fill)
            ));
        }
    }
    if legend {
        for (index, region) in regions.iter().enumerate() {
            let y = 4.0 + index as f64 * 6.0;
            if y + 4.0 > h {
                break;
            }
            let color = match fill_index(region.value, span, palette.len()) {
                Some(index) => palette[index].0.as_str(),
                None => EMPTY_FILL,
            };
            out.push_str(&format!(
                "\n<rect x=\"{}\" y=\"{}\" width=\"3\" height=\"3\" fill=\"{}\"/>",
                num2(w - 26.0 + 2.0),
                num2(y),
                escape_html(color)
            ));
            let mut label = region.name.clone();
            if label.chars().count() > 12 {
                label = label.chars().take(11).collect::<String>() + "…";
            }
            out.push_str(&format!(
                "\n<text x=\"{}\" y=\"{}\" font-size=\"{LABEL_SIZE_MM}\" text-anchor=\"start\" fill=\"{LABEL_COLOR_HEX}\">{}</text>",
                num2(w - 26.0 + 6.0),
                num2(y + 2.6),
                escape_html(&label)
            ));
        }
    }
    out.push_str("\n</svg>");
    out
}

/// The PDF vector ops of the same shapes.
pub fn map_ops(def: &MapDef, regions: &[MapRegion], width: f64, height: f64) -> Vec<Op> {
    let mm = pdf::PT_PER_MM;
    let w = width.max(1.0);
    let h = height.max(1.0);
    let mut ops = Vec::new();
    let Some(bbox) = bounds(regions) else {
        return ops;
    };
    let palette = palette_of(def);
    let span = value_span(regions);
    let (bx, by, bw, bh, legend) = layout_box(def, w, h);
    for region in regions {
        let fill = match fill_index(region.value, span, palette.len()) {
            Some(index) => palette[index].1,
            None => EMPTY_FILL_RGB,
        };
        for ring in project(&region.rings, bbox, (bx, by, bw, bh)) {
            ops.push(Op::Polygon {
                points: ring.iter().map(|(x, y)| (x * mm, y * mm)).collect(),
                color: fill,
            });
        }
    }
    if legend {
        for (index, region) in regions.iter().enumerate() {
            let y = 4.0 + index as f64 * 6.0;
            if y + 4.0 > h {
                break;
            }
            let color = match fill_index(region.value, span, palette.len()) {
                Some(index) => palette[index].1,
                None => EMPTY_FILL_RGB,
            };
            ops.push(Op::Rect {
                x: (w - 26.0 + 2.0) * mm,
                y: y * mm,
                w: 3.0 * mm,
                h: 3.0 * mm,
                color,
            });
            let mut label = region.name.clone();
            if label.chars().count() > 12 {
                label = label.chars().take(11).collect::<String>() + "…";
            }
            push_text(&mut ops, &label, w - 26.0 + 6.0, y + 2.6);
        }
    }
    // The region borders: a thin white stroke per ring (drawn as line runs so
    // the PDF keeps the same visual separation as the SVG).
    for region in regions {
        for ring in project(&region.rings, bbox, (bx, by, bw, bh)) {
            for pair in ring.windows(2) {
                ops.push(Op::Line {
                    x1: pair[0].0 * mm,
                    y1: pair[0].1 * mm,
                    x2: pair[1].0 * mm,
                    y2: pair[1].1 * mm,
                    width: 0.2 * mm,
                    color: BORDER_RGB,
                    dash: None,
                });
            }
        }
    }
    ops
}

fn push_text(ops: &mut Vec<Op>, text: &str, x_mm: f64, y_mm: f64) {
    let mm = pdf::PT_PER_MM;
    let size = LABEL_SIZE_MM * mm;
    let enc = pdf::encode_winansi(text);
    ops.push(Op::Text {
        face: pdf::Face::Helvetica,
        size,
        x: x_mm * mm,
        y: y_mm * mm,
        bytes: enc.bytes,
        color: LABEL_COLOR,
        letter_spacing: 0.0,
    });
}
