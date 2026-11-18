//! Barcode encoder (D014 / WP10, docs/FORMAT.md §Barcode): the closed
//! symbology set `code128 | code39 | ean13 | qr` lowered to a module matrix
//! the render surfaces draw (HTML SVG, PDF rects). The value is text the host
//! resolves through the bindings registry — the encoder never guesses data.

use crate::render::value_to_string;
use rpt_core::BarcodeSymbology;
use serde_json::Value;

/// The flow-surface module width (docs/FORMAT.md §Barcode): 0.5 mm — pinned
/// so the HTML SVG and the PDF rects render the same geometry.
pub const BARCODE_MODULE_MM: f64 = 0.5;
/// The flow-surface bar height for the 1-D symbologies (a scanner-tall bar).
pub const BARCODE_HEIGHT_MM: f64 = 12.0;
/// The quiet zone in modules (WP10 pinned decision, docs/FORMAT.md §Barcode):
/// 2 for the 1-D symbologies, 4 for QR (the QR spec's own quiet zone).
pub const BARCODE_QUIET_MODULES: usize = 2;
pub const QR_QUIET_MODULES: usize = 4;

/// The encoded symbol: `rows[r][c]` = a dark module. 1-D symbologies carry a
/// single row; QR carries a square matrix. `quiet` is the white margin (in
/// modules) the surfaces draw around the symbol on every side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarcodeMatrix {
    pub rows: Vec<Vec<bool>>,
    pub quiet: usize,
}

/// Parse the closed symbology name (the IR's serialized spelling); used by
/// the wasm facade and the engine-call hosts. Anything else is rejected —
/// the set never widens silently.
pub fn symbology_from_str(name: &str) -> Option<BarcodeSymbology> {
    match name.trim() {
        "code128" => Some(BarcodeSymbology::Code128),
        "code39" => Some(BarcodeSymbology::Code39),
        "ean13" => Some(BarcodeSymbology::Ean13),
        "qr" => Some(BarcodeSymbology::Qr),
        _ => None,
    }
}

impl BarcodeMatrix {
    /// Symbol width including both quiet margins (module units).
    pub fn total_width(&self) -> usize {
        self.cols() + 2 * self.quiet
    }

    /// Symbol height including the quiet margins (module units) — for the
    /// 1-D symbologies the quiet zone is horizontal only: the bars span the
    /// full box height, so the view height is the single row.
    pub fn total_height(&self) -> usize {
        if self.rows.len() == 1 {
            1
        } else {
            self.rows.len() + 2 * self.quiet
        }
    }

    /// The row offset of a row in view units (1-D rows start at 0; QR rows
    /// sit inside the vertical quiet margin).
    fn row_y(&self, row: usize) -> f64 {
        if self.rows.len() == 1 {
            row as f64
        } else {
            (row + self.quiet) as f64
        }
    }

    pub fn cols(&self) -> usize {
        self.rows.first().map(|r| r.len()).unwrap_or(0)
    }
}

/// The value text a barcode encodes: strings as-is, numbers through the same
/// deterministic `value_to_string` the fields render with (a barcode bound to
/// a numeric column is common). Every other JSON kind is not text — the
/// caller warns `BarcodeFailed` instead of guessing.
pub fn barcode_value_string(value: &Value) -> Option<String> {
    match value {
        Value::String(_) | Value::Number(_) => Some(value_to_string(value)),
        _ => None,
    }
}

/// Encode one value into the module matrix (docs/FORMAT.md §Barcode). The
/// error message names the constraint the value broke — the runtime surfaces
/// it as an honest `BarcodeFailed` warning, never a guessed symbol.
pub fn barcode_modules(symbology: BarcodeSymbology, value: &str) -> Result<BarcodeMatrix, String> {
    match symbology {
        BarcodeSymbology::Code128 => code128_modules(value),
        BarcodeSymbology::Code39 => code39_modules(value),
        BarcodeSymbology::Ean13 => ean13_modules(value),
        BarcodeSymbology::Qr => qr_modules(value),
    }
}

