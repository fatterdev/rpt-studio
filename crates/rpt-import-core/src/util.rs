//! Helpers shared by importers (id allocation, page-size snapping, positioned
//! frames, small utils).

use std::collections::{HashMap, HashSet};

use rpt_core::v2::{BarcodeSymbology, Node, PageSetup, Role};
use rpt_core::{Frame, Mm, NodeId, PageSize, PresetSize};

use crate::v2build;

pub(crate) fn non_empty(s: &str) -> Option<&str> {
    (!s.trim().is_empty()).then_some(s)
}

// Bytes → str: UTF-8 (with or without BOM) or UTF-16 (BOM-required). Anything
// else fails with a typed error instead of guessing. Shared by the XML-based importers.
pub(crate) fn decode_text(bytes: &[u8]) -> Result<String, String> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return std::str::from_utf8(&bytes[3..])
            .map(str::to_string)
            .map_err(|_| "invalid UTF-8 content after BOM".to_string());
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return utf16_to_string(&bytes[2..], false);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return utf16_to_string(&bytes[2..], true);
    }
    std::str::from_utf8(bytes).map(str::to_string).map_err(|_| {
        "unsupported encoding: expected UTF-8 (with or without BOM) or UTF-16".to_string()
    })
}

/// The deepest XML nesting the importers accept (PR11 robustness). The XML
/// parser (`roxmltree`) recurses once per element, so an unbounded document can
/// exhaust the native/wasm stack before any typed error exists. 128 is far above
/// any report structure (bands, sections, cells) and safely below the smallest
/// stack the project builds for (the debug test runner overflows at ~200).
pub(crate) const MAX_XML_NESTING: usize = 128;

/// Rejects an XML source nested deeper than [`MAX_XML_NESTING`] **before** the
/// parser recurses into it. A non-XML source (JSON, plain text) is not scanned.
pub(crate) fn ensure_xml_nesting(text: &str) -> Result<(), crate::ImportError> {
    if !text.trim_start().starts_with('<') {
        return Ok(());
    }
    let depth = rpt_core::xml::max_nesting(text);
    if depth > MAX_XML_NESTING {
        return Err(crate::ImportError::new(
            "decode.depth-exceeded",
            "source",
            format!(
                "the XML source nests {depth} elements deep; the importer accepts at most \
                 {MAX_XML_NESTING} (a deeper document would exhaust the parser stack)"
            ),
        ));
    }
    Ok(())
}

fn utf16_to_string(bytes: &[u8], big_endian: bool) -> Result<String, String> {
    if !bytes.len().is_multiple_of(2) {
        return Err("truncated UTF-16 content".to_string());
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if big_endian {
                u16::from_be_bytes([pair[0], pair[1]])
            } else {
                u16::from_le_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16(&units).map_err(|_| "invalid UTF-16 content".to_string())
}

pub(crate) fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// The closed paper-size table shared by the importers whose page setup names
/// a size instead of a width/height pair (BIRT `page type`, Stimulsoft
/// `PaperSize`). Values are portrait millimetres; an unknown name is a
/// malformed source, never a silent A4.
pub(crate) fn paper_size_mm(name: &str) -> Option<(f64, f64)> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "letter" => (215.9, 279.4),
        "legal" => (215.9, 355.6),
        "ledger" | "tabloid" | "11x17" => (279.4, 431.8),
        "executive" => (184.2, 266.7),
        "statement" => (139.7, 215.9),
        "a3" => (297.0, 420.0),
        "a4" => (210.0, 297.0),
        "a5" => (148.0, 210.0),
        "b4" => (250.0, 353.0),
        "b5" => (176.0, 250.0),
        "folio" => (210.0, 330.0),
        "quarto" => (215.0, 275.0),
        "note" => (203.2, 254.0),
        _ => return None,
    })
}

pub(crate) fn mm(v: f64) -> Mm {
    Mm::from_f64(round1(v.max(0.0))).expect("non-negative mm")
}

