//! Pure-Rust PDF 1.4 writer for the v2 runtime (`renderToPdf`, byte-direct).
//!
//! Produces a deterministic PDF from laid-out page content: base-14 fonts with
//! `WinAnsiEncoding` (no font embedding, per the v2 font strategy in
//! [docs/RUNTIME.md](../../docs/RUNTIME.md)), uncompressed content streams, no
//! environment-dependent metadata (no timestamps) so repeated renders produce
//! byte-identical files. Images (D014 / WP9, docs/FORMAT.md §Images) embed as
//! XObjects: JPEG passes through with `/DCTDecode`, PNG/BMP decode to raw
//! samples ([crate::images]).

pub use crate::afm::Face;

use crate::afm;
use crate::images::PdfImage;

/// 1 mm in PDF points (1 pt = 1/72 in).
pub const PT_PER_MM: f64 = 72.0 / 25.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dash(pub f64, pub f64);

/// One drawing operation in page coordinates (top-based: `y` grows downward
/// from the page top; the writer converts to PDF's bottom-up space).
#[derive(Debug, Clone)]
pub enum Op {
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: Rgb,
    },
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        width: f64,
        color: Rgb,
        dash: Option<Dash>,
    },
    Text {
        face: Face,
        size: f64,
        x: f64,
        /// Baseline (top-based page coordinates).
        y: f64,
        bytes: Vec<u8>,
        color: Rgb,
        letter_spacing: f64,
    },
    /// One image placement (D014 / WP9, docs/FORMAT.md §Images): the box in
    /// top-based points and the asset id the writer resolves against the
    /// decoded-image map it receives (first-use order → `/Im1..`).
    Image {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        image: String,
    },
    /// One filled polygon (D014 / WP10, docs/FORMAT.md §Chart): the pie
    /// slices — top-based points, closed and filled with one color (the
    /// polygonal approximation of the SVG arc the HTML surface draws).
    Polygon { points: Vec<(f64, f64)>, color: Rgb },
    /// One rotated text placement (PR3, docs/FORMAT.md §Layout behavior
    /// tokens): the same slot as [`Op::Text`] with the text matrix rotated by
    /// `rotation` degrees counter-clockwise (0|90|180|270). The origin is the
    /// rotated baseline start in top-based page coordinates.
    TextRotated {
        face: Face,
        size: f64,
        x: f64,
        y: f64,
        bytes: Vec<u8>,
        color: Rgb,
        letter_spacing: f64,
        rotation: u16,
    },
    /// One vector path (PR3): rounded-rectangle fills/strokes and the drop
    /// shadow. Segments are top-based page coordinates.
    Path(Path),
}

/// One path segment (top-based page coordinates).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathSeg {
    Move {
        x: f64,
        y: f64,
    },
    Line {
        x: f64,
        y: f64,
    },
    /// Cubic bezier: two control points then the end point.
    Curve {
        c1x: f64,
        c1y: f64,
        c2x: f64,
        c2y: f64,
        x: f64,
        y: f64,
    },
}

/// A stroked path outline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathStroke {
    pub width: f64,
    pub color: Rgb,
    pub dash: Option<Dash>,
}

/// One vector path: an optional fill (with an optional constant alpha) and/or
/// an optional stroke. The fill closes the subpath before painting.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub segments: Vec<PathSeg>,
    pub fill: Option<Rgb>,
    pub fill_alpha: Option<f64>,
    pub stroke: Option<PathStroke>,
}

#[derive(Debug, Clone, Default)]
pub struct PageContent {
    /// Painted first: block/paragraph backgrounds.
    pub background: Vec<Op>,
    /// Painted second: text, borders, underlines.
    pub foreground: Vec<Op>,
}

/// One deterministic PDF bookmark (D020 / WP41): a section title and the
/// zero-based page it starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfOutline {
    pub title: String,
    pub page: usize,
}

/// The document metadata the writer embeds (`/Info`), all optional except the
/// title. No timestamp is ever written.
#[derive(Debug, Clone, Default)]
pub struct PdfMeta {
    pub title: String,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub outlines: Vec<PdfOutline>,
}