// ---------------------------------------------------------------------------
// Code 128 (ISO/IEC 15417): start + data + mod-103 check + stop, widths table
// (Wikipedia, ISO table): each symbol is six runs (bar first), 11 modules.
// Code set C for all-digit even-length values, code set B otherwise (the
// simple deterministic split documented in FORMAT.md — not length-optimal).
// ---------------------------------------------------------------------------

const CODE128_WIDTHS: [&str; 106] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212",
    "221213", "221312", "231212", "112232", "122132", "122231", "113222", "123122", "123221",
    "223211", "221132", "221231", "213212", "223112", "312131", "311222", "321122", "321221",
    "312212", "322112", "322211", "212123", "212321", "232121", "111323", "131123", "131321",
    "112313", "132113", "132311", "211313", "231113", "231311", "112133", "112331", "132131",
    "113123", "113321", "133121", "313121", "211331", "231131", "213113", "213311", "213131",
    "311123", "311321", "331121", "312113", "312311", "332111", "314111", "221411", "431111",
    "111224", "111422", "121124", "121421", "141122", "141221", "112214", "112412", "122114",
    "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111", "111242",
    "121142", "121241", "114212", "124112", "124211", "411212", "421112", "421211", "212141",
    "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113", "411311",
    "113141", "114131", "311141", "411131", "211412", "211214", "211232",
];

const CODE128_STOP_WIDTHS: &str = "2331112";

fn code128_width_modules(symbol: usize) -> Vec<(bool, u32)> {
    // Values 0-105 carry the six-run table; 106 is the stop pattern
    // (its seventh run is the final 2-module bar).
    let widths = if symbol < 106 {
        CODE128_WIDTHS[symbol]
    } else {
        CODE128_STOP_WIDTHS
    };
    widths
        .chars()
        .enumerate()
        .map(|(i, d)| {
            (
                i % 2 == 0, // runs alternate bar/space, starting with a bar
                d.to_digit(10).expect("single digit width"),
            )
        })
        .collect()
}

fn code128_modules(value: &str) -> Result<BarcodeMatrix, String> {
    if value.is_empty() {
        return Err("code128 needs a non-empty value".to_string());
    }
    let chars: Vec<u32> = value.chars().map(|c| c as u32).collect();
    let all_digits = chars
        .iter()
        .all(|c| (b'0' as u32..=b'9' as u32).contains(c));
    // Code set C encodes digit pairs; code set B covers ASCII 32..126.
    let mut symbols: Vec<usize> = Vec::new();
    if all_digits && chars.len() % 2 == 0 {
        symbols.push(105); // Start C
        for pair in chars.chunks(2) {
            let v = (pair[0] - b'0' as u32) as usize * 10 + (pair[1] - b'0' as u32) as usize;
            symbols.push(v);
        }
    } else {
        if let Some(bad) = chars.iter().find(|c| !(32u32..=126).contains(*c)) {
            return Err(format!(
                "code128 (set B) covers ASCII 32-126; value contains U+{:04X}",
                bad
            ));
        }
        symbols.push(104); // Start B
        for c in chars {
            symbols.push((c - 32) as usize);
        }
    }
    // mod-103 check: start value plus the position-weighted symbol values.
    let mut check = symbols[0];
    for (i, s) in symbols[1..].iter().enumerate() {
        check += (i + 1) * s;
    }
    symbols.push(check % 103);
    symbols.push(106); // stop
    let mut row: Vec<bool> = Vec::new();
    for symbol in symbols {
        for (dark, width) in code128_width_modules(symbol) {
            for _ in 0..width {
                row.push(dark);
            }
        }
    }
    Ok(BarcodeMatrix {
        rows: vec![row],
        quiet: BARCODE_QUIET_MODULES,
    })
}

// ---------------------------------------------------------------------------
// Code 39 (ISO/IEC 16388): 43 characters + '*', each nine elements
// (5 bars, 4 spaces; three wide) plus a narrow inter-character gap. The
// encodings are the ISO table (narrow=1 module, wide=3), MSB = first bar —
// cross-checked against the zxing reference decoder tables.
// ---------------------------------------------------------------------------