// ---------------------------------------------------------------------------
// Positioned frames (EXECUTIVE-PLAN §3.1 / WP3): every node of an imported
// document carries a `frame`; origins are relative to the parent content box.
// ---------------------------------------------------------------------------

/// Frame from micrometres (the [`rpt_core::units`] quantum): signed origin,
/// non-negative extents. A degenerate negative extent clamps to 0 — the frame
/// is still written (no invented geometry, no ledger entry).
pub(crate) fn frame_um(x_um: i64, y_um: i64, w_um: i64, h_um: i64) -> Frame {
    Frame::from_um(x_um, y_um, w_um.max(0), h_um.max(0)).expect("finite µm frame")
}

/// A positioned band section: children at their frames, height from the source
/// band (or `max(y + height)` of the children when the source has none — a
/// determined value, docs/FORMAT.md §Positioned layout).
pub(crate) fn band_section(
    id: NodeId,
    children: Vec<Node>,
    height_um: i64,
    content_w_um: i64,
) -> Node {
    v2build::section(id, children, frame_um(0, 0, content_w_um, height_um))
}

/// A positioned container section whose box comes straight from the source
/// object (nested `<frame>`, RDL `<Rectangle>`, subreport inline section, …).
pub(crate) fn framed_section(id: NodeId, children: Vec<Node>, frame: Frame) -> Node {
    v2build::section(id, children, frame)
}

/// A positioned band section stamped by the paginator on every page
/// (`pageHeader`/`pageFooter`). A footer is anchored to the **bottom** of the
/// page content box: `y = content_h − band height`, clamped at 0.
pub(crate) fn band_role_section(
    id: NodeId,
    children: Vec<Node>,
    height_um: i64,
    content_w_um: i64,
    content_h_um: i64,
    role: Role,
) -> Node {
    let y = match role {
        Role::PageFooter => (content_h_um - height_um).max(0),
        _ => 0,
    };
    v2build::section(id, children, frame_um(0, y, content_w_um, height_um)).with_role(role)
}

/// Band height in micrometres: the source value when present, else
/// `max(y + height)` of the mapped children (empty input yields 0).
pub(crate) fn band_height_um(source_um: Option<i64>, children: &[Node]) -> i64 {
    match source_um {
        Some(h) => h.max(0),
        None => {
            let pairs = children.iter().filter_map(|n| {
                let f = n.frame.as_ref()?;
                Some((f.y.as_f64(), f.height.as_f64()))
            });
            rpt_core::units::mm_to_um(rpt_core::units::max_y_plus_height_mm(pairs))
        }
    }
}

/// Page content box (page size minus margins) in millimetres.
pub(crate) fn content_box_mm(setup: &PageSetup) -> (f64, f64) {
    let (w, h) = match &setup.size {
        PageSize::Preset(preset) => match preset {
            PresetSize::A4 => (210.0, 297.0),
            PresetSize::A5 => (148.0, 210.0),
            PresetSize::Letter => (215.9, 279.4),
            PresetSize::Legal => (215.9, 355.6),
        },
        PageSize::Custom(custom) => (custom.width.as_f64(), custom.height.as_f64()),
    };
    let m = &setup.margins;
    (
        (w - m.left.as_f64() - m.right.as_f64()).max(0.0),
        (h - m.top.as_f64() - m.bottom.as_f64()).max(0.0),
    )
}

/// Page size in millimetres (EXECUTIVE-PLAN §3.1 / WP3): the preset name is
/// written only when the source size matches the preset **in the given
/// orientation** within 0.5 mm on both dimensions; otherwise the exact size in
/// mm (3 decimals) is kept via `rpt_core::units::page_size_mm`. No snap, no
/// landscape swap — the old 1.5 mm tolerance silently reshaped pages.
pub(crate) fn page_size(w: f64, h: f64) -> PageSize {
    rpt_core::units::page_size_mm(w, h)
}

#[derive(Default)]
pub(crate) struct IdAlloc {
    used: HashSet<String>,
    counters: HashMap<String, usize>,
}