/// Encode text as WinAnsi bytes (the base-14 encoding used by the writer).
/// Characters with no WinAnsi byte become `?` and are counted - the PDF
/// rule makes the substitution observable through `warnings`.
pub struct Encoded {
    pub bytes: Vec<u8>,
    pub unsupported: usize,
}

pub fn encode_winansi(text: &str) -> Encoded {
    let mut bytes = Vec::with_capacity(text.len());
    let mut unsupported = 0;
    for ch in text.chars() {
        match winansi_byte(ch) {
            Some(b) => bytes.push(b),
            None => {
                bytes.push(b'?');
                unsupported += 1;
            }
        }
    }
    Encoded { bytes, unsupported }
}

fn winansi_byte(ch: char) -> Option<u8> {
    let c = ch as u32;
    if c < 0x80 {
        return Some(c as u8);
    }
    Some(match ch {
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '†' => 0x86,
        '‡' => 0x87,
        'ˆ' => 0x88,
        '‰' => 0x89,
        'Š' => 0x8A,
        '‹' => 0x8B,
        'Œ' => 0x8C,
        'Ž' => 0x8E,
        '\u{2018}' => 0x91, // '
        '\u{2019}' => 0x92, // '
        '\u{201C}' => 0x93, // "
        '\u{201D}' => 0x94, // "
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '˜' => 0x98,
        '™' => 0x99,
        'š' => 0x9A,
        '›' => 0x9B,
        'œ' => 0x9C,
        'ž' => 0x9E,
        'Ÿ' => 0x9F,
        other if ('\u{A0}'..='\u{FF}').contains(&other) => other as u8,
        _ => return None,
    })
}

/// PDF number formatting: two decimals, trailing zeros trimmed, `-0` → `0`.
/// Deterministic by construction (fixed precision, no locale).
pub fn num(x: f64) -> String {
    if !x.is_finite() {
        return "0".to_string();
    }
    let rounded = (x * 100.0).round() / 100.0;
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

fn color(c: Rgb) -> String {
    format!(
        "{} {} {}",
        num(c.0 as f64 / 255.0),
        num(c.1 as f64 / 255.0),
        num(c.2 as f64 / 255.0)
    )
}

fn escape_string(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 8);
    for &b in bytes {
        match b {
            b'\\' | b'(' | b')' => {
                out.push('\\');
                out.push(b as char);
            }
            0x20..=0x7E => out.push(b as char),
            _ => out.push_str(&format!("\\{b:03o}")),
        }
    }
    out
}