const CODE39_CHARS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%*";
const CODE39_ENCODINGS: [u16; 44] = [
    0x034, 0x121, 0x061, 0x160, 0x031, 0x130, 0x070, 0x025, 0x124, 0x064, // 0-9
    0x109, 0x049, 0x148, 0x019, 0x118, 0x058, 0x00D, 0x10C, 0x04C, 0x01C, // A-J
    0x103, 0x043, 0x142, 0x013, 0x112, 0x052, 0x007, 0x106, 0x046, 0x016, // K-T
    0x181, 0x0C1, 0x1C0, 0x091, 0x190, 0x0D0, 0x085, 0x184, 0x0C4, 0x0A8, // U-$
    0x0A2, 0x08A, 0x02A, // / + %
    0x094, // * (start/stop)
];

const CODE39_WIDE_MODULES: u32 = 3;
const CODE39_NARROW_MODULES: u32 = 1;

fn code39_char_modules(encoding: u16) -> Vec<(bool, u32)> {
    (0..9)
        .map(|i| {
            let wide = (encoding >> (8 - i)) & 1 == 1;
            let dark = i % 2 == 0; // elements alternate bar/space, first is a bar
            (
                dark,
                if wide {
                    CODE39_WIDE_MODULES
                } else {
                    CODE39_NARROW_MODULES
                },
            )
        })
        .collect()
}

fn code39_modules(value: &str) -> Result<BarcodeMatrix, String> {
    if value.is_empty() {
        return Err("code39 needs a non-empty value".to_string());
    }
    let mut row: Vec<bool> = Vec::new();
    let push = |encoding: u16, row: &mut Vec<bool>| {
        if !row.is_empty() {
            row.push(false); // the narrow inter-character gap
        }
        for (dark, width) in code39_char_modules(encoding) {
            for _ in 0..width {
                row.push(dark);
            }
        }
    };
    // The start/stop asterisk frames the value — never part of the data.
    push(0x094, &mut row);
    for c in value.chars() {
        let index = CODE39_CHARS
            .iter()
            .position(|e| *e as char == c)
            .ok_or_else(|| {
                format!(
                    "code39 covers 0-9 A-Z - . space $ / + %; value contains {:?}",
                    c
                )
            })?;
        push(CODE39_ENCODINGS[index], &mut row);
    }
    push(0x094, &mut row);
    Ok(BarcodeMatrix {
        rows: vec![row],
        quiet: BARCODE_QUIET_MODULES,
    })
}

// ---------------------------------------------------------------------------
// EAN-13 (ISO/IEC 15420): 95 modules — guard, six digits (parity table over
// the leading digit), center, six digits (right codes), guard. The value is
// 13 digits with its check digit, or 12 digits (the check is computed).
// ---------------------------------------------------------------------------

const EAN13_L: [&str; 10] = [
    "0001101", "0011001", "0010011", "0111101", "0100011", "0110001", "0101111", "0111011",
    "0110111", "0001011",
];
const EAN13_G: [&str; 10] = [
    "0100111", "0110011", "0011011", "0100001", "0011101", "0111001", "0000101", "0010001",
    "0001001", "0010111",
];
const EAN13_R: [&str; 10] = [
    "1110010", "1100110", "1101100", "1000010", "1011100", "1001110", "1010000", "1000100",
    "1001000", "1110100",
];
/// The first digit's parity pattern for the six left digits (L/G).
const EAN13_PARITY: [&str; 10] = [
    "LLLLLL", "LLGLGG", "LLGGLG", "LLGGGL", "LGLLGG", "LGGLGL", "LGGGLL", "LGLGLL", "LGLGGL",
    "LGGLLG",
];

