//! Layout parity harness.
//!
//! The original Crystal report is laid out by `rpt-rs` (the same decoder the
//! importer consumes: `rpt-reader` -> `rpt-data` -> `rpt-layout` -> Page IR),
//! with an empty row source so the comparison measures the report's static
//! layout rather than data. The converted document is imported into the v2 IR,
//! packed into a sealed `.rptz`, decoded back and laid out by the rpt-studio
//! runtime (`render_template_to_layout`). Both outputs are normalized into the
//! same page-absolute millimetre `LayoutDoc` and compared op by op.
//!
//! The comparison reports content recall/precision (missing and extra text or
//! geometry), position deltas, style deltas and a quality check (out-of-page
//! operations and overlapping text). A converted document that matches the
//! original content within tolerance while reducing the original's quality
//! defects is marked `better`; a 1:1 match is `parity`.

use std::collections::BTreeMap;
use std::path::Path;

use rpt_core::v2::ProjectIr;
use rpt_import_core::{CrystalImportOptions, import_crystal};
use rpt_pages::{DrawOp, PagedDocument, TextAlign};
use rpt_runtime_core::{
    LayoutSnapshot, RenderOptions, RuntimeTemplate, SnapshotOp, render_template_to_layout,
};
use serde::{Deserialize, Serialize};

pub const TWIPS_PER_MM: f64 = 1440.0 / 25.4;

pub fn twips_to_mm(value: f64) -> f64 {
    value / TWIPS_PER_MM
}

// ---------------------------------------------------------------------------
// Normalized layout
// ---------------------------------------------------------------------------

/// A complete layout in page-absolute, top-based millimetres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutDoc {
    pub page_width_mm: f64,
    pub page_height_mm: f64,
    pub pages: Vec<LayoutPage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutPage {
    pub width_mm: f64,
    pub height_mm: f64,
    pub ops: Vec<LayoutOp>,
}

/// One normalized drawing operation. Text carries the drawn run start
/// (`anchor_x`) and baseline (`baseline_y`) so centre/right aligned text is
/// compared by where the glyphs start, not by its source frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LayoutOp {
    Text {
        text: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        anchor_x: f64,
        baseline_y: f64,
        font_family: String,
        font_size: f64,
        bold: bool,
        italic: bool,
        color: String,
        rotation: f64,
    },
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        fill: Option<String>,
        stroke: Option<String>,
    },
    Ellipse {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        fill: Option<String>,
        stroke: Option<String>,
    },
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        width: f64,
        color: String,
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
    },
}

impl LayoutOp {
    fn is_text(&self) -> bool {
        matches!(self, LayoutOp::Text { .. })
    }

    fn kind_tag(&self) -> &'static str {
        match self {
            LayoutOp::Text { .. } => "text",
            LayoutOp::Rect { .. } | LayoutOp::Path { .. } => "box",
            LayoutOp::Ellipse { .. } => "ellipse",
            LayoutOp::Line { .. } => "line",
            LayoutOp::Image { .. } => "image",
            LayoutOp::Polygon { .. } => "polygon",
        }
    }

    fn bbox(&self) -> (f64, f64, f64, f64) {
        match self {
            LayoutOp::Text {
                x,
                y,
                width,
                height,
                ..
            }
            | LayoutOp::Rect {
                x,
                y,
                width,
                height,
                ..
            }
            | LayoutOp::Ellipse {
                x,
                y,
                width,
                height,
                ..
            }
            | LayoutOp::Image {
                x,
                y,
                width,
                height,
                ..
            }
            | LayoutOp::Path {
                x,
                y,
                width,
                height,
                ..
            } => (*x, *y, *width, *height),
            LayoutOp::Line { x1, y1, x2, y2, .. } => {
                (x1.min(*x2), y1.min(*y2), (x2 - x1).abs(), (y2 - y1).abs())
            }
            LayoutOp::Polygon { points, .. } => {
                let min_x = points.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
                let min_y = points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
                let max_x = points
                    .iter()
                    .map(|p| p[0])
                    .fold(f64::NEG_INFINITY, f64::max);
                let max_y = points
                    .iter()
                    .map(|p| p[1])
                    .fold(f64::NEG_INFINITY, f64::max);
                if points.is_empty() {
                    (0.0, 0.0, 0.0, 0.0)
                } else {
                    (min_x, min_y, max_x - min_x, max_y - min_y)
                }
            }
        }
    }
}

fn font_class(family: &str) -> &'static str {
    let lower = family.to_ascii_lowercase();
    if lower.contains("courier")
        || lower.contains("consolas")
        || lower.contains("mono")
        || lower.contains("lucida console")
    {
        "mono"
    } else if lower.contains("times")
        || lower.contains("georgia")
        || lower.contains("cambria")
        || lower.contains("garamond")
        || lower.contains("serif")
    {
        "serif"
    } else {
        "sans"
    }
}

fn normalize_color(color: &str) -> String {
    let trimmed = color.trim().to_ascii_lowercase();
    if trimmed.starts_with('#') {
        trimmed
    } else {
        trimmed.to_string()
    }
}

fn clean_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn push_text_op(ops: &mut Vec<LayoutOp>, op: LayoutOp) {
    if let LayoutOp::Text { text, .. } = &op
        && clean_text(text).is_empty()
    {
        return;
    }
    ops.push(op);
}

/// Splits a filled/stroked rectangle into a fill-only rect plus four border
/// line segments, so rpt-rs `Rect` strokes and the runtime's border `Line`
/// ops normalize to the same primitives.
#[allow(clippy::too_many_arguments)]
fn push_rect_with_stroke(
    ops: &mut Vec<LayoutOp>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    fill: Option<String>,
    stroke: Option<String>,
    stroke_width: Option<f64>,
) {
    if let Some(fill) = fill {
        ops.push(LayoutOp::Rect {
            x,
            y,
            width,
            height,
            fill: Some(fill),
            stroke: None,
        });
    }
    if let Some(stroke) = stroke {
        let line_width = stroke_width.unwrap_or(0.2);
        ops.push(LayoutOp::Line {
            x1: x,
            y1: y,
            x2: x + width,
            y2: y,
            width: line_width,
            color: stroke.clone(),
        });
        ops.push(LayoutOp::Line {
            x1: x + width,
            y1: y,
            x2: x + width,
            y2: y + height,
            width: line_width,
            color: stroke.clone(),
        });
        ops.push(LayoutOp::Line {
            x1: x + width,
            y1: y + height,
            x2: x,
            y2: y + height,
            width: line_width,
            color: stroke.clone(),
        });
        ops.push(LayoutOp::Line {
            x1: x,
            y1: y + height,
            x2: x,
            y2: y,
            width: line_width,
            color: stroke,
        });
    }
}

fn face_for(family: &str, bold: bool, italic: bool) -> rpt_runtime_core::afm::Face {
    use rpt_runtime_core::afm::Face;
    match (font_class(family), bold, italic) {
        ("mono", true, true) => Face::CourierBoldOblique,
        ("mono", true, false) => Face::CourierBold,
        ("mono", false, true) => Face::CourierOblique,
        ("mono", false, false) => Face::Courier,
        ("serif", true, true) => Face::TimesBoldItalic,
        ("serif", true, false) => Face::TimesBold,
        ("serif", false, true) => Face::TimesItalic,
        ("serif", false, false) => Face::TimesRoman,
        (_, true, true) => Face::HelveticaBoldOblique,
        (_, true, false) => Face::HelveticaBold,
        (_, false, true) => Face::HelveticaOblique,
        _ => Face::Helvetica,
    }
}