/// Serialize the content stream of one page. `page_h` converts top-based
/// coordinates to PDF's bottom-up space; `image_id` resolves asset ids to the
/// `/Im` resource numbers.
fn content_stream(
    ops: &[Op],
    page_h: f64,
    font_id: &dyn Fn(Face) -> Option<u8>,
    image_id: &dyn Fn(&str) -> Option<u8>,
) -> String {
    let mut s = String::new();
    for op in ops {
        match op {
            Op::Rect {
                x,
                y,
                w,
                h,
                color: c,
            } => {
                s.push_str(&format!(
                    "{} rg {} {} {} {} re f\n",
                    color(*c),
                    num(*x),
                    num(page_h - y - h),
                    num(*w),
                    num(*h)
                ));
            }
            Op::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                color: c,
                dash,
            } => {
                s.push_str(&format!("{} RG {} w ", color(*c), num(*width)));
                if let Some(Dash(on, off)) = dash {
                    s.push_str(&format!("[{} {}] 0 d ", num(*on), num(*off)));
                }
                s.push_str(&format!(
                    "{} {} m {} {} l S\n",
                    num(*x1),
                    num(page_h - y1),
                    num(*x2),
                    num(page_h - y2)
                ));
                if dash.is_some() {
                    s.push_str("[] 0 d\n");
                }
            }
            Op::Polygon { points, color: c } => {
                // A closed filled polygon (the chart pie slices): `m` to the
                // first point, `l` through the rest, close (`h`), set the
                // fill color and fill (`f`).
                let mut first = true;
                for (x, y) in points {
                    let command = if first { " m " } else { " l " };
                    s.push_str(&format!("{} {}{}", num(*x), num(page_h - y), command));
                    first = false;
                }
                s.push_str(&format!("h {} rg f\n", color(*c)));
            }
            Op::Text {
                face,
                size,
                x,
                y,
                bytes,
                color: c,
                letter_spacing,
            } => {
                let Some(id) = font_id(*face) else {
                    continue;
                };
                s.push_str(&format!(
                    "BT /F{id} {} Tf {} rg {} Tc 1 0 0 1 {} {} Tm ({}) Tj ET\n",
                    num(*size),
                    color(*c),
                    num(*letter_spacing),
                    num(*x),
                    num(page_h - y),
                    escape_string(bytes)
                ));
            }
            Op::TextRotated {
                face,
                size,
                x,
                y,
                bytes,
                color: c,
                letter_spacing,
                rotation,
            } => {
                let Some(id) = font_id(*face) else {
                    continue;
                };
                // PDF's `Tm` maps text space to page space: the text x-axis is
                // the baseline direction, the y-axis the glyph up direction.
                // 90° CCW reads bottom-to-top (up / left), 270° reads
                // top-to-bottom (down / right), 180° is upside down.
                let (a, b, c_, d) = match rotation % 360 {
                    90 => (0, 1, -1, 0),
                    180 => (-1, 0, 0, -1),
                    270 => (0, -1, 1, 0),
                    _ => (1, 0, 0, 1),
                };
                s.push_str(&format!(
                    "BT /F{id} {} Tf {} rg {} Tc {a} {b} {c_} {d} {} {} Tm ({}) Tj ET\n",
                    num(*size),
                    color(*c),
                    num(*letter_spacing),
                    num(*x),
                    num(page_h - y),
                    escape_string(bytes)
                ));
            }
            Op::Path(path) => {
                for segment in &path.segments {
                    match segment {
                        PathSeg::Move { x, y } => {
                            s.push_str(&format!("{} {} m ", num(*x), num(page_h - y)));
                        }
                        PathSeg::Line { x, y } => {
                            s.push_str(&format!("{} {} l ", num(*x), num(page_h - y)));
                        }
                        PathSeg::Curve {
                            c1x,
                            c1y,
                            c2x,
                            c2y,
                            x,
                            y,
                        } => {
                            s.push_str(&format!(
                                "{} {} {} {} {} {} c ",
                                num(*c1x),
                                num(page_h - c1y),
                                num(*c2x),
                                num(page_h - c2y),
                                num(*x),
                                num(page_h - y)
                            ));
                        }
                    }
                }
                let fill = path.fill;
                let stroke = path.stroke;
                if let Some(fill) = fill {
                    if path.fill_alpha.is_some() {
                        s.push_str("q /GS1 gs ");
                    }
                    s.push_str(&format!("h {} rg ", color(fill)));
                    if let Some(stroke) = stroke {
                        // Fill and stroke in one paint (the current path is
                        // consumed by `f`/`S` separately).
                        s.push_str(&format!(
                            "{} RG {} w ",
                            color(stroke.color),
                            num(stroke.width)
                        ));
                        if let Some(Dash(on, off)) = stroke.dash {
                            s.push_str(&format!("[{} {}] 0 d ", num(on), num(off)));
                        }
                        s.push('B');
                    } else {
                        s.push('f');
                    }
                    if path.fill_alpha.is_some() {
                        s.push_str(" Q");
                    }
                    s.push('\n');
                    if stroke.is_some() {
                        s.push_str("[] 0 d\n");
                    }
                } else if let Some(stroke) = stroke {
                    s.push_str(&format!(
                        "{} RG {} w ",
                        color(stroke.color),
                        num(stroke.width)
                    ));
                    if let Some(Dash(on, off)) = stroke.dash {
                        s.push_str(&format!("[{} {}] 0 d ", num(on), num(off)));
                    }
                    s.push_str("S\n");
                    if stroke.dash.is_some() {
                        s.push_str("[] 0 d\n");
                    }
                }
            }
            Op::Image { x, y, w, h, image } => {
                let Some(id) = image_id(image) else {
                    continue;
                };
                s.push_str(&format!(
                    "q {} 0 0 {} {} {} cm /Im{id} Do Q\n",
                    num(*w),
                    num(*h),
                    num(*x),
                    num(page_h - y - h)
                ));
            }
        }
    }
    s
}