fn ean13_modules(value: &str) -> Result<BarcodeMatrix, String> {
    let digits: Vec<u8> = value
        .chars()
        .map(|c| c.to_digit(10).map(|d| d as u8))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| format!("ean13 needs digits only; value is {value:?}"))?;
    let (payload, check) = match digits.len() {
        13 => (digits[..12].to_vec(), digits[12]),
        12 => (digits.clone(), ean13_check_digit(&digits)),
        n => {
            return Err(format!(
                "ean13 needs 12 digits (check computed) or 13 with the check; got {n}"
            ))
        }
    };
    if ean13_check_digit(&payload) != check {
        return Err(format!(
            "ean13 check digit mismatch: {value:?} expects {}",
            ean13_check_digit(&payload)
        ));
    }
    let mut row: Vec<bool> = Vec::new();
    let bits = |pattern: &str, row: &mut Vec<bool>| {
        for c in pattern.chars() {
            row.push(c == '1');
        }
    };
    bits("101", &mut row); // left guard
    let parity = EAN13_PARITY[payload[0] as usize];
    for (i, digit) in payload[1..7].iter().enumerate() {
        let pattern = match parity.as_bytes()[i] {
            b'L' => EAN13_L[*digit as usize],
            _ => EAN13_G[*digit as usize],
        };
        bits(pattern, &mut row);
    }
    bits("01010", &mut row); // center
    for digit in payload[7..12].iter().chain(std::iter::once(&check)) {
        bits(EAN13_R[*digit as usize], &mut row);
    }
    bits("101", &mut row); // right guard
    Ok(BarcodeMatrix {
        rows: vec![row],
        quiet: BARCODE_QUIET_MODULES,
    })
}

fn ean13_check_digit(payload: &[u8]) -> u8 {
    // Weights 1/3 from the right of the payload (EAN-13: even 0-based
    // positions carry 1, odd carry 3 — the sum modulo 10 complements to 10).
    let sum: u32 = payload
        .iter()
        .enumerate()
        .map(|(i, d)| *d as u32 * if i % 2 == 0 { 1 } else { 3 })
        .sum();
    ((10 - sum % 10) % 10) as u8
}

// ---------------------------------------------------------------------------
// QR (ISO/IEC 18004): the module matrix comes from the `qrcode` crate (MIT,
// byte mode, zero dependencies with the optional encoders disabled).
// ---------------------------------------------------------------------------

fn qr_modules(value: &str) -> Result<BarcodeMatrix, String> {
    if value.is_empty() {
        return Err("qr needs a non-empty value".to_string());
    }
    let code = qrcode::QrCode::new(value.as_bytes())
        .map_err(|e| format!("qr could not encode {value:?}: {e}"))?;
    let width = code.width();
    let dark = code
        .to_colors()
        .into_iter()
        .map(|c| matches!(c, qrcode::Color::Dark))
        .collect::<Vec<_>>();
    let rows: Vec<Vec<bool>> = dark.chunks(width).map(|r| r.to_vec()).collect();
    Ok(BarcodeMatrix {
        rows,
        quiet: QR_QUIET_MODULES,
    })
}

// ---------------------------------------------------------------------------
// Draw surfaces
// ---------------------------------------------------------------------------

/// One merged dark run per row: (row, start, len) in module units — the
/// compact form the SVG and the PDF writer both iterate.
pub fn barcode_runs(matrix: &BarcodeMatrix) -> Vec<(usize, usize, usize)> {
    let mut runs = Vec::new();
    for (r, row) in matrix.rows.iter().enumerate() {
        let mut start = None;
        for (c, dark) in row.iter().enumerate() {
            if *dark && start.is_none() {
                start = Some(c);
            } else if !*dark {
                if let Some(s) = start.take() {
                    runs.push((r, s, c - s));
                }
            }
        }
        if let Some(s) = start {
            runs.push((r, s, row.len() - s));
        }
    }
    runs
}

