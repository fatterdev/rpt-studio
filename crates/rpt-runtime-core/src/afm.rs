//! Base-14 PDF character widths and font metrics.
//!
//! The v2 PDF writer renders with the PDF **base-14 fonts** and `WinAnsiEncoding`
//! (font strategy per [docs/RUNTIME.md](../../docs/RUNTIME.md)): no font files are
//! embedded, so there is no licensing question and no bundle weight, at the cost
//! of Latin-script-only output. Widths follow the standard Adobe AFM tables for
//! the ASCII range; WinAnsi accented letters take their base-letter width (which
//! matches the AFM value for the vast majority of Latin-1 letters) and rarely
//! used glyphs use their closest standard width. Kerning and OpenType shaping
//! are not applied — positions are advance-width based.

/// Render faces (the base-14 fonts the writer can select). Oblique/bold-oblique
/// faces share their upright variant's widths (true per AFM); Courier is fixed
/// pitch (600 for every glyph).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Helvetica,
    HelveticaBold,
    HelveticaOblique,
    HelveticaBoldOblique,
    TimesRoman,
    TimesBold,
    TimesItalic,
    TimesBoldItalic,
    Courier,
    CourierBold,
    CourierOblique,
    CourierBoldOblique,
}

impl Face {
    /// PDF `/BaseFont` name.
    pub fn base_font_name(self) -> &'static str {
        match self {
            Face::Helvetica => "Helvetica",
            Face::HelveticaBold => "Helvetica-Bold",
            Face::HelveticaOblique => "Helvetica-Oblique",
            Face::HelveticaBoldOblique => "Helvetica-BoldOblique",
            Face::TimesRoman => "Times-Roman",
            Face::TimesBold => "Times-Bold",
            Face::TimesItalic => "Times-Italic",
            Face::TimesBoldItalic => "Times-BoldItalic",
            Face::Courier => "Courier",
            Face::CourierBold => "Courier-Bold",
            Face::CourierOblique => "Courier-Oblique",
            Face::CourierBoldOblique => "Courier-BoldOblique",
        }
    }

    /// The face whose width table applies (obliques share the upright widths).
    fn width_face(self) -> WidthFace {
        match self {
            Face::Helvetica | Face::HelveticaOblique => WidthFace::Helvetica,
            Face::HelveticaBold | Face::HelveticaBoldOblique => WidthFace::HelveticaBold,
            Face::TimesRoman | Face::TimesItalic => WidthFace::Times,
            Face::TimesBold | Face::TimesBoldItalic => WidthFace::TimesBold,
            Face::Courier | Face::CourierBold | Face::CourierOblique | Face::CourierBoldOblique => {
                WidthFace::Courier
            }
        }
    }

    /// Intrinsic font metrics (fractions of the em, from the AFM files).
    pub fn ascent(self) -> f64 {
        match self.width_face() {
            WidthFace::Helvetica | WidthFace::HelveticaBold => 0.718,
            WidthFace::Times | WidthFace::TimesBold => 0.683,
            WidthFace::Courier => 0.629,
        }
    }

    pub fn descent(self) -> f64 {
        match self.width_face() {
            WidthFace::Helvetica | WidthFace::HelveticaBold => 0.207,
            WidthFace::Times | WidthFace::TimesBold => 0.217,
            WidthFace::Courier => 0.157,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FontMetrics {
    /// AFM values for the `/FontDescriptor`.
    pub italic_angle: f64,
    pub flags: i64,
    pub font_bbox: [i64; 4],
    pub cap_height: i64,
    pub stem_v: i64,
}

pub fn font_metrics(face: Face) -> FontMetrics {
    let (italic_angle, flags) = match face {
        Face::Helvetica => (0.0, 32),
        Face::HelveticaBold => (0.0, 32),
        Face::HelveticaOblique => (-12.0, 96),
        Face::HelveticaBoldOblique => (-12.0, 96),
        Face::TimesRoman => (0.0, 34),
        Face::TimesBold => (0.0, 34),
        Face::TimesItalic => (-15.0, 98),
        Face::TimesBoldItalic => (-15.0, 98),
        Face::Courier => (0.0, 33),
        Face::CourierBold => (0.0, 33),
        Face::CourierOblique => (-12.0, 97),
        Face::CourierBoldOblique => (-12.0, 97),
    };
    let (font_bbox, cap_height, stem_v) = match face.width_face() {
        WidthFace::Helvetica => ([-166, -225, 1000, 931], 718, 88),
        WidthFace::HelveticaBold => ([-170, -228, 1003, 962], 718, 140),
        WidthFace::Times => ([-168, -218, 1000, 898], 662, 84),
        WidthFace::TimesBold => ([-168, -218, 1000, 935], 676, 139),
        WidthFace::Courier => ([-23, -250, 715, 805], 562, 84),
    };
    FontMetrics {
        italic_angle,
        flags,
        font_bbox,
        cap_height,
        stem_v,
    }
}

#[derive(Debug, Clone, Copy)]
enum WidthFace {
    Helvetica,
    HelveticaBold,
    Times,
    TimesBold,
    Courier,
}

// Standard AFM widths for WinAnsi codes 32..=126 (index 0 = code 32).
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

const HELVETICA_BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667,
    611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556,
    278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];

const TIMES: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611,
    556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722,
    722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500,
    278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];