fn afm_text_width_pt(family: &str, bold: bool, italic: bool, size_pt: f64, text: &str) -> f64 {
    let face = face_for(family, bold, italic);
    let bytes = rpt_runtime_core::pdf::encode_winansi(text).bytes;
    rpt_runtime_core::afm::string_width(face, &bytes, size_pt, 0.0)
}

/// Coalesces the runtime's word-level text operations into visual lines so
/// they compare 1:1 with rpt-rs's line-level `TextRun`s. Adjacent words on the
/// same baseline with the same style and a normal word gap join with a space;
/// separate columns (large gap) stay separate.
fn coalesce_text_ops(ops: Vec<LayoutOp>) -> Vec<LayoutOp> {
    let mut texts: Vec<LayoutOp> = Vec::new();
    let mut others: Vec<LayoutOp> = Vec::new();
    for op in ops {
        if op.is_text() {
            texts.push(op);
        } else {
            others.push(op);
        }
    }
    texts.sort_by(|a, b| {
        let (ax, ay) = match a {
            LayoutOp::Text {
                anchor_x,
                baseline_y,
                ..
            } => (*anchor_x, *baseline_y),
            _ => (0.0, 0.0),
        };
        let (bx, by) = match b {
            LayoutOp::Text {
                anchor_x,
                baseline_y,
                ..
            } => (*anchor_x, *baseline_y),
            _ => (0.0, 0.0),
        };
        ay.partial_cmp(&by)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(ax.partial_cmp(&bx).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut merged: Vec<LayoutOp> = Vec::new();
    for op in texts {
        let LayoutOp::Text {
            text,
            x,
            y,
            width,
            height,
            anchor_x,
            baseline_y,
            font_family,
            font_size,
            bold,
            italic,
            color,
            rotation,
        } = op
        else {
            continue;
        };
        let mut did_merge = false;
        if let Some(LayoutOp::Text {
            text: prev_text,
            x: prev_x,
            y: prev_y,
            width: prev_width,
            height: prev_height,
            anchor_x: _,
            baseline_y: prev_baseline,
            font_family: prev_family,
            font_size: prev_size,
            bold: prev_bold,
            italic: prev_italic,
            color: prev_color,
            rotation: prev_rotation,
        }) = merged.last_mut()
        {
            let prev_right = *prev_x + *prev_width;
            let gap = anchor_x - prev_right;
            let same_style = (*prev_baseline - baseline_y).abs() <= 0.35
                && (*prev_size - font_size).abs() <= 0.05
                && *prev_bold == bold
                && *prev_italic == italic
                && normalize_color(prev_color) == normalize_color(&color)
                && font_class(prev_family) == font_class(&font_family)
                && (*prev_rotation - rotation).abs() <= 1.0;
            // A word gap inside one text run is exactly one space advance
            // (font-dependent); separate text objects can sit closer than a
            // couple of spaces but not closer than ~1.1 spaces. Using the
            // space advance keeps "COSTO MEDIO" + "GIACENZA" (separate
            // header labels, gap 1.19 mm at 9 pt) apart while still joining
            // the runtime's word-level runs of one text object.
            let space_factor = match font_class(prev_family.as_str()) {
                "serif" => 0.25,
                "mono" => 0.6,
                _ => 0.278,
            };
            let space_mm = space_factor * *prev_size * 25.4 / 72.0;
            let max_gap = space_mm * 1.1 + 0.05;
            if same_style && gap >= -0.75 && gap <= max_gap {
                if gap > 0.08 {
                    prev_text.push(' ');
                }
                prev_text.push_str(&text);
                let new_right = anchor_x + width;
                *prev_x = (*prev_x).min(x);
                *prev_y = (*prev_y).min(y);
                *prev_width = new_right - *prev_x;
                *prev_height = prev_height.max(height);
                did_merge = true;
            }
        }
        if !did_merge {
            merged.push(LayoutOp::Text {
                text,
                x,
                y,
                width,
                height,
                anchor_x,
                baseline_y,
                font_family,
                font_size,
                bold,
                italic,
                color,
                rotation,
            });
        }
    }
    others.extend(merged);
    others
}

// ---------------------------------------------------------------------------
// Converters
// ---------------------------------------------------------------------------

/// Normalizes the rpt-rs Page IR (`PagedDocument`, twips, printable-relative)
/// into the shared millimetre layout.
pub fn from_rpt_rs(doc: &PagedDocument) -> LayoutDoc {
    let mut pages = Vec::with_capacity(doc.pages.len());
    for page in &doc.pages {
        let origin_x = twips_to_mm(page.origin.x.0 as f64);
        let origin_y = twips_to_mm(page.origin.y.0 as f64);
        let mut ops = Vec::new();
        for draw in &page.ops {
            match draw {
                DrawOp::Text(run) => {
                    let bounds = run.bounds;
                    let left = twips_to_mm(bounds.left.0 as f64) + origin_x;
                    let top = twips_to_mm(bounds.top.0 as f64) + origin_y;
                    let width = twips_to_mm(bounds.width.0 as f64);
                    let height = twips_to_mm(bounds.height.0 as f64);
                    // The drawn run start uses the same AFM advance model the
                    // rpt-studio runtime draws with, so centre/right aligned
                    // text compares by where the glyphs actually start.
                    let advance_pt = afm_text_width_pt(
                        &run.font.family,
                        run.font.bold,
                        run.font.italic,
                        f64::from(run.font.size_pt),
                        &run.text,
                    );
                    let advance_twips = advance_pt * 20.0;
                    let anchor_twips = match run.align {
                        TextAlign::Left | TextAlign::Justified => bounds.left.0 as f64,
                        TextAlign::Center => {
                            bounds.left.0 as f64 + (bounds.width.0 as f64 - advance_twips) / 2.0
                        }
                        TextAlign::Right => {
                            bounds.left.0 as f64 + bounds.width.0 as f64 - advance_twips
                        }
                    };
                    let anchor_x = twips_to_mm(anchor_twips) + origin_x;
                    let face = face_for(&run.font.family, run.font.bold, run.font.italic);
                    let baseline_twips =
                        bounds.top.0 as f64 + face.ascent() * f64::from(run.font.size_pt) * 20.0;
                    let baseline_y = twips_to_mm(baseline_twips) + origin_y;
                    push_text_op(
                        &mut ops,
                        LayoutOp::Text {
                            text: run.text.clone(),
                            x: left,
                            y: top,
                            width,
                            height,
                            anchor_x,
                            baseline_y,
                            font_family: run.font.family.clone(),
                            font_size: run.font.size_pt as f64,
                            bold: run.font.bold,
                            italic: run.font.italic,
                            color: normalize_color(&run.color.to_hex()),
                            rotation: f64::from(run.rotation),
                        },
                    );
                }
                DrawOp::Rect(rect) => {
                    let b = rect.bounds;
                    push_rect_with_stroke(
                        &mut ops,
                        twips_to_mm(b.left.0 as f64) + origin_x,
                        twips_to_mm(b.top.0 as f64) + origin_y,
                        twips_to_mm(b.width.0 as f64),
                        twips_to_mm(b.height.0 as f64),
                        rect.fill
                            .as_ref()
                            .map(|f| normalize_color(&f.representative_color().to_hex())),
                        rect.stroke.map(|s| normalize_color(&s.color.to_hex())),
                        rect.stroke.map(|s| twips_to_mm(s.width.0 as f64)),
                    );
                }
                DrawOp::Ellipse(ellipse) => {
                    let b = ellipse.bounds;
                    ops.push(LayoutOp::Ellipse {
                        x: twips_to_mm(b.left.0 as f64) + origin_x,
                        y: twips_to_mm(b.top.0 as f64) + origin_y,
                        width: twips_to_mm(b.width.0 as f64),
                        height: twips_to_mm(b.height.0 as f64),
                        fill: ellipse
                            .fill
                            .as_ref()
                            .map(|f| normalize_color(&f.representative_color().to_hex())),
                        stroke: ellipse.stroke.map(|s| normalize_color(&s.color.to_hex())),
                    });
                }
                DrawOp::Line(line) => {
                    ops.push(LayoutOp::Line {
                        x1: twips_to_mm(line.from.x.0 as f64) + origin_x,
                        y1: twips_to_mm(line.from.y.0 as f64) + origin_y,
                        x2: twips_to_mm(line.to.x.0 as f64) + origin_x,
                        y2: twips_to_mm(line.to.y.0 as f64) + origin_y,
                        width: twips_to_mm(line.stroke.width.0 as f64),
                        color: normalize_color(&line.stroke.color.to_hex()),
                    });
                }
                DrawOp::Polygon(polygon) => {
                    let color = polygon
                        .fill
                        .as_ref()
                        .map(|f| f.representative_color().to_hex())
                        .or_else(|| polygon.stroke.map(|s| s.color.to_hex()))
                        .unwrap_or_else(|| "#000000".to_string());
                    ops.push(LayoutOp::Polygon {
                        points: polygon
                            .points
                            .iter()
                            .map(|p| {
                                [
                                    twips_to_mm(p.x.0 as f64) + origin_x,
                                    twips_to_mm(p.y.0 as f64) + origin_y,
                                ]
                            })
                            .collect(),
                        color: normalize_color(&color),
                    });
                }
                DrawOp::Image(image) => {
                    let b = image.bounds;
                    ops.push(LayoutOp::Image {
                        x: twips_to_mm(b.left.0 as f64) + origin_x,
                        y: twips_to_mm(b.top.0 as f64) + origin_y,
                        width: twips_to_mm(b.width.0 as f64),
                        height: twips_to_mm(b.height.0 as f64),
                        image: image.image_id.clone(),
                    });
                }
            }
        }
        pages.push(LayoutPage {
            width_mm: twips_to_mm(page.size.width.0 as f64),
            height_mm: twips_to_mm(page.size.height.0 as f64),
            ops,
        });
    }
    LayoutDoc {
        page_width_mm: pages.first().map(|p| p.width_mm).unwrap_or(0.0),
        page_height_mm: pages.first().map(|p| p.height_mm).unwrap_or(0.0),
        pages,
    }
}

/// Normalizes the rpt-studio runtime layout snapshot into the shared layout.
pub fn from_studio(snapshot: &LayoutSnapshot) -> LayoutDoc {
    let pages = snapshot
        .pages
        .iter()
        .map(|page| {
            let mut ops = Vec::with_capacity(page.ops.len());
            for op in &page.ops {
                match op {
                    SnapshotOp::Text {
                        x,
                        y,
                        width,
                        height,
                        baseline,
                        text,
                        font_family,
                        font_size,
                        bold,
                        italic,
                        color,
                        rotation,
                        ..
                    } => push_text_op(
                        &mut ops,
                        LayoutOp::Text {
                            text: text.clone(),
                            x: *x,
                            y: *y,
                            width: *width,
                            height: *height,
                            anchor_x: *x,
                            baseline_y: *baseline,
                            font_family: font_family.clone(),
                            font_size: *font_size,
                            bold: *bold,
                            italic: *italic,
                            color: normalize_color(color),
                            rotation: *rotation,
                        },
                    ),
                    SnapshotOp::Rect {
                        x,
                        y,
                        width,
                        height,
                        fill,
                        stroke,
                        stroke_width,
                    } => push_rect_with_stroke(
                        &mut ops,
                        *x,
                        *y,
                        *width,
                        *height,
                        fill.as_deref().map(normalize_color),
                        stroke.as_deref().map(normalize_color),
                        *stroke_width,
                    ),
                    SnapshotOp::Line {
                        x1,
                        y1,
                        x2,
                        y2,
                        width,
                        color,
                        ..
                    } => ops.push(LayoutOp::Line {
                        x1: *x1,
                        y1: *y1,
                        x2: *x2,
                        y2: *y2,
                        width: *width,
                        color: normalize_color(color),
                    }),
                    SnapshotOp::Image {
                        x,
                        y,
                        width,
                        height,
                        image,
                    } => ops.push(LayoutOp::Image {
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                        image: image.clone(),
                    }),
                    SnapshotOp::Polygon { points, color } => ops.push(LayoutOp::Polygon {
                        points: points.clone(),
                        color: normalize_color(color),
                    }),
                    SnapshotOp::Path {
                        x,
                        y,
                        width,
                        height,
                        fill,
                        stroke,
                        stroke_width,
                    } => push_rect_with_stroke(
                        &mut ops,
                        *x,
                        *y,
                        *width,
                        *height,
                        fill.as_deref().map(normalize_color),
                        stroke.as_deref().map(normalize_color),
                        *stroke_width,
                    ),
                }
            }
            LayoutPage {
                width_mm: page.width_mm,
                height_mm: page.height_mm,
                ops: coalesce_text_ops(ops),
            }
        })
        .collect::<Vec<_>>();
    LayoutDoc {
        page_width_mm: snapshot.page_width_mm,
        page_height_mm: snapshot.page_height_mm,
        pages,
    }
}

// ---------------------------------------------------------------------------
// Comparison
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareOptions {
    /// Maximum anchor/baseline delta that still counts as the same position.
    pub position_tolerance_mm: f64,
    /// Maximum font size delta (pt) before a style mismatch is recorded.
    pub font_size_tolerance_pt: f64,
    /// Minimum intersection-over-union for a geometry pair to match.
    pub geometry_iou_min: f64,
    /// IoU below this (but above `geometry_iou_min`) records a geometry change.
    pub geometry_iou_strict: f64,
    /// Maximum distance for fuzzy text matches (exact text can match anywhere
    /// on the page so a moved label is reported as moved, not missing+extra).
    pub fuzzy_text_distance_mm: f64,
}

impl Default for CompareOptions {
    fn default() -> Self {
        Self {
            position_tolerance_mm: 1.5,
            font_size_tolerance_pt: 0.75,
            geometry_iou_min: 0.35,
            geometry_iou_strict: 0.8,
            fuzzy_text_distance_mm: 15.0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefectCounts {
    pub out_of_page: usize,
    pub text_overlaps: usize,
}

impl DefectCounts {
    pub fn total(&self) -> usize {
        self.out_of_page + self.text_overlaps
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParityMetrics {
    pub original_texts: usize,
    pub converted_texts: usize,
    pub matched_texts: usize,
    pub exact_texts: usize,
    pub missing_texts: usize,
    pub extra_texts: usize,
    pub moved_texts: usize,
    pub style_mismatches: usize,
    pub original_geometry: usize,
    pub converted_geometry: usize,
    pub matched_geometry: usize,
    pub changed_geometry: usize,
    pub missing_geometry: usize,
    pub extra_geometry: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "issue", rename_all = "camelCase")]
pub enum ParityIssue {
    MissingText {
        page: usize,
        text: String,
        x: f64,
        y: f64,
    },
    ExtraText {
        page: usize,
        text: String,
        x: f64,
        y: f64,
    },
    MovedText {
        page: usize,
        text: String,
        dx_mm: f64,
        dy_mm: f64,
    },
    TextStyle {
        page: usize,
        text: String,
        detail: String,
    },
    MissingGeometry {
        page: usize,
        kind: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    ExtraGeometry {
        page: usize,
        kind: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    GeometryChanged {
        page: usize,
        kind: String,
        iou: f64,
        dx_mm: f64,
        dy_mm: f64,
        dw_mm: f64,
        dh_mm: f64,
    },
    GeometryStyle {
        page: usize,
        kind: String,
        detail: String,
    },
    PageCount {
        original: usize,
        converted: usize,
    },
    PageSize {
        page: usize,
        original: [f64; 2],
        converted: [f64; 2],
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParityComparison {
    pub score: f64,
    pub precision: f64,
    pub recall: f64,
    pub verdict: String,
    pub metrics: ParityMetrics,
    pub issues: Vec<ParityIssue>,
    pub issue_count: usize,
    pub original_defects: DefectCounts,
    pub converted_defects: DefectCounts,
}

fn text_similarity(a: &str, b: &str) -> f64 {
    let a = clean_text(a);
    let b = clean_text(b);
    if a == b {
        return 1.0;
    }
    if a.eq_ignore_ascii_case(&b) {
        return 0.97;
    }
    let a_lower = a.to_lowercase();
    let b_lower = b.to_lowercase();
    if a_lower == b_lower {
        return 0.95;
    }
    if a_lower.is_empty() || b_lower.is_empty() {
        return 0.0;
    }
    let a_tokens: std::collections::BTreeSet<&str> = a_lower.split(' ').collect();
    let b_tokens: std::collections::BTreeSet<&str> = b_lower.split(' ').collect();
    let inter = a_tokens.intersection(&b_tokens).count() as f64;
    let union = a_tokens.union(&b_tokens).count() as f64;
    if union == 0.0 {
        return 0.0;
    }
    let jaccard = inter / union;
    // A field placeholder rendered with a slightly different value is still a
    // match if the bulk of the label is shared; pure token overlap is capped so
    // unrelated labels with a common word never match.
    if jaccard >= 0.5 {
        jaccard
    } else if a_lower.contains(&b_lower) || b_lower.contains(&a_lower) {
        0.75
    } else {
        jaccard * 0.5
    }
}

fn bbox_iou(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> f64 {
    let (ax, ay, aw, ah) = a;
    let (bx, by, bw, bh) = b;
    let left = ax.max(bx);
    let top = ay.max(by);
    let right = (ax + aw).min(bx + bw);
    let bottom = (ay + ah).min(by + bh);
    let iw = (right - left).max(0.0);
    let ih = (bottom - top).max(0.0);
    let inter = iw * ih;
    let area_a = aw.max(0.0) * ah.max(0.0);
    let area_b = bw.max(0.0) * bh.max(0.0);
    let union = area_a + area_b - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}

/// Maximum endpoint distance between two line segments under either endpoint
/// orientation (the smaller is returned).
fn line_endpoint_distance(a: &LayoutOp, b: &LayoutOp) -> Option<f64> {
    let (
        LayoutOp::Line {
            x1: ax1,
            y1: ay1,
            x2: ax2,
            y2: ay2,
            ..
        },
        LayoutOp::Line {
            x1: bx1,
            y1: by1,
            x2: bx2,
            y2: by2,
            ..
        },
    ) = (a, b)
    else {
        return None;
    };
    let direct = ((ax1 - bx1).powi(2) + (ay1 - by1).powi(2))
        .sqrt()
        .max(((ax2 - bx2).powi(2) + (ay2 - by2).powi(2)).sqrt());
    let reversed = ((ax1 - bx2).powi(2) + (ay1 - by2).powi(2))
        .sqrt()
        .max(((ax2 - bx1).powi(2) + (ay2 - by1).powi(2)).sqrt());
    Some(direct.min(reversed))
}

fn bbox_intersection_area(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> f64 {
    let (ax, ay, aw, ah) = a;
    let (bx, by, bw, bh) = b;
    let left = ax.max(bx);
    let top = ay.max(by);
    let right = (ax + aw).min(bx + bw);
    let bottom = (ay + ah).min(by + bh);
    (right - left).max(0.0) * (bottom - top).max(0.0)
}

/// Counts layout quality defects in one normalized document.
pub fn quality_defects(doc: &LayoutDoc) -> DefectCounts {
    let mut counts = DefectCounts::default();
    for page in &doc.pages {
        let mut text_boxes: Vec<(f64, f64, f64, f64)> = Vec::new();
        for op in &page.ops {
            let (x, y, w, h) = op.bbox();
            if x < -1.0 || y < -1.0 || x + w > page.width_mm + 1.0 || y + h > page.height_mm + 1.0 {
                counts.out_of_page += 1;
            }
            if op.is_text() && !matches!(op, LayoutOp::Text { rotation, .. } if *rotation != 0.0) {
                text_boxes.push((x, y, w, h));
            }
        }
        for i in 0..text_boxes.len() {
            for j in (i + 1)..text_boxes.len() {
                let a = text_boxes[i];
                let b = text_boxes[j];
                let inter = bbox_intersection_area(a, b);
                if inter <= 0.0 {
                    continue;
                }
                let area_a = a.2.max(0.0) * a.3.max(0.0);
                let area_b = b.2.max(0.0) * b.3.max(0.0);
                let smaller = area_a.min(area_b);
                if smaller > 0.0 && inter / smaller > 0.35 {
                    counts.text_overlaps += 1;
                }
            }
        }
    }
    counts
}

/// Compares the original layout with the converted layout.
pub fn compare(
    original: &LayoutDoc,
    converted: &LayoutDoc,
    options: &CompareOptions,
) -> ParityComparison {
    let mut metrics = ParityMetrics::default();
    let mut issues = Vec::new();
    let original_defects = quality_defects(original);
    let converted_defects = quality_defects(converted);

    if original.pages.len() != converted.pages.len() {
        issues.push(ParityIssue::PageCount {
            original: original.pages.len(),
            converted: converted.pages.len(),
        });
    }

    let page_count = original.pages.len().max(converted.pages.len());
    let mut original_text_weight = 0.0;
    let mut converted_text_weight = 0.0;
    let mut matched_text_weight = 0.0;
    let mut original_geom_weight = 0.0;
    let mut converted_geom_weight = 0.0;
    let mut matched_geom_weight = 0.0;

    for page_index in 0..page_count {
        let orig_page = original.pages.get(page_index);
        let conv_page = converted.pages.get(page_index);
        if let (Some(o), Some(c)) = (orig_page, conv_page) {
            let size_delta = (o.width_mm - c.width_mm)
                .abs()
                .max((o.height_mm - c.height_mm).abs());
            if size_delta > 0.5 {
                issues.push(ParityIssue::PageSize {
                    page: page_index + 1,
                    original: [o.width_mm, o.height_mm],
                    converted: [c.width_mm, c.height_mm],
                });
            }
        }

        let orig_texts: Vec<&LayoutOp> = orig_page
            .map(|p| p.ops.iter().filter(|op| op.is_text()).collect())
            .unwrap_or_default();
        let conv_texts: Vec<&LayoutOp> = conv_page
            .map(|p| p.ops.iter().filter(|op| op.is_text()).collect())
            .unwrap_or_default();
        metrics.original_texts += orig_texts.len();
        metrics.converted_texts += conv_texts.len();
        original_text_weight += orig_texts.len() as f64;
        converted_text_weight += conv_texts.len() as f64;

        // Candidate text pairs: (score, orig_index, conv_index, similarity, distance).
        let mut candidates: Vec<(f64, usize, usize, f64, f64)> = Vec::new();
        for (oi, o) in orig_texts.iter().enumerate() {
            let LayoutOp::Text {
                text: o_text,
                anchor_x: o_x,
                baseline_y: o_y,
                ..
            } = o
            else {
                continue;
            };
            for (ci, c) in conv_texts.iter().enumerate() {
                let LayoutOp::Text {
                    text: c_text,
                    anchor_x: c_x,
                    baseline_y: c_y,
                    ..
                } = c
                else {
                    continue;
                };
                let sim = text_similarity(o_text, c_text);
                if sim < 0.5 {
                    continue;
                }
                let dist = ((o_x - c_x).powi(2) + (o_y - c_y).powi(2)).sqrt();
                if sim < 1.0 && dist > options.fuzzy_text_distance_mm {
                    continue;
                }
                let score = sim * 1000.0 - dist;
                candidates.push((score, oi, ci, sim, dist));
            }
        }
        candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut orig_used = vec![false; orig_texts.len()];
        let mut conv_used = vec![false; conv_texts.len()];
        let mut matched_pairs: Vec<(usize, usize, f64)> = Vec::new();
        for (_, oi, ci, sim, _) in candidates {
            if orig_used[oi] || conv_used[ci] {
                continue;
            }
            orig_used[oi] = true;
            conv_used[ci] = true;
            matched_pairs.push((oi, ci, sim));
        }
        metrics.matched_texts += matched_pairs.len();
        for (oi, ci, sim) in &matched_pairs {
            let o = orig_texts[*oi];
            let c = conv_texts[*ci];
            let LayoutOp::Text {
                text: o_text,
                x: o_left,
                width: o_width,
                anchor_x: o_x,
                baseline_y: o_y,
                font_family: o_family,
                font_size: o_size,
                bold: o_bold,
                italic: o_italic,
                color: o_color,
                rotation: o_rotation,
                ..
            } = o
            else {
                continue;
            };
            let LayoutOp::Text {
                anchor_x: c_x,
                width: c_width,
                baseline_y: c_y,
                font_family: c_family,
                font_size: c_size,
                bold: c_bold,
                italic: c_italic,
                color: c_color,
                rotation: c_rotation,
                ..
            } = c
            else {
                continue;
            };
            // Font metric models differ slightly (rpt-rs's ApproxLayout vs the
            // runtime's AFM advances). For a tab-expanded right-aligned run
            // rpt-rs resets `align` to Left and anchors the segment from its
            // approximate advance; when the glyphs' right edge still matches,
            // this is an alignment-only metric drift, not a moved label.
            let dx_anchor = o_x - c_x;
            let dx_right = (o_left + o_width) - (c_x + c_width);
            let dx = if dx_anchor.abs() > options.position_tolerance_mm
                && dx_right.abs() < dx_anchor.abs()
            {
                dx_right
            } else {
                dx_anchor
            };
            let dy = o_y - c_y;
            let dist = (dx * dx + dy * dy).sqrt();
            let mut style_details: Vec<String> = Vec::new();
            if (o_size - c_size).abs() > options.font_size_tolerance_pt {
                style_details.push(format!("font size {:.2}pt -> {:.2}pt", o_size, c_size));
            }
            if o_bold != c_bold {
                style_details.push(format!("bold {o_bold} -> {c_bold}"));
            }
            if o_italic != c_italic {
                style_details.push(format!("italic {o_italic} -> {c_italic}"));
            }
            if normalize_color(o_color) != normalize_color(c_color) {
                style_details.push(format!("color {o_color} -> {c_color}"));
            }
            if font_class(o_family) != font_class(c_family) {
                style_details.push(format!("font {o_family} -> {c_family}"));
            }
            if (o_rotation - c_rotation).abs() > 1.0 {
                style_details.push(format!("rotation {o_rotation:.0} -> {c_rotation:.0}"));
            }
            let moved = dist > options.position_tolerance_mm;
            let style_ok = style_details.is_empty();
            if moved {
                metrics.moved_texts += 1;
                issues.push(ParityIssue::MovedText {
                    page: page_index + 1,
                    text: o_text.clone(),
                    dx_mm: round3(dx),
                    dy_mm: round3(dy),
                });
            }
            if !style_ok {
                metrics.style_mismatches += 1;
                issues.push(ParityIssue::TextStyle {
                    page: page_index + 1,
                    text: o_text.clone(),
                    detail: style_details.join(", "),
                });
            }
            if *sim >= 0.999 && !moved && style_ok {
                metrics.exact_texts += 1;
                matched_text_weight += 1.0;
            } else {
                matched_text_weight += 0.5;
            }
        }
        for (oi, o) in orig_texts.iter().enumerate() {
            if orig_used[oi] {
                continue;
            }
            let LayoutOp::Text {
                text,
                anchor_x,
                baseline_y,
                ..
            } = o
            else {
                continue;
            };
            metrics.missing_texts += 1;
            issues.push(ParityIssue::MissingText {
                page: page_index + 1,
                text: text.clone(),
                x: round3(*anchor_x),
                y: round3(*baseline_y),
            });
        }
        for (ci, c) in conv_texts.iter().enumerate() {
            if conv_used[ci] {
                continue;
            }
            let LayoutOp::Text {
                text,
                anchor_x,
                baseline_y,
                ..
            } = c
            else {
                continue;
            };
            metrics.extra_texts += 1;
            issues.push(ParityIssue::ExtraText {
                page: page_index + 1,
                text: text.clone(),
                x: round3(*anchor_x),
                y: round3(*baseline_y),
            });
        }

        // Geometry matching (everything that is not text).
        let orig_geom: Vec<&LayoutOp> = orig_page
            .map(|p| p.ops.iter().filter(|op| !op.is_text()).collect())
            .unwrap_or_default();
        let conv_geom: Vec<&LayoutOp> = conv_page
            .map(|p| p.ops.iter().filter(|op| !op.is_text()).collect())
            .unwrap_or_default();
        metrics.original_geometry += orig_geom.len();
        metrics.converted_geometry += conv_geom.len();
        original_geom_weight += orig_geom.len() as f64 * 0.5;
        converted_geom_weight += conv_geom.len() as f64 * 0.5;

        let mut geom_candidates: Vec<(f64, usize, usize, f64)> = Vec::new();
        for (oi, o) in orig_geom.iter().enumerate() {
            let ob = o.bbox();
            let oc = (ob.0 + ob.2 / 2.0, ob.1 + ob.3 / 2.0);
            for (ci, c) in conv_geom.iter().enumerate() {
                if o.kind_tag() != c.kind_tag() {
                    continue;
                }
                let cb = c.bbox();
                let cc = (cb.0 + cb.2 / 2.0, cb.1 + cb.3 / 2.0);
                let iou = bbox_iou(ob, cb);
                let center_dist = ((oc.0 - cc.0).powi(2) + (oc.1 - cc.1).powi(2)).sqrt();
                let size_delta = (ob.2 - cb.2).abs().max((ob.3 - cb.3).abs());
                if let Some(distance) = line_endpoint_distance(o, c) {
                    // A zero-height/zero-width line has zero bbox area, so IoU
                    // is meaningless: compare the segment endpoints instead.
                    let width_ok = match (o, c) {
                        (LayoutOp::Line { width: ow, .. }, LayoutOp::Line { width: cw, .. }) => {
                            (ow - cw).abs() <= 1.0
                        }
                        _ => true,
                    };
                    if distance <= 3.0 && width_ok {
                        let score = 100.0 - distance * 10.0;
                        geom_candidates.push((
                            score,
                            oi,
                            ci,
                            if distance <= 0.5 { 1.0 } else { 0.0 },
                        ));
                    }
                    continue;
                }
                let eligible =
                    iou >= options.geometry_iou_min || (center_dist <= 2.0 && size_delta <= 3.0);
                if !eligible {
                    continue;
                }
                let score = iou * 100.0 - center_dist;
                geom_candidates.push((score, oi, ci, iou));
            }
        }
        geom_candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut orig_geom_used = vec![false; orig_geom.len()];
        let mut conv_geom_used = vec![false; conv_geom.len()];
        for (_, oi, ci, iou) in geom_candidates {
            if orig_geom_used[oi] || conv_geom_used[ci] {
                continue;
            }
            orig_geom_used[oi] = true;
            conv_geom_used[ci] = true;
            metrics.matched_geometry += 1;
            let o = orig_geom[oi];
            let c = conv_geom[ci];
            let ob = o.bbox();
            let cb = c.bbox();
            let dx = ob.0 - cb.0;
            let dy = ob.1 - cb.1;
            let dw = ob.2 - cb.2;
            let dh = ob.3 - cb.3;
            let (changed, reported_iou) = if let Some(distance) = line_endpoint_distance(o, c) {
                (
                    distance > options.position_tolerance_mm,
                    if distance <= options.position_tolerance_mm {
                        1.0
                    } else {
                        0.0
                    },
                )
            } else {
                (
                    iou < options.geometry_iou_strict
                        || dx.abs() > options.position_tolerance_mm
                        || dy.abs() > options.position_tolerance_mm
                        || dw.abs() > options.position_tolerance_mm
                        || dh.abs() > options.position_tolerance_mm,
                    iou,
                )
            };
            if changed {
                metrics.changed_geometry += 1;
                issues.push(ParityIssue::GeometryChanged {
                    page: page_index + 1,
                    kind: o.kind_tag().to_string(),
                    iou: round3(reported_iou),
                    dx_mm: round3(dx),
                    dy_mm: round3(dy),
                    dw_mm: round3(dw),
                    dh_mm: round3(dh),
                });
            }
            let mut style_details = Vec::new();
            match (o, c) {
                (
                    LayoutOp::Rect {
                        fill: of,
                        stroke: os,
                        ..
                    },
                    LayoutOp::Rect {
                        fill: cf,
                        stroke: cs,
                        ..
                    },
                )
                | (
                    LayoutOp::Ellipse {
                        fill: of,
                        stroke: os,
                        ..
                    },
                    LayoutOp::Ellipse {
                        fill: cf,
                        stroke: cs,
                        ..
                    },
                )
                | (
                    LayoutOp::Path {
                        fill: of,
                        stroke: os,
                        ..
                    },
                    LayoutOp::Path {
                        fill: cf,
                        stroke: cs,
                        ..
                    },
                ) => {
                    if let (Some(of), Some(cf)) = (of, cf)
                        && normalize_color(of) != normalize_color(cf)
                    {
                        style_details.push(format!("fill {of} -> {cf}"));
                    }
                    if let (Some(os), Some(cs)) = (os, cs)
                        && normalize_color(os) != normalize_color(cs)
                    {
                        style_details.push(format!("stroke {os} -> {cs}"));
                    }
                }
                (
                    LayoutOp::Line {
                        color: oc,
                        width: ow,
                        ..
                    },
                    LayoutOp::Line {
                        color: cc,
                        width: cw,
                        ..
                    },
                ) => {
                    if normalize_color(oc) != normalize_color(cc) {
                        style_details.push(format!("line color {oc} -> {cc}"));
                    }
                    if (ow - cw).abs() > 0.5 {
                        style_details.push(format!("line width {ow:.2} -> {cw:.2} mm"));
                    }
                }
                _ => {}
            }
            if !style_details.is_empty() {
                metrics.style_mismatches += 1;
                issues.push(ParityIssue::GeometryStyle {
                    page: page_index + 1,
                    kind: o.kind_tag().to_string(),
                    detail: style_details.join(", "),
                });
            }
            matched_geom_weight += if changed || !style_details.is_empty() {
                0.25
            } else {
                0.5
            };
        }
        for (oi, o) in orig_geom.iter().enumerate() {
            if orig_geom_used[oi] {
                continue;
            }
            let b = o.bbox();
            metrics.missing_geometry += 1;
            issues.push(ParityIssue::MissingGeometry {
                page: page_index + 1,
                kind: o.kind_tag().to_string(),
                x: round3(b.0),
                y: round3(b.1),
                width: round3(b.2),
                height: round3(b.3),
            });
        }
        for (ci, c) in conv_geom.iter().enumerate() {
            if conv_geom_used[ci] {
                continue;
            }
            let b = c.bbox();
            metrics.extra_geometry += 1;
            issues.push(ParityIssue::ExtraGeometry {
                page: page_index + 1,
                kind: c.kind_tag().to_string(),
                x: round3(b.0),
                y: round3(b.1),
                width: round3(b.2),
                height: round3(b.3),
            });
        }
    }

    let original_weight = original_text_weight + original_geom_weight;
    let converted_weight = converted_text_weight + converted_geom_weight;
    let matched_weight = matched_text_weight + matched_geom_weight;
    let recall = if original_weight > 0.0 {
        matched_weight / original_weight
    } else if converted_weight == 0.0 {
        1.0
    } else {
        0.0
    };
    let precision = if converted_weight > 0.0 {
        matched_weight / converted_weight
    } else if original_weight == 0.0 {
        1.0
    } else {
        0.0
    };
    let score = if precision + recall > 0.0 {
        2.0 * precision * recall / (precision + recall)
    } else if original_weight == 0.0 && converted_weight == 0.0 {
        1.0
    } else {
        0.0
    };

    let exact = metrics.missing_texts == 0
        && metrics.extra_texts == 0
        && metrics.moved_texts == 0
        && metrics.style_mismatches == 0
        && metrics.missing_geometry == 0
        && metrics.extra_geometry == 0
        && metrics.changed_geometry == 0
        && !issues.iter().any(|issue| {
            matches!(
                issue,
                ParityIssue::PageCount { .. } | ParityIssue::PageSize { .. }
            )
        });
    let verdict = if exact && score >= 0.999 && converted_defects.total() < original_defects.total()
    {
        "better"
    } else if exact && score >= 0.999 {
        "parity"
    } else if score >= 0.9
        && converted_defects.total() < original_defects.total()
        && metrics.missing_texts == 0
        && metrics.missing_geometry == 0
    {
        "better"
    } else if score >= 0.9 {
        "close"
    } else {
        "divergent"
    };

    let issue_count = issues.len();
    ParityComparison {
        score: round3(score),
        precision: round3(precision),
        recall: round3(recall),
        verdict: verdict.to_string(),
        metrics,
        issues,
        issue_count,
        original_defects,
        converted_defects,
    }
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

// ---------------------------------------------------------------------------
// Pipeline
// ---------------------------------------------------------------------------

/// Lays out the original `.rpt` through rpt-rs with an empty row source.
pub fn original_layout(path: &Path) -> Result<LayoutDoc, String> {
    let rpt = rpt_reader::Rpt::open(path).map_err(|err| format!("decode: {err}"))?;
    let report = rpt.report();
    let sink = rpt_data::CollectingSink::new();
    let as_of = rpt_data::DateTimeSpecials::from_unix_seconds(0);
    let dataset = rpt_data::build_dataset_opts(
        &rpt_data::EmptySource,
        &report.data_definition,
        rpt_data::DatasetOptions {
            params: None,
            extra: &[],
            sink: Some(&sink),
            datetime: Some(as_of),
        },
    );
    let formulas = rpt_data::compile_formulas_at(&report.data_definition, as_of);
    let paged = rpt_layout::layout_scoped(
        report,
        &dataset,
        &formulas,
        Box::new(rpt_layout::ApproxLayout),
        None,
        rpt_layout::Locale::from_tag("it-IT"),
    );
    Ok(from_rpt_rs(&paged))
}

/// Imports a Crystal report and returns the v2 IR, canonical manifest text and
/// the sealed `.rptz` bytes.
pub fn import_and_pack(
    bytes: &[u8],
    source_name: &str,
) -> Result<(ProjectIr, String, Vec<u8>), String> {
    let imported = import_crystal(
        rpt_reader::Rpt::read(bytes)
            .map_err(|err| format!("decode: {err}"))?
            .report(),
        &CrystalImportOptions {
            source_name: source_name.to_string(),
            decode_notes: Vec::new(),
        },
    )
    .map_err(|err| err.to_string())?;
    let mut manifest = imported
        .ir
        .to_json_string(true)
        .map_err(|err| format!("serialize: {err}"))?;
    manifest.push('\n');
    let referenced = rpt_core::v2::collect_referenced_paths(&imported.ir);
    let assets = BTreeMap::new();
    let entries =
        rpt_core::container::reportset_entries(manifest.as_bytes(), None, &referenced, &assets)
            .map_err(|err| format!("pack: {err:?}"))?;
    let sealed = rpt_core::container::encode(&entries).map_err(|err| format!("pack: {err:?}"))?;
    Ok((imported.ir, manifest, sealed))
}

/// Builds the empty-data object for a document: every repeat collection path
/// is present as an empty array, so the runtime renders zero detail rows (the
/// same static layout rpt-rs produces over an empty row source) instead of
/// reporting a missing collection.
fn empty_layout_data(manifest: &str) -> serde_json::Value {
    let mut paths: Vec<String> = Vec::new();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(manifest) {
        fn walk(node: &serde_json::Value, paths: &mut Vec<String>) {
            if let Some(repeat) = node.get("repeat")
                && let Some(path) = repeat.get("collectionPath").and_then(|v| v.as_str())
                && !path.is_empty()
            {
                paths.push(path.to_string());
            }
            if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
                for child in children {
                    walk(child, paths);
                }
            }
            if let Some(rows) = node
                .get("table")
                .and_then(|t| t.get("rows"))
                .and_then(|v| v.as_array())
            {
                for row in rows {
                    if let Some(cells) = row.get("cells").and_then(|v| v.as_array()) {
                        for cell in cells {
                            if let Some(children) = cell.get("children").and_then(|v| v.as_array())
                            {
                                for child in children {
                                    walk(child, paths);
                                }
                            }
                        }
                    }
                }
            }
            if let Some(groups) = node
                .get("repeat")
                .and_then(|r| r.get("groups"))
                .and_then(|v| v.as_array())
            {
                for group in groups {
                    for band in ["header", "footer"] {
                        if let Some(band_node) = group.get(band) {
                            walk(band_node, paths);
                        }
                    }
                }
            }
        }
        if let Some(document) = value.get("document") {
            walk(document, &mut paths);
        }
    }
    paths.sort();
    paths.dedup();
    let mut root = serde_json::Map::new();
    for path in paths {
        let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
        if segments.is_empty() {
            continue;
        }
        if segments.len() == 1 {
            root.insert(
                segments[0].to_string(),
                serde_json::Value::Array(Vec::new()),
            );
            continue;
        }
        let mut cursor = &mut root;
        for (index, segment) in segments.iter().enumerate() {
            if index + 1 == segments.len() {
                cursor.insert(segment.to_string(), serde_json::Value::Array(Vec::new()));
            } else {
                let entry = cursor
                    .entry(segment.to_string())
                    .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
                if !entry.is_object() {
                    *entry = serde_json::Value::Object(serde_json::Map::new());
                }
                cursor = entry.as_object_mut().expect("object inserted above");
            }
        }
    }
    serde_json::Value::Object(root)
}

/// Lays out the sealed `.rptz` through the rpt-studio runtime: decode the
/// container, load the manifest entry, render the layout snapshot with empty
/// data (every repeat collection is an empty array).
pub fn studio_layout_from_sealed(sealed: &[u8]) -> Result<LayoutDoc, String> {
    let entries = rpt_core::container::decode(sealed).map_err(|err| format!("unpack: {err:?}"))?;
    let manifest_entry = entries
        .iter()
        .find(|entry| entry.name == rpt_core::container::MANIFEST_ENTRY)
        .ok_or_else(|| "the sealed reportset has no report.rpts entry".to_string())?;
    let manifest = std::str::from_utf8(&manifest_entry.bytes)
        .map_err(|err| format!("manifest is not UTF-8: {err}"))?;
    let assets = BTreeMap::new();
    let template =
        RuntimeTemplate::from_json_str(manifest, &assets).map_err(|err| format!("load: {err}"))?;
    let data = empty_layout_data(manifest);
    let snapshot = render_template_to_layout(&template, &data, &RenderOptions::default())
        .map_err(|err| format!("layout: {err}"))?;
    Ok(from_studio(&snapshot))
}

/// Lays out an already converted `.rpts`/`.rptz` file (the sealed path is
/// detected by its magic; a file form is read as UTF-8 JSON).
pub fn converted_layout(path: &Path) -> Result<LayoutDoc, String> {
    let bytes = std::fs::read(path).map_err(|err| format!("read: {err}"))?;
    if rpt_core::container::probe(&bytes) {
        studio_layout_from_sealed(&bytes)
    } else {
        let manifest =
            std::str::from_utf8(&bytes).map_err(|err| format!("manifest is not UTF-8: {err}"))?;
        let assets = BTreeMap::new();
        let template = RuntimeTemplate::from_json_str(manifest, &assets)
            .map_err(|err| format!("load: {err}"))?;
        let data = empty_layout_data(manifest);
        let snapshot = render_template_to_layout(&template, &data, &RenderOptions::default())
            .map_err(|err| format!("layout: {err}"))?;
        Ok(from_studio(&snapshot))
    }
}

/// One corpus report's parity result.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportParity {
    pub file: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub pages_original: usize,
    pub pages_converted: usize,
    pub score: f64,
    pub precision: f64,
    pub recall: f64,
    pub verdict: String,
    pub metrics: ParityMetrics,
    pub issues: Vec<ParityIssue>,
    pub issue_count: usize,
    pub original_defects: DefectCounts,
    pub converted_defects: DefectCounts,
    pub open_losses: usize,
    pub out_of_scope_losses: usize,
    pub rptz_bytes: usize,
}

/// Runs the full parity pipeline for one `.rpt` file.
pub fn run_report(path: &Path, options: &CompareOptions) -> ReportParity {
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    let empty_metrics = ParityMetrics::default();
    let empty_defects = DefectCounts::default();
    let failed = |status: &str, error: String| ReportParity {
        file: file.clone(),
        status: status.to_string(),
        error: Some(error),
        pages_original: 0,
        pages_converted: 0,
        score: 0.0,
        precision: 0.0,
        recall: 0.0,
        verdict: "failed".to_string(),
        metrics: empty_metrics.clone(),
        issues: Vec::new(),
        issue_count: 0,
        original_defects: empty_defects.clone(),
        converted_defects: empty_defects.clone(),
        open_losses: 0,
        out_of_scope_losses: 0,
        rptz_bytes: 0,
    };

    let original = match original_layout(path) {
        Ok(doc) => doc,
        Err(err) => return failed("original_failed", err),
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => return failed("import_failed", format!("read: {err}")),
    };
    let (ir, _manifest, sealed) = match import_and_pack(&bytes, &file) {
        Ok(result) => result,
        Err(err) => return failed("import_failed", err),
    };
    let converted = match studio_layout_from_sealed(&sealed) {
        Ok(doc) => doc,
        Err(err) => return failed("render_failed", err),
    };
    let comparison = compare(&original, &converted, options);
    let open_losses = ir
        .losses
        .iter()
        .filter(|loss| loss.status == rpt_core::LossStatus::Open)
        .count();
    let out_of_scope_losses = ir
        .losses
        .iter()
        .filter(|loss| loss.status == rpt_core::LossStatus::OutOfScope)
        .count();
    ReportParity {
        file,
        status: "ok".to_string(),
        error: None,
        pages_original: original.pages.len(),
        pages_converted: converted.pages.len(),
        score: comparison.score,
        precision: comparison.precision,
        recall: comparison.recall,
        verdict: comparison.verdict,
        metrics: comparison.metrics,
        issues: comparison.issues,
        issue_count: comparison.issue_count,
        original_defects: comparison.original_defects,
        converted_defects: comparison.converted_defects,
        open_losses,
        out_of_scope_losses,
        rptz_bytes: sealed.len(),
    }
}

/// Corpus-level summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorpusSummary {
    pub total: usize,
    pub ok: usize,
    pub failed: usize,
    pub parity: usize,
    pub better: usize,
    pub close: usize,
    pub divergent: usize,
    pub mean_score: f64,
    pub total_issues: usize,
    pub open_losses: usize,
    pub out_of_scope_losses: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorpusReport {
    pub options: CompareOptions,
    pub summary: CorpusSummary,
    pub reports: Vec<ReportParity>,
}

pub fn summarize(reports: &[ReportParity]) -> CorpusSummary {
    let mut summary = CorpusSummary {
        total: reports.len(),
        ok: 0,
        failed: 0,
        parity: 0,
        better: 0,
        close: 0,
        divergent: 0,
        mean_score: 0.0,
        total_issues: 0,
        open_losses: 0,
        out_of_scope_losses: 0,
    };
    let mut score_sum = 0.0;
    for report in reports {
        if report.status == "ok" {
            summary.ok += 1;
            score_sum += report.score;
            match report.verdict.as_str() {
                "parity" => summary.parity += 1,
                "better" => summary.better += 1,
                "close" => summary.close += 1,
                _ => summary.divergent += 1,
            }
        } else {
            summary.failed += 1;
        }
        summary.total_issues += report.issue_count;
        summary.open_losses += report.open_losses;
        summary.out_of_scope_losses += report.out_of_scope_losses;
    }
    summary.mean_score = if summary.ok > 0 {
        round3(score_sum / summary.ok as f64)
    } else {
        0.0
    };
    summary
}

/// Renders a deterministic Markdown report for humans.
pub fn render_markdown(report: &CorpusReport, corpus_label: &str) -> String {
    let s = &report.summary;
    let mut out = String::new();
    out.push_str("# Layout parity report\n\n");
    out.push_str(&format!("Corpus: `{corpus_label}`\n\n"));
    out.push_str(&format!(
        "- Reports: {} ({} ok, {} failed)\n- Verdicts: {} parity, {} better, {} close, {} divergent\n- Mean score: {:.3}\n- Issues: {}\n- Losses: {} open, {} outOfScope\n\n",
        s.total,
        s.ok,
        s.failed,
        s.parity,
        s.better,
        s.close,
        s.divergent,
        s.mean_score,
        s.total_issues,
        s.open_losses,
        s.out_of_scope_losses
    ));
    out.push_str("## Per report\n\n");
    out.push_str("| Report | Verdict | Score | Pages | Missing text | Extra text | Moved | Style | Geometry missing/extra/changed | Defects orig→conv | Losses open |\n|---|---|---:|---:|---:|---:|---:|---:|---|---|---:|\n");
    for r in &report.reports {
        if r.status != "ok" {
            out.push_str(&format!(
                "| {} | failed ({}) | - | - | - | - | - | - | - | - | - |\n",
                r.file,
                r.error.as_deref().unwrap_or(r.status.as_str())
            ));
            continue;
        }
        out.push_str(&format!(
            "| {} | {} | {:.3} | {}/{} | {} | {} | {} | {} | {}/{}/{} | {}→{} | {} |\n",
            r.file,
            r.verdict,
            r.score,
            r.pages_converted,
            r.pages_original,
            r.metrics.missing_texts,
            r.metrics.extra_texts,
            r.metrics.moved_texts,
            r.metrics.style_mismatches,
            r.metrics.missing_geometry,
            r.metrics.extra_geometry,
            r.metrics.changed_geometry,
            r.original_defects.total(),
            r.converted_defects.total(),
            r.open_losses
        ));
    }
    out.push_str("\n## Divergent and close reports — first issues\n\n");
    for r in &report.reports {
        if r.status != "ok" || (r.verdict != "divergent" && r.verdict != "close") {
            continue;
        }
        out.push_str(&format!(
            "### {} ({}, score {:.3})\n\n",
            r.file, r.verdict, r.score
        ));
        for issue in r.issues.iter().take(8) {
            out.push_str(&format!("- {}\n", issue_summary(issue)));
        }
        if r.issue_count > 8 {
            out.push_str(&format!("- … and {} more issues\n", r.issue_count - 8));
        }
        out.push('\n');
    }
    out
}

fn issue_summary(issue: &ParityIssue) -> String {
    match issue {
        ParityIssue::MissingText { page, text, x, y } => {
            format!(
                "p{page} missing text `{}` at ({x:.1}, {y:.1}) mm",
                truncate(text, 80)
            )
        }
        ParityIssue::ExtraText { page, text, x, y } => {
            format!(
                "p{page} extra text `{}` at ({x:.1}, {y:.1}) mm",
                truncate(text, 80)
            )
        }
        ParityIssue::MovedText {
            page,
            text,
            dx_mm,
            dy_mm,
        } => format!(
            "p{page} moved text `{}` by ({dx_mm:+.1}, {dy_mm:+.1}) mm",
            truncate(text, 80)
        ),
        ParityIssue::TextStyle { page, text, detail } => {
            format!("p{page} text style `{}`: {detail}", truncate(text, 60))
        }
        ParityIssue::MissingGeometry {
            page,
            kind,
            x,
            y,
            width,
            height,
        } => format!("p{page} missing {kind} ({x:.1}, {y:.1}, {width:.1}×{height:.1} mm)"),
        ParityIssue::ExtraGeometry {
            page,
            kind,
            x,
            y,
            width,
            height,
        } => format!("p{page} extra {kind} ({x:.1}, {y:.1}, {width:.1}×{height:.1} mm)"),
        ParityIssue::GeometryChanged {
            page,
            kind,
            iou,
            dx_mm,
            dy_mm,
            dw_mm,
            dh_mm,
        } => format!(
            "p{page} {kind} changed (IoU {iou:.2}, d=({dx_mm:+.1}, {dy_mm:+.1}), size=({dw_mm:+.1}, {dh_mm:+.1}) mm)"
        ),
        ParityIssue::GeometryStyle { page, kind, detail } => {
            format!("p{page} {kind} style: {detail}")
        }
        ParityIssue::PageCount {
            original,
            converted,
        } => format!("page count {original} -> {converted}"),
        ParityIssue::PageSize {
            page,
            original,
            converted,
        } => format!(
            "p{page} page size {:.1}×{:.1} -> {:.1}×{:.1} mm",
            original[0], original[1], converted[0], converted[1]
        ),
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let cleaned = clean_text(text);
    if cleaned.chars().count() <= max_chars {
        cleaned
    } else {
        let mut out: String = cleaned.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}
