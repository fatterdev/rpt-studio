//! Layout snapshot: the serializable, backend-neutral page geometry produced
//! by the runtime (`docs/RUNTIME.md` §Layout snapshot).
//!
//! The HTML and PDF backends both consume the same `PlacedPages` pipeline; this
//! module projects that pipeline into a stable JSON shape for the layout-parity
//! harness (`crates/rpt-layout-parity`) and the AI-assisted import flow. All
//! coordinates are **page-absolute, top-based millimetres** (margins included),
//! which is the same frame convention the v2 IR uses.

use serde::{Deserialize, Serialize};

use crate::afm;
use crate::pdf::{self, Face, Op, PathSeg, Rgb};
use crate::{Diagnostic, PageContent, PlacedPages};

/// A complete laid-out document: page geometry, draw operations and the
/// runtime's structured diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutSnapshot {
    pub page_width_mm: f64,
    pub page_height_mm: f64,
    pub pages: Vec<SnapshotPage>,
    pub warnings: Vec<Diagnostic>,
    pub errors: Vec<Diagnostic>,
}

/// One laid-out page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotPage {
    /// 1-based page number.
    pub number: usize,
    pub width_mm: f64,
    pub height_mm: f64,
    pub ops: Vec<SnapshotOp>,
}

/// One draw operation in page-absolute millimetres (top-based).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SnapshotOp {
    Text {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        /// Baseline y in page-absolute millimetres (the PDF text origin).
        baseline: f64,
        text: String,
        /// Base-14 family: `Helvetica`, `Times` or `Courier`.
        font_family: String,
        font_size: f64,
        bold: bool,
        italic: bool,
        color: String,
        rotation: f64,
        letter_spacing: f64,
    },
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        fill: Option<String>,
        stroke: Option<String>,
        stroke_width: Option<f64>,
    },
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        width: f64,
        color: String,
        dash: Option<[f64; 2]>,
    },
    Image {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        image: String,
    },
    Polygon {
        points: Vec<[f64; 2]>,
        color: String,
    },
    Path {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        fill: Option<String>,
        stroke: Option<String>,
        stroke_width: Option<f64>,
    },
}

fn mm(pt: f64) -> f64 {
    pt / pdf::PT_PER_MM
}

fn color_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

fn face_parts(face: Face) -> (&'static str, bool, bool) {
    match face {
        Face::Helvetica => ("Helvetica", false, false),
        Face::HelveticaBold => ("Helvetica", true, false),
        Face::HelveticaOblique => ("Helvetica", false, true),
        Face::HelveticaBoldOblique => ("Helvetica", true, true),
        Face::TimesRoman => ("Times", false, false),
        Face::TimesBold => ("Times", true, false),
        Face::TimesItalic => ("Times", false, true),
        Face::TimesBoldItalic => ("Times", true, true),
        Face::Courier => ("Courier", false, false),
        Face::CourierBold => ("Courier", true, false),
        Face::CourierOblique => ("Courier", false, true),
        Face::CourierBoldOblique => ("Courier", true, true),
    }
}

/// Decode WinAnsi bytes back to text (the inverse of the PDF encoder's
/// Windows-1252 mapping).
pub fn decode_winansi(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&byte| winansi_char(byte))
        .collect::<String>()
}

fn winansi_char(byte: u8) -> char {
    if byte < 0x80 {
        return byte as char;
    }
    let code: u32 = match byte {
        0x80 => 0x20AC, // €
        0x82 => 0x201A, // ‚
        0x83 => 0x0192, // ƒ
        0x84 => 0x201E, // „
        0x85 => 0x2026, // …
        0x86 => 0x2020, // †
        0x87 => 0x2021, // ‡
        0x88 => 0x02C6, // ˆ
        0x89 => 0x2030, // ‰
        0x8A => 0x0160, // Š
        0x8B => 0x2039, // ‹
        0x8C => 0x0152, // Œ
        0x8E => 0x017D, // Ž
        0x91 => 0x2018, // ‘
        0x92 => 0x2019, // ’
        0x93 => 0x201C, // “
        0x94 => 0x201D, // ”
        0x95 => 0x2022, // •
        0x96 => 0x2013, // –
        0x97 => 0x2014, // —
        0x98 => 0x02DC, // ˜
        0x99 => 0x2122, // ™
        0x9A => 0x0161, // š
        0x9B => 0x203A, // ›
        0x9C => 0x0153, // œ
        0x9E => 0x017E, // ž
        0x9F => 0x0178, // Ÿ
        other => other as u32,
    };
    char::from_u32(code).unwrap_or('?')
}