/// The natural-size SVG (flow and table cells): explicit mm extents derived
/// from the module counts, viewBox in module units, one rect per merged run.
/// The quiet zone is part of the box (white, drawn by the page background).
pub fn barcode_svg_natural(
    id: &str,
    class: &str,
    style_css: &str,
    matrix: &BarcodeMatrix,
) -> String {
    let (w_mm, h_mm) = barcode_natural_mm(matrix);
    let style = if style_css.trim().is_empty() {
        String::new()
    } else {
        format!(" style=\"{style_css}\"")
    };
    let class = if class.trim().is_empty() {
        String::new()
    } else {
        format!(" class=\"{class}\"")
    };
    let id_attr = if id.is_empty() {
        String::new()
    } else {
        format!(
            " data-node-id=\"{}\"",
            rpt_export_core::css::escape_html(id)
        )
    };
    format!(
        "<svg{class}{id_attr} width=\"{}mm\" height=\"{}mm\" viewBox=\"0 0 {} {}\" shape-rendering=\"crispEdges\" fill=\"#000\"{style}>{}</svg>",
        rpt_export_core::positioned::mm_num(w_mm),
        rpt_export_core::positioned::mm_num(h_mm),
        matrix.total_width(),
        matrix.total_height(),
        barcode_rect_markup(matrix)
    )
}

/// The fill SVG (positioned inner content): 100% × 100% over the wrapper box,
/// stretched without aspect locking (the frame owns the geometry).
pub fn barcode_svg_fill(matrix: &BarcodeMatrix) -> String {
    format!(
        "<svg width=\"100%\" height=\"100%\" viewBox=\"0 0 {} {}\" preserveAspectRatio=\"none\" shape-rendering=\"crispEdges\" fill=\"#000\">{}</svg>",
        matrix.total_width(),
        matrix.total_height(),
        barcode_rect_markup(matrix)
    )
}

/// The frame-sized SVG (the engine-call host resolves framed nodes): the
/// explicit mm extents carry the geometry into wrappers and cells that do
/// not impose a box of their own.
pub fn barcode_svg_frame(matrix: &BarcodeMatrix, width_mm: f64, height_mm: f64) -> String {
    format!(
        "<svg width=\"{}mm\" height=\"{}mm\" viewBox=\"0 0 {} {}\" preserveAspectRatio=\"none\" shape-rendering=\"crispEdges\" fill=\"#000\">{}</svg>",
        rpt_export_core::positioned::mm_num(width_mm),
        rpt_export_core::positioned::mm_num(height_mm),
        matrix.total_width(),
        matrix.total_height(),
        barcode_rect_markup(matrix)
    )
}

fn barcode_natural_mm(matrix: &BarcodeMatrix) -> (f64, f64) {
    let w = matrix.total_width() as f64 * BARCODE_MODULE_MM;
    let h = if matrix.rows.len() == 1 {
        BARCODE_HEIGHT_MM
    } else {
        matrix.total_height() as f64 * BARCODE_MODULE_MM
    };
    (w, h)
}

fn barcode_rect_markup(matrix: &BarcodeMatrix) -> String {
    let quiet = matrix.quiet as f64;
    barcode_runs(matrix)
        .into_iter()
        .map(|(r, start, len)| {
            format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"1\"/>",
                rpt_export_core::positioned::mm_num(quiet + start as f64),
                rpt_export_core::positioned::mm_num(matrix.row_y(r)),
                len
            )
        })
        .collect()
}

/// The PDF rects for one barcode box in top-based points: the module grid
/// scales to the box extents (flow: the natural mm sizes; positioned: the
/// frame box). Merged runs keep the op count proportional to the symbol.
pub fn barcode_rect_ops(
    matrix: &BarcodeMatrix,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let total_x = matrix.total_width().max(1) as f64;
    let total_y = matrix.total_height().max(1) as f64;
    let quiet = matrix.quiet as f64;
    let mw = w / total_x;
    let mh = h / total_y;
    barcode_runs(matrix)
        .into_iter()
        .map(|(r, start, len)| {
            (
                x + (quiet + start as f64) * mw,
                y + matrix.row_y(r) * mh,
                len as f64 * mw,
                mh,
            )
        })
        .collect()
}