/// Serialize the finished document. `pages` are `(width, height, content)` in
/// points; layout coordinates are top-based and converted here. `images` maps
/// asset ids to decoded media; only ids referenced by an `Op::Image` become
/// XObjects, numbered in first-use order.
pub fn finish(
    meta: &PdfMeta,
    pages: &[(f64, f64, PageContent)],
    images: &std::collections::BTreeMap<String, PdfImage>,
) -> Vec<u8> {
    // Faces used, in stable first-use order → font ids /F1../Fn.
    let mut used: Vec<Face> = Vec::new();
    for (_, _, page) in pages {
        for op in page.background.iter().chain(page.foreground.iter()) {
            let face = match op {
                Op::Text { face, .. } | Op::TextRotated { face, .. } => Some(*face),
                _ => None,
            };
            if let Some(face) = face.filter(|face| !used.contains(face)) {
                used.push(face);
            }
        }
    }
    // Images used, in stable first-use order → xobject ids /Im1../Imn.
    let mut used_images: Vec<String> = Vec::new();
    for (_, _, page) in pages {
        for op in page.background.iter().chain(page.foreground.iter()) {
            if let Op::Image { image, .. } = op
                && !used_images.contains(image)
                && images.contains_key(image)
            {
                used_images.push(image.clone());
            }
        }
    }
    let font_id =
        |face: Face| -> Option<u8> { used.iter().position(|f| *f == face).map(|i| i as u8 + 1) };
    let image_id = |image: &str| -> Option<u8> {
        used_images
            .iter()
            .position(|i| i == image)
            .map(|i| i as u8 + 1)
    };

    let n_fonts = used.len() as u32;
    let font_base = 4u32;
    let page_base = font_base + n_fonts * 2;
    let image_base = page_base + pages.len() as u32 * 2;
    // XObject object numbers: one stream per image plus one extra per SMask.
    let image_object_ids: Vec<u32> = used_images
        .iter()
        .scan(image_base, |next, image| {
            let id = *next;
            let extra = if smask_of(images, image).is_some() {
                2
            } else {
                1
            };
            *next += extra;
            Some(id)
        })
        .collect();
    let image_object_count: u32 = used_images
        .iter()
        .map(|image| {
            if smask_of(images, image).is_some() {
                2
            } else {
                1
            }
        })
        .sum();
    // D020 / WP41: the outline objects follow the image XObjects. Their numbers
    // are fixed before the Catalog is written so `/Outlines` can point at them.
    let outline_root = image_base + image_object_count;
    // Object bodies are bytes: image streams carry raw media data.
    let mut objects: Vec<Vec<u8>> = Vec::new();
    fn push(objects: &mut Vec<Vec<u8>>, body: String) {
        objects.push(body.into_bytes());
    }

    // 1: Catalog, 2: Pages, 3: Info.
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", page_base + i as u32 * 2))
        .collect();
    let outlines_entry = if meta.outlines.is_empty() {
        String::new()
    } else {
        format!(" /Outlines {outline_root} 0 R")
    };
    push(
        &mut objects,
        format!("<< /Type /Catalog /Pages 2 0 R{outlines_entry} >>"),
    );
    push(
        &mut objects,
        format!(
            "<< /Type /Pages /Kids [ {} ] /Count {} >>",
            kids.join(" "),
            pages.len()
        ),
    );
    let title_enc = encode_winansi(&meta.title);
    let mut info = format!(
        "<< /Title ({}) /Producer (rpt-studio runtime)",
        escape_string(&title_enc.bytes)
    );
    if let Some(author) = meta
        .author
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        let encoded = encode_winansi(author);
        info.push_str(&format!(" /Author ({})", escape_string(&encoded.bytes)));
    }
    if let Some(subject) = meta
        .subject
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        let encoded = encode_winansi(subject);
        info.push_str(&format!(" /Subject ({})", escape_string(&encoded.bytes)));
    }
    if let Some(keywords) = meta
        .keywords
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        let encoded = encode_winansi(keywords);
        info.push_str(&format!(" /Keywords ({})", escape_string(&encoded.bytes)));
    }
    info.push_str(" >>");
    push(&mut objects, info);

    for (i, face) in used.iter().enumerate() {
        let _obj = font_base + i as u32;
        let descriptor = font_base + (n_fonts as usize + i) as u32;
        let mut widths = String::new();
        for code in 32u16..=255 {
            widths.push_str(&format!("{} ", afm::char_width(*face, code as u8)));
        }
        push(
            &mut objects,
            format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 255 /Widths [ {}] /FontDescriptor {descriptor} 0 R >>",
                face.base_font_name(),
                widths
            ),
        );
    }
    for face in &used {
        let m = afm::font_metrics(*face);
        push(
            &mut objects,
            format!(
                "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [ {} {} {} {} ] /ItalicAngle {} /Ascent {} /Descent -{} /CapHeight {} /StemV {} >>",
                face.base_font_name(),
                m.flags,
                m.font_bbox[0],
                m.font_bbox[1],
                m.font_bbox[2],
                m.font_bbox[3],
                num(m.italic_angle),
                num(face.ascent() * 1000.0),
                num(face.descent() * 1000.0),
                m.cap_height,
                m.stem_v
            ),
        );
    }

    for (i, (w, h, page)) in pages.iter().enumerate() {
        let page_obj = page_base + i as u32 * 2;
        let content_obj = page_obj + 1;
        let mut font_dict = String::new();
        for (i, _) in used.iter().enumerate() {
            font_dict.push_str(&format!("/F{} {} 0 R ", i + 1, font_base + i as u32));
        }
        // The page's own images (used_images subset) → /XObject entries.
        let mut xobject_dict = String::new();
        for (idx, image_key) in used_images.iter().enumerate() {
            if page_references(page, image_key) {
                xobject_dict.push_str(&format!("/Im{} {} 0 R ", idx + 1, image_object_ids[idx]));
            }
        }
        // The drop-shadow preset (PR3) paints through one constant-alpha
        // ExtGState; only pages that carry a translucent fill declare it.
        let alpha = page
            .background
            .iter()
            .chain(page.foreground.iter())
            .find_map(|op| match op {
                Op::Path(path) => path.fill_alpha,
                _ => None,
            });
        let extgstate = match alpha {
            Some(alpha) => format!("/ExtGState << /GS1 << /ca {} >> >> ", num(alpha)),
            None => String::new(),
        };
        let resources = format!(
            "<< /Font << {} >> {}{}>>",
            font_dict.trim_end(),
            extgstate,
            if xobject_dict.is_empty() {
                String::new()
            } else {
                format!("/XObject << {} >> ", xobject_dict.trim_end())
            }
        );
        push(
            &mut objects,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [ 0 0 {} {} ] /Resources {resources} /Contents {content_obj} 0 R >>",
                num(*w),
                num(*h)
            ),
        );
        let stream = format!(
            "{}{}",
            content_stream(&page.background, *h, &font_id, &image_id),
            content_stream(&page.foreground, *h, &font_id, &image_id)
        );
        push(
            &mut objects,
            format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                stream.len(),
                stream
            ),
        );
    }

    // Image XObjects (D014 / WP9): JPEG passes through with /DCTDecode; raw
    // samples (PNG/BMP decode) embed filterless with an optional /SMask.
    for (idx, image_key) in used_images.iter().enumerate() {
        let obj = image_object_ids[idx];
        match images.get(image_key) {
            Some(PdfImage::Jpeg {
                bytes,
                width,
                height,
                components,
            }) => {
                let cs = if *components == 1 {
                    "DeviceGray"
                } else {
                    "DeviceRGB"
                };
                push(
                    &mut objects,
                    format!(
                        "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /{cs} /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                        bytes.len()
                    ),
                );
                objects.last_mut().unwrap().extend_from_slice(bytes);
                objects
                    .last_mut()
                    .unwrap()
                    .extend_from_slice(b"\nendstream");
            }
            Some(PdfImage::Raster {
                width,
                height,
                rgb,
                smask,
            }) => {
                // The numbering scan above reserved the object right after the
                // image for the mask, so the header reference and the stream
                // push below must agree on `obj + 1`.
                let smask_entry = if smask.is_some() {
                    format!(" /SMask {} 0 R", obj + 1)
                } else {
                    String::new()
                };
                push(
                    &mut objects,
                    format!(
                        "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8{smask_entry} /Length {} >>\nstream\n",
                        rgb.len()
                    ),
                );
                objects.last_mut().unwrap().extend_from_slice(rgb);
                objects
                    .last_mut()
                    .unwrap()
                    .extend_from_slice(b"\nendstream");
                if let Some(alpha) = smask {
                    // Object numbers are implicit in push order: the next object
                    // is `objects.len() + 1`, which must be the referenced mask.
                    debug_assert_eq!(
                        objects.len() as u32,
                        obj,
                        "the SMask stream must land on the object number the image references"
                    );
                    push(
                        &mut objects,
                        format!(
                            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8 /Length {} >>\nstream\n",
                            alpha.len()
                        ),
                    );
                    objects.last_mut().unwrap().extend_from_slice(alpha);
                    objects
                        .last_mut()
                        .unwrap()
                        .extend_from_slice(b"\nendstream");
                }
            }
            None => {}
        }
    }

    // D020 / WP41: deterministic outline objects (document order, page /Fit).
    if !meta.outlines.is_empty() {
        let count = meta.outlines.len() as u32;
        let first = outline_root + 1;
        let last = outline_root + count;
        push(
            &mut objects,
            format!("<< /Type /Outlines /First {first} 0 R /Last {last} 0 R /Count {count} >>"),
        );
        for (index, outline) in meta.outlines.iter().enumerate() {
            let page_index = outline.page.min(pages.len().saturating_sub(1));
            let page_obj = page_base + page_index as u32 * 2;
            let title = encode_winansi(&outline.title);
            let mut body = format!(
                "<< /Title ({}) /Parent {outline_root} 0 R /Dest [ {page_obj} 0 R /Fit ]",
                escape_string(&title.bytes)
            );
            if index > 0 {
                body.push_str(&format!(" /Prev {} 0 R", outline_root + index as u32));
            }
            if index + 1 < meta.outlines.len() {
                body.push_str(&format!(" /Next {} 0 R", outline_root + index as u32 + 2));
            }
            body.push_str(" >>");
            push(&mut objects, body);
        }
    }

    // Assemble the file with a classic xref table.
    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets: Vec<usize> = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref_at = out.len();
    let count = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {count}\n").as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {count} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref_at}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