const TIMES_BOLD: [u16; 95] = [
    250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, 930, 722, 667, 722, 722, 667,
    611, 778, 778, 389, 500, 778, 667, 944, 722, 778, 611, 778, 722, 556, 667, 722, 722, 1000, 722,
    722, 667, 333, 278, 333, 581, 500, 333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556,
    278, 833, 556, 500, 556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520,
];

/// Width (1/1000 em) of a WinAnsi byte. `0` marks codes WinAnsi never renders
/// (the encoder replaces unsupported characters with `?` before this runs).
pub fn char_width(face: Face, code: u8) -> u16 {
    if code < 32 {
        return 0;
    }
    if code <= 126 {
        return match face.width_face() {
            WidthFace::Helvetica => HELVETICA[(code - 32) as usize],
            WidthFace::HelveticaBold => HELVETICA_BOLD[(code - 32) as usize],
            WidthFace::Times => TIMES[(code - 32) as usize],
            WidthFace::TimesBold => TIMES_BOLD[(code - 32) as usize],
            WidthFace::Courier => 600,
        };
    }
    if let Some(w) = special_width(face, code) {
        return w;
    }
    // Latin-1 accented letters render at their base-letter width (the AFM value
    // for nearly all of them).
    base_letter(code)
        .map(|base| char_width(face, base))
        .unwrap_or(0)
}

/// Accumulated advance width of encoded text in points.
pub fn string_width(face: Face, bytes: &[u8], size: f64, letter_spacing: f64) -> f64 {
    let units: u64 = bytes.iter().map(|&b| char_width(face, b) as u64).sum();
    units as f64 / 1000.0 * size + letter_spacing * bytes.len() as f64
}

fn base_letter(code: u8) -> Option<u8> {
    Some(match code {
        0xC0..=0xC5 => b'A',
        0xC7 => b'C',
        0xC8..=0xCB => b'E',
        0xCC..=0xCF => b'I',
        0xD1 => b'N',
        0xD2..=0xD6 => b'O',
        0xD8 => b'O',
        0xD9..=0xDC => b'U',
        0xDD => b'Y',
        0xE0..=0xE5 => b'a',
        0xE7 => b'c',
        0xE8..=0xEB => b'e',
        0xEC..=0xEF => b'i',
        0xF1 => b'n',
        0xF2..=0xF6 => b'o',
        0xF8 => b'o',
        0xF9..=0xFC => b'u',
        0xFD | 0xFF => b'y',
        0xB5 => b'u',
        0xAA => b'a',
        0xBA => b'o',
        0xF0 => b'd',
        0xFE => b'p',
        0xA6 => b'|',
        0xA1 => b'!',
        0xAD => b'-',
        0xD0 => b'D',
        0x8A => b'S',
        0x8E => b'Z',
        0x9A => b's',
        0x9E => b'z',
        0x9F => b'Y',
        _ => return None,
    })
}