impl IdAlloc {
    pub(crate) fn alloc(&mut self, base: &str) -> NodeId {
        let sanitized = sanitize_id(base);
        let sanitized = if sanitized.is_empty() {
            format!("node{}", self.used.len() + 1)
        } else {
            sanitized
        };
        let counter = self.counters.entry(sanitized.clone()).or_insert(0);
        *counter += 1;
        let mut candidate = sanitized.clone();
        if *counter > 1 {
            candidate = format!("{sanitized}-{}", counter);
        }
        let mut guard = 0;
        while self.used.contains(&candidate) {
            guard += 1;
            candidate = format!("{sanitized}-{guard}");
        }
        self.used.insert(candidate.clone());
        NodeId::new(candidate).expect("sanitized id")
    }
}

pub(crate) fn sanitize_id(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else if c == ' ' {
                '-'
            } else {
                '_'
            }
        })
        .collect();
    while out.ends_with('-') || out.ends_with('_') {
        out.pop();
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, 'n');
    }
    out
}

pub(crate) fn sanitize_alias(alias: &str) -> String {
    let mut out: String = alias
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    while out.starts_with('_') || out.ends_with('_') {
        out = out.trim_matches('_').to_string();
    }
    if out.is_empty() {
        out = "item".to_string();
    }
    out
}

// Size grammar shared by the XML importers (RDL + BIRT properties): number +
// unit (cm|mm|in|pt|pc). Unitless is treated as mm.
pub(crate) fn parse_size_mm(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (num, unit) =
        match s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '+' || c == '-')) {
            Some(i) => s.split_at(i),
            None => (s, ""),
        };
    let value: f64 = num.trim().parse().ok()?;
    let mm_value = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "mm" => value,
        "cm" => value * 10.0,
        "in" => value * 25.4,
        "pt" => value * 25.4 / 72.0,
        "pc" => value * 12.0 * 25.4 / 72.0,
        _ => return None,
    };
    (mm_value >= 0.0).then_some(mm_value)
}

// A body that is exactly one JavaScript/Java string literal ("Total: ", in
// double or single quotes) unescapes to plain text; concatenations return None.
pub(crate) fn js_string_literal(s: &str) -> Option<String> {
    let trimmed = s.trim();
    let mut chars = trimmed.chars();
    let quote = chars.next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == quote {
            return chars.as_str().trim().is_empty().then_some(out);
        }
        if c == '\\' {
            match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                '0' => out.push('\0'),
                'u' => {
                    let hex: String = (0..4).filter_map(|_| chars.next()).collect();
                    let cp = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(cp)?);
                }
                other => out.push(other),
            }
            continue;
        }
        out.push(c);
    }
    None
}

// ---------------------------------------------------------------------------
// Barcode lowering (D014 / WP10, docs/FORMAT.md §Barcode)
// ---------------------------------------------------------------------------

/// A source symbology name → the closed IR set (`code128 | code39 | ean13 |
/// qr`), case-insensitively over the common spellings. Anything else —
/// postal codes, UPC, ITF, PDF417, . - is not in the set and stays an
/// `Open` row: the set never widens silently.
pub(crate) fn map_barcode_symbology(source: &str) -> Option<BarcodeSymbology> {
    let name = source
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '-', '_'], "");
    match name.as_str() {
        "code128" | "code128b" | "code128auto" | "gs1128" | "ean128" => {
            Some(BarcodeSymbology::Code128)
        }
        "code39" | "code3of9" | "usd3" => Some(BarcodeSymbology::Code39),
        "ean13" | "ean" | "isbn" | "jan" => Some(BarcodeSymbology::Ean13),
        "qr" | "qrcode" | "qr2d" => Some(BarcodeSymbology::Qr),
        _ => None,
    }
}

/// A literal value as a Rhai string constant (the constant-script binding of
/// a static barcode value): double quotes, backslash and quote escaped.
pub(crate) fn rhai_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}