fn page_references(page: &PageContent, image_key: &str) -> bool {
    page.background
        .iter()
        .chain(page.foreground.iter())
        .any(|op| matches!(op, Op::Image { image, .. } if image == image_key))
}

fn smask_of(images: &std::collections::BTreeMap<String, PdfImage>, key: &str) -> Option<()> {
    matches!(
        images.get(key),
        Some(PdfImage::Raster { smask: Some(_), .. })
    )
    .then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winansi_encodes_latin1_and_specials() {
        let enc = encode_winansi("àéè ü ñ — … €");
        assert_eq!(
            enc.bytes,
            vec![
                0xE0, 0xE9, 0xE8, 32, 0xFC, 32, 0xF1, 32, 0x97, 32, 0x85, 32, 0x80
            ]
        );
        assert_eq!(enc.unsupported, 0);
    }

    #[test]
    fn unsupported_characters_become_question_marks() {
        let enc = encode_winansi("a\u{4E2D}b"); // CJK has no WinAnsi byte
        assert_eq!(enc.bytes, vec![b'a', b'?', b'b']);
        assert_eq!(enc.unsupported, 1);
    }

    #[test]
    fn num_formats_deterministically() {
        assert_eq!(num(595.2755905511812), "595.28");
        assert_eq!(num(12.0), "12");
        assert_eq!(num(-0.001), "0");
        assert_eq!(num(1.005), "1");
    }

    #[test]
    fn minimal_document_is_valid_shape() {
        let page = (595.28, 841.89, PageContent::default());
        let bytes = finish(
            &PdfMeta {
                title: "t".to_string(),
                ..Default::default()
            },
            &[page],
            &std::collections::BTreeMap::new(),
        );
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("/MediaBox [ 0 0 595.28 841.89 ]"));
        assert!(text.contains("/Count 1"));
        assert!(text.contains("startxref"));
        // The startxref offset points at the xref table.
        let start = text.rfind("startxref").unwrap() + "startxref\n".len();
        let xref_at: usize = text[start..]
            .lines()
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(xref_at > 0);
        assert!(bytes[xref_at..].starts_with(b"xref"));
    }
}