/// WinAnsi glyphs with widths that differ from their base letter, plus the
/// 0x80..=0x9F range. Codes rendered at their base-letter width (`¡`, `Ð`,
/// `Š`, `Œ`-less accents, …) are handled by `base_letter` instead.
fn special_width(face: Face, code: u8) -> Option<u16> {
    let sans = matches!(
        face.width_face(),
        WidthFace::Helvetica | WidthFace::HelveticaBold
    );
    let bold = matches!(
        face.width_face(),
        WidthFace::HelveticaBold | WidthFace::TimesBold
    );
    Some(match (code, sans, bold) {
        // 0x80..=0x9F (WinAnsi extra range).
        (0x80, true, _) => 556,     // €
        (0x80, false, _) => 500,    // €
        (0x82, true, _) => 222,     // ‚
        (0x82, false, _) => 250,    // ‚
        (0x83, true, _) => 556,     // ƒ
        (0x83, false, _) => 500,    // ƒ
        (0x84, true, _) => 333,     // „
        (0x84, false, _) => 500,    // „
        (0x85, _, _) => 1000,       // …
        (0x86, true, _) => 556,     // †
        (0x86, false, _) => 500,    // †
        (0x87, true, _) => 556,     // ‡
        (0x87, false, _) => 500,    // ‡
        (0x88, _, _) => 333,        // ˆ
        (0x89, _, _) => 1000,       // ‰
        (0x8B, true, _) => 222,     // ‹
        (0x8B, false, _) => 333,    // ‹
        (0x8C, _, _) => 1000,       // Œ
        (0x91, true, false) => 191, // '
        (0x91, true, true) => 278,  // '
        (0x91, false, _) => 333,    // '
        (0x92, true, false) => 222, // '
        (0x92, true, true) => 278,  // '
        (0x92, false, _) => 333,    // '
        (0x93, true, _) => 333,     // "
        (0x93, false, _) => 500,    // "
        (0x94, true, _) => 333,     // "
        (0x94, false, _) => 500,    // "
        (0x95, _, _) => 350,        // •
        (0x96, true, _) => 556,     // –
        (0x96, false, _) => 500,    // –
        (0x97, _, _) => 1000,       // —
        (0x98, _, _) => 333,        // ˜
        (0x99, true, _) => 1000,    // ™
        (0x99, false, _) => 980,    // ™
        (0x9B, true, _) => 222,     // ›
        (0x9B, false, _) => 333,    // ›
        (0x9C, true, _) => 889,     // œ
        (0x9C, false, _) => 722,    // œ
        // 0x9E ž, 0x9F Ÿ — base letters (z / Y).
        // Latin-1 punctuation/symbols.
        (0xA3 | 0xA4 | 0xA5 | 0xA2, true, _) => 556, // £ ¤ ¥ ¢
        (0xA3 | 0xA4 | 0xA5 | 0xA2, false, _) => 500,
        (0xA7, true, _) => 556,                   // §
        (0xA7, false, _) => 500,                  // §
        (0xA8 | 0xAF | 0xB4 | 0xB8, _, _) => 333, // ¨ ¯ ´ ¸
        (0xA9 | 0xAE, true, _) => 737,            // © ®
        (0xA9 | 0xAE, false, _) => 780,
        (0xAB | 0xBB, true, _) => 556, // « »
        (0xAB | 0xBB, false, _) => 500,
        (0xAC, true, _) => 584,            // ¬
        (0xAC, false, _) => 713,           // ¬
        (0xB0, _, _) => 400,               // °
        (0xB1, true, _) => 584,            // ±
        (0xB1, false, _) => 564,           // ±
        (0xB2 | 0xB3 | 0xB9, _, _) => 333, // ² ³ ¹
        (0xB6, true, _) => 556,            // ¶
        (0xB6, false, _) => 500,           // ¶
        (0xB7, true, _) => 278,            // ·
        (0xB7, false, _) => 250,           // ·
        (0xBC | 0xBD | 0xBE, _, _) => 834, // ¼ ½ ¾
        (0xBF, true, _) => 556,            // ¿
        (0xBF, false, _) => 444,           // ¿
        (0xD7 | 0xF7, true, _) => 584,     // × ÷
        (0xD7 | 0xF7, false, _) => 564,
        (0xDF, true, _) => 556,  // ß
        (0xDF, false, _) => 500, // ß
        (0xE6, true, _) => 889,  // æ
        (0xE6, false, _) => 722, // æ
        (0xC6, _, _) => 889,     // Æ
        _ => return None,
    })
}