/// Project one runtime page into snapshot operations.
pub fn snapshot_page(
    number: usize,
    width_pt: f64,
    height_pt: f64,
    page: &PageContent,
) -> SnapshotPage {
    let mut ops = Vec::with_capacity(page.background.len() + page.foreground.len());
    for op in page.background.iter().chain(page.foreground.iter()) {
        match op {
            Op::Rect { x, y, w, h, color } => ops.push(SnapshotOp::Rect {
                x: mm(*x),
                y: mm(*y),
                width: mm(*w),
                height: mm(*h),
                fill: Some(color_hex(*color)),
                stroke: None,
                stroke_width: None,
            }),
            Op::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                color,
                dash,
            } => ops.push(SnapshotOp::Line {
                x1: mm(*x1),
                y1: mm(*y1),
                x2: mm(*x2),
                y2: mm(*y2),
                width: mm(*width),
                color: color_hex(*color),
                dash: dash.map(|d| [d.0, d.1]),
            }),
            Op::Text {
                face,
                size,
                x,
                y,
                bytes,
                color,
                letter_spacing,
            } => {
                let (font_family, bold, italic) = face_parts(*face);
                let width_pt = afm::string_width(*face, bytes, *size, *letter_spacing);
                let top_pt = y - face.ascent() * size;
                let height_pt = (face.ascent() + face.descent()) * size;
                ops.push(SnapshotOp::Text {
                    x: mm(*x),
                    y: mm(top_pt),
                    width: mm(width_pt),
                    height: mm(height_pt),
                    baseline: mm(*y),
                    text: decode_winansi(bytes),
                    font_family: font_family.to_string(),
                    font_size: *size,
                    bold,
                    italic,
                    color: color_hex(*color),
                    rotation: 0.0,
                    letter_spacing: *letter_spacing,
                });
            }
            Op::TextRotated {
                face,
                size,
                x,
                y,
                bytes,
                color,
                letter_spacing,
                rotation,
            } => {
                let (font_family, bold, italic) = face_parts(*face);
                let width_pt = afm::string_width(*face, bytes, *size, *letter_spacing);
                let top_pt = y - face.ascent() * size;
                let height_pt = (face.ascent() + face.descent()) * size;
                ops.push(SnapshotOp::Text {
                    x: mm(*x),
                    y: mm(top_pt),
                    width: mm(width_pt),
                    height: mm(height_pt),
                    baseline: mm(*y),
                    text: decode_winansi(bytes),
                    font_family: font_family.to_string(),
                    font_size: *size,
                    bold,
                    italic,
                    color: color_hex(*color),
                    rotation: f64::from(*rotation),
                    letter_spacing: *letter_spacing,
                });
            }
            Op::Image { x, y, w, h, image } => ops.push(SnapshotOp::Image {
                x: mm(*x),
                y: mm(*y),
                width: mm(*w),
                height: mm(*h),
                image: image.clone(),
            }),
            Op::Polygon { points, color } => ops.push(SnapshotOp::Polygon {
                points: points.iter().map(|(px, py)| [mm(*px), mm(*py)]).collect(),
                color: color_hex(*color),
            }),
            Op::Path(path) => {
                let (min_x, min_y, max_x, max_y) = path_bounds(&path.segments);
                ops.push(SnapshotOp::Path {
                    x: mm(min_x),
                    y: mm(min_y),
                    width: mm((max_x - min_x).max(0.0)),
                    height: mm((max_y - min_y).max(0.0)),
                    fill: path.fill.map(color_hex),
                    stroke: path.stroke.map(|stroke| color_hex(stroke.color)),
                    stroke_width: path.stroke.map(|stroke| mm(stroke.width)),
                });
            }
        }
    }
    SnapshotPage {
        number,
        width_mm: mm(width_pt),
        height_mm: mm(height_pt),
        ops,
    }
}

fn path_bounds(segments: &[PathSeg]) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut include = |x: f64, y: f64| {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    };
    for segment in segments {
        match *segment {
            PathSeg::Move { x, y } | PathSeg::Line { x, y } => include(x, y),
            PathSeg::Curve {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                include(c1x, c1y);
                include(c2x, c2y);
                include(x, y);
            }
        }
    }
    if !min_x.is_finite() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    (min_x, min_y, max_x, max_y)
}

/// Build a snapshot from the runtime's laid-out pages.
pub fn snapshot_from_pages(
    pages: &PlacedPages,
    warnings: Vec<Diagnostic>,
    errors: Vec<Diagnostic>,
) -> LayoutSnapshot {
    let page_width_mm = pages.first().map(|p| mm(p.0)).unwrap_or(0.0);
    let page_height_mm = pages.first().map(|p| mm(p.1)).unwrap_or(0.0);
    let pages = pages
        .iter()
        .enumerate()
        .map(|(index, (w, h, content))| snapshot_page(index + 1, *w, *h, content))
        .collect();
    LayoutSnapshot {
        page_width_mm,
        page_height_mm,
        pages,
        warnings,
        errors,
    }
}
