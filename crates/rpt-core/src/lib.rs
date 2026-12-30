//! rpt-studio Project IR — serde types mirroring `docs/ir-schema.json`.
//!
//! `schemaVersion "0"` = flow layout; `"1"` = positioned layout (`document.layout
//! = "positioned"`, a `frame` on every node — docs/FORMAT.md, EXECUTIVE-PLAN §3.1).
//!
//! The v2 core model (`schemaVersion "2"`, D015) lives in [`v2`]: the semantic
//! node model, the in-memory v0/v1 migration, structured validation, the
//! micrometre-exact grid and the asset layer. The types in this root module are
//! the legacy readers/consumers that still speak `"0"`/`"1"`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

pub mod container;
pub mod diagnostic;
pub mod format;
pub mod redact;
pub mod units;
pub mod v2;
pub mod xml;

pub use diagnostic::{Diagnostic, DiagnosticSeverity, codes as diagnostic_codes};

/// Base64 (RFC 4648, standard alphabet with padding) for the `assets[]`
/// registry (D014 / WP9, docs/FORMAT.md §Images): importers encode, consumers
/// decode. No external dependency — the alphabet is small and the ledger rule
/// (hash only, never the bytes) keeps this off the hot path.
pub mod b64 {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(data: &[u8]) -> String {
        let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
        for chunk in data.chunks(3) {
            let b = [
                chunk[0],
                chunk.get(1).copied().unwrap_or(0),
                chunk.get(2).copied().unwrap_or(0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            out.push(ALPHABET[(n >> 18) as usize & 63] as char);
            out.push(ALPHABET[(n >> 12) as usize & 63] as char);
            out.push(if chunk.len() > 1 {
                ALPHABET[(n >> 6) as usize & 63] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                ALPHABET[n as usize & 63] as char
            } else {
                '='
            });
        }
        out
    }

    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let mut value = 0u32;
        let mut bits = 0u32;
        let mut out = Vec::with_capacity(text.len() / 4 * 3);
        for ch in text.bytes() {
            let digit = match ch {
                b'A'..=b'Z' => ch - b'A',
                b'a'..=b'z' => ch - b'a' + 26,
                b'0'..=b'9' => ch - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
                _ => return None,
            };
            value = (value << 6) | u32::from(digit);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((value >> bits) as u8);
            }
        }
        Some(out)
    }
}

/// The sha256 of `bytes` as lowercase hex — the loss-ledger redaction rule for
/// media payloads (docs/FORMAT.md §Loss ledger: the ledger keeps the hash,
/// never the base64).
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Flow-layout schema version (Paged.js-chunked documents).
pub const IR_SCHEMA_VERSION_FLOW: &str = "0";
/// Positioned-layout schema version (frames on every node).
pub const IR_SCHEMA_VERSION_POSITIONED: &str = "1";
/// Versions this reader accepts (`docs/ir-schema.json`).
pub const SUPPORTED_SCHEMA_VERSIONS: [&str; 2] = ["0", "1"];

/// Kept for pre-WP3 producers: the flow version. New code should pick
/// [`IR_SCHEMA_VERSION_FLOW`] / [`IR_SCHEMA_VERSION_POSITIONED`] from the layout.
pub const IR_SCHEMA_VERSION: &str = IR_SCHEMA_VERSION_FLOW;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// Content flows; Paged.js chunks it in the preview (schema `"0"`).
    #[default]
    Flow,
    /// Every node carries a `frame`; the runtime paginates (schema `"1"`).
    Positioned,
}

impl Layout {
    pub fn as_str(&self) -> &'static str {
        match self {
            Layout::Flow => "flow",
            Layout::Positioned => "positioned",
        }
    }

    pub fn schema_version(&self) -> &'static str {
        match self {
            Layout::Flow => IR_SCHEMA_VERSION_FLOW,
            Layout::Positioned => IR_SCHEMA_VERSION_POSITIONED,
        }
    }
}

// ---------------------------------------------------------------------------
// Node style (WP6, EXECUTIVE-PLAN §3.5): a closed struct, not a free map.
// A source attribute with no field here is an `Open` ledger row at import
// time; an unknown key in a file is a hard read error — nothing ever looks
// saved while being ignored (`loss.style.map` is closed). Frames never
// disguise as margin keys and visibility never as `display` (§4 sinks).
// ---------------------------------------------------------------------------

/// Horizontal text alignment (`hAlign`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HAlign {
    Left,
    Center,
    Right,
    Justify,
}

/// Casing applied to the rendered words (`textTransform`, CSS values). A text
/// style, not a placement sink: every consumer renders it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextTransform {
    Uppercase,
    Lowercase,
    Capitalize,
}

/// Vertical alignment inside the node box (`vAlign`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VAlign {
    Top,
    Middle,
    Bottom,
}

/// Border line style (CSS subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BorderLineStyle {
    Solid,
    Dashed,
    Dotted,
    Double,
}

/// One border side; `width` in pt (print convention, like `fontSize`),
/// `color` in CSS syntax (absent = currentColor).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BorderSide {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<BorderLineStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Box padding per side, mm.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StylePadding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<f64>,
}

/// Forced break control (D013; `"auto"` is the absent value).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BreakMode {
    Page,
    Avoid,
}

/// The closed style struct on `Node::style_hints` (`styleHints`). Lengths:
/// `fontSize` and border widths in pt; `letterSpacing` and `padding` in mm.
/// Colors are CSS syntax strings as authored; consumers that cannot parse a
/// color ignore the declaration, never invent one.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Font size in pt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strike: Option<bool>,
    /// CSS `text-transform`: casing applied to the rendered words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_transform: Option<TextTransform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_top: Option<BorderSide>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_right: Option<BorderSide>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_bottom: Option<BorderSide>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_left: Option<BorderSide>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<StylePadding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h_align: Option<HAlign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v_align: Option<VAlign>,
    /// Extra tracking in mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter_spacing: Option<f64>,
    /// Line-height ratio (multiple of the font size).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub break_before: Option<BreakMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub break_after: Option<BreakMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_with_next: Option<bool>,
    /// Grow-to-fit height (PR3, docs/FORMAT.md §Layout behavior tokens): the
    /// positioned runtime measures the node's content and grows the frame
    /// downward; the following body siblings/rows shift. Positioned-only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_grow: Option<bool>,
    /// Rotated text in degrees counter-clockwise: the closed set
    /// `0 | 90 | 180 | 270`. Positioned-only; text/field leaves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_rotation: Option<u16>,
    /// Drop-shadow preset behind the node box (positioned-only, PR3): offset
    /// 1.5 mm right/down, no blur, 35% black.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_shadow: Option<bool>,
    /// Corner radius in mm (positioned-only, PR3): a square radius, clamped by
    /// the box half-extents at paint time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f64>,
}

impl NodeStyle {
    /// No declaration set: producers attach `None` instead of an empty struct
    /// (an empty `styleHints: {}` object never reaches the file).
    pub fn is_empty(&self) -> bool {
        self == &NodeStyle::default()
    }

    /// `None` when empty — the canonical attach shape for importers/designers.
    pub fn into_option(self) -> Option<Self> {
        if self.is_empty() { None } else { Some(self) }
    }

    /// The grow-to-fit intent (PR3): `true` only when explicitly set.
    pub fn can_grow(&self) -> bool {
        self.can_grow == Some(true)
    }

    /// The effective text rotation (PR3): the closed set, 0 when absent.
    pub fn text_rotation_deg(&self) -> u16 {
        self.text_rotation.unwrap_or(0)
    }

    /// The drop-shadow preset (PR3): `true` only when explicitly set.
    pub fn drop_shadow(&self) -> bool {
        self.drop_shadow == Some(true)
    }

    /// The corner radius in mm (PR3): 0 when absent.
    pub fn corner_radius_mm(&self) -> f64 {
        self.corner_radius.unwrap_or(0.0)
    }

    /// Overlays `patch` on top of this style (PR5, docs/FORMAT.md
    /// §Conditional styles): every property the patch declares wins, every
    /// absent one keeps the base declaration. Border sides merge field by
    /// field (a rule that only sets the border color keeps the base width and
    /// line style).
    pub fn overlay(&mut self, patch: &NodeStyle) {
        macro_rules! take {
            ($($field:ident),* $(,)?) => {
                $(
                    if patch.$field.is_some() {
                        self.$field = patch.$field.clone();
                    }
                )*
            };
        }
        take!(
            font_family,
            font_size,
            bold,
            italic,
            underline,
            strike,
            text_transform,
            color,
            background,
            h_align,
            v_align,
            letter_spacing,
            line_height,
            break_before,
            break_after,
            keep_with_next,
            can_grow,
            text_rotation,
            drop_shadow,
            corner_radius,
        );
        if let Some(padding) = &patch.padding {
            let base = self.padding.get_or_insert_with(StylePadding::default);
            if padding.top.is_some() {
                base.top = padding.top;
            }
            if padding.right.is_some() {
                base.right = padding.right;
            }
            if padding.bottom.is_some() {
                base.bottom = padding.bottom;
            }
            if padding.left.is_some() {
                base.left = padding.left;
            }
        }
        for (base, patch) in [
            (&mut self.border_top, &patch.border_top),
            (&mut self.border_right, &patch.border_right),
            (&mut self.border_bottom, &patch.border_bottom),
            (&mut self.border_left, &patch.border_left),
        ] {
            if let Some(patch) = patch {
                match base {
                    Some(side) => {
                        if patch.style.is_some() {
                            side.style = patch.style;
                        }
                        if patch.color.is_some() {
                            side.color = patch.color.clone();
                        }
                        if patch.width.is_some() {
                            side.width = patch.width;
                        }
                    }
                    None => *base = Some(patch.clone()),
                }
            }
        }
    }
}

impl<'de> Deserialize<'de> for NodeStyle {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = serde_json::Map::<String, serde_json::Value>::deserialize(deserializer)?;
        node_style_from_map(map).map_err(serde::de::Error::custom)
    }
}

/// Reads the struct shape plus the pre-WP6 map keys (migrated, documented in
/// docs/FORMAT.md §styleHints). Anything else — including the retired §4 sinks
/// (`margin*`, `width`, `display`) — is a loud error.
fn node_style_from_map(
    map: serde_json::Map<String, serde_json::Value>,
) -> Result<NodeStyle, String> {
    let mut style = NodeStyle::default();
    for (key, value) in &map {
        match key.as_str() {
            "fontFamily" => style.font_family = Some(style_string(key, value)?),
            "fontSize" => style.font_size = Some(style_len(key, value, LenUnit::Pt)?),
            "bold" => style.bold = Some(style_bool(key, value)?),
            "italic" => style.italic = Some(style_bool(key, value)?),
            "underline" => style.underline = Some(style_bool(key, value)?),
            "strike" => style.strike = Some(style_bool(key, value)?),
            "textTransform" => style.text_transform = Some(style_text_transform(value)?),
            "keepWithNext" => style.keep_with_next = Some(style_bool(key, value)?),
            "color" => style.color = Some(style_string(key, value)?),
            "background" => style.background = Some(style_string(key, value)?),
            "borderTop" => style.border_top = Some(style_border_side(key, value)?),
            "borderRight" => style.border_right = Some(style_border_side(key, value)?),
            "borderBottom" => style.border_bottom = Some(style_border_side(key, value)?),
            "borderLeft" => style.border_left = Some(style_border_side(key, value)?),
            "padding" => style.padding = Some(style_padding(value)?),
            "hAlign" => style.h_align = Some(style_halign(value)?),
            "vAlign" => style.v_align = Some(style_valign(value)?),
            "letterSpacing" => {
                style.letter_spacing = Some(style_len(key, value, LenUnit::Mm)?);
            }
            "lineHeight" => style.line_height = Some(style_ratio(key, value)?),
            "breakBefore" => style.break_before = Some(style_break_mode(key, value)?),
            "breakAfter" => style.break_after = Some(style_break_mode(key, value)?),
            // PR3 layout behavior tokens (docs/FORMAT.md §Layout behavior
            // tokens): closed values, never a free angle/radius.
            "canGrow" => style.can_grow = Some(style_bool(key, value)?),
            "textRotation" => style.text_rotation = Some(style_rotation(value)?),
            "dropShadow" => style.drop_shadow = Some(style_bool(key, value)?),
            "cornerRadius" => style.corner_radius = Some(style_radius(key, value)?),
            // Pre-WP6 map keys written by the old importers (docs/FORMAT.md).
            "fontWeight" => style.bold = legacy_font_weight(value),
            "fontStyle" => style.italic = legacy_font_style(value),
            "textDecoration" => {
                let (underline, strike) = legacy_text_decoration(value)?;
                if underline {
                    style.underline = Some(true);
                }
                if strike {
                    style.strike = Some(true);
                }
            }
            "textAlign" => style.h_align = Some(style_halign(value)?),
            "backgroundColor" => style.background = Some(style_string(key, value)?),
            "margin" | "marginTop" | "marginRight" | "marginBottom" | "marginLeft" | "width"
            | "display" => {
                return Err(format!(
                    "styleHints key {key:?} is a retired sink (EXECUTIVE-PLAN §4): \
                     placement lives on `frame`, visibility on conditions — it is \
                     not a style attribute"
                ));
            }
            other => {
                return Err(format!(
                    "unknown styleHints key {other:?}; the WP6 struct accepts \
                     fontFamily, fontSize, bold, italic, underline, strike, \
                     textTransform, color, background, borderTop/Right/Bottom/Left, \
                     padding, hAlign, vAlign, letterSpacing, lineHeight, \
                     breakBefore, breakAfter, keepWithNext, canGrow, textRotation, \
                     dropShadow, cornerRadius"
                ));
            }
        }
    }
    Ok(style)
}

/// Unit a style length is stored in (`fontSize`/border widths pt; the rest mm).
#[derive(Debug, Clone, Copy)]
enum LenUnit {
    Pt,
    Mm,
}

fn style_string(key: &str, value: &serde_json::Value) -> Result<String, String> {
    value
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| format!("styleHints key {key:?} expects a string"))
}

fn style_bool(key: &str, value: &serde_json::Value) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("styleHints key {key:?} expects a boolean"))
}

/// Numeric length, or a string with a CSS unit, normalized to `target`.
fn style_len(key: &str, value: &serde_json::Value, target: LenUnit) -> Result<f64, String> {
    use serde_json::Value;
    let err = || format!("styleHints key {key:?} expects a number or a CSS length string");
    let (v, unit) = match value {
        Value::Number(n) => (n.as_f64().ok_or_else(err)?, ""),
        Value::String(s) => {
            let s = s.trim();
            let split = s
                .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
                .unwrap_or(s.len());
            (
                s[..split].parse::<f64>().map_err(|_| err())?,
                s[split..].trim(),
            )
        }
        _ => return Err(err()),
    };
    // Bare numbers keep the field's own unit (importers wrote numbers); strings
    // carry a CSS absolute unit and convert.
    let pt = match unit.to_ascii_lowercase().as_str() {
        "" => match target {
            LenUnit::Pt => v,
            LenUnit::Mm => v * 72.0 / 25.4,
        },
        "pt" => v,
        "mm" => v * 72.0 / 25.4,
        "cm" => v * 72.0 / 2.54,
        "in" => v * 72.0,
        "px" => v * 0.75,
        _ => return Err(err()),
    };
    Ok(match target {
        LenUnit::Pt => pt,
        LenUnit::Mm => pt * 25.4 / 72.0,
    })
}

fn style_ratio(key: &str, value: &serde_json::Value) -> Result<f64, String> {
    use serde_json::Value;
    match value {
        Value::Number(n) => n
            .as_f64()
            .ok_or_else(|| format!("styleHints key {key:?} expects a number")),
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("styleHints key {key:?} expects a number")),
        _ => Err(format!("styleHints key {key:?} expects a number")),
    }
}

fn style_halign(value: &serde_json::Value) -> Result<HAlign, String> {
    match value
        .as_str()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "left" | "start" => Ok(HAlign::Left),
        "center" => Ok(HAlign::Center),
        "right" | "end" => Ok(HAlign::Right),
        "justify" => Ok(HAlign::Justify),
        other => Err(format!("styleHints hAlign: unknown alignment {other:?}")),
    }
}

fn style_valign(value: &serde_json::Value) -> Result<VAlign, String> {
    match value
        .as_str()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "top" => Ok(VAlign::Top),
        "middle" | "center" => Ok(VAlign::Middle),
        "bottom" => Ok(VAlign::Bottom),
        other => Err(format!("styleHints vAlign: unknown alignment {other:?}")),
    }
}

fn style_text_transform(value: &serde_json::Value) -> Result<TextTransform, String> {
    match value
        .as_str()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "uppercase" => Ok(TextTransform::Uppercase),
        "lowercase" => Ok(TextTransform::Lowercase),
        "capitalize" => Ok(TextTransform::Capitalize),
        other => Err(format!(
            "styleHints textTransform: unknown value {other:?} \
             (uppercase, lowercase, capitalize)"
        )),
    }
}

fn style_break_mode(key: &str, value: &serde_json::Value) -> Result<BreakMode, String> {
    match value
        .as_str()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "page" => Ok(BreakMode::Page),
        "avoid" => Ok(BreakMode::Avoid),
        other => Err(format!(
            "styleHints key {key:?}: unknown break mode {other:?} (\"auto\" stays absent)"
        )),
    }
}

/// The closed text-rotation set (PR3): 0/90/180/270 degrees counter-clockwise.
fn style_rotation(value: &serde_json::Value) -> Result<u16, String> {
    let angle = match value {
        serde_json::Value::Number(n) => n.as_u64(),
        serde_json::Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    };
    match angle {
        Some(angle @ (0 | 90 | 180 | 270)) => Ok(angle as u16),
        Some(other) => Err(format!(
            "styleHints textRotation: {other} is outside the closed set 0|90|180|270"
        )),
        None => Err(
            "styleHints textRotation expects an integer degree value from 0|90|180|270".to_string(),
        ),
    }
}

/// A corner radius in mm: finite and non-negative.
fn style_radius(key: &str, value: &serde_json::Value) -> Result<f64, String> {
    let radius = match value {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    match radius {
        Some(radius) if radius.is_finite() && radius >= 0.0 => Ok(radius),
        Some(other) => Err(format!(
            "styleHints key {key:?}: corner radius {other} must be a non-negative length in mm"
        )),
        None => Err(format!(
            "styleHints key {key:?} expects a non-negative length in mm"
        )),
    }
}

/// Object shape, or the legacy CSS shorthand string (`"0.5pt solid #000"`).
fn style_border_side(key: &str, value: &serde_json::Value) -> Result<BorderSide, String> {
    use serde_json::Value;
    match value {
        Value::Object(_) => serde_json::from_value(value.clone())
            .map_err(|e| format!("styleHints key {key:?}: {e}")),
        Value::String(s) => {
            let mut side = BorderSide::default();
            let mut color_tokens: Vec<&str> = Vec::new();
            for token in s.split_whitespace() {
                match token.to_ascii_lowercase().as_str() {
                    "solid" => side.style = Some(BorderLineStyle::Solid),
                    "dashed" => side.style = Some(BorderLineStyle::Dashed),
                    "dotted" => side.style = Some(BorderLineStyle::Dotted),
                    "double" => side.style = Some(BorderLineStyle::Double),
                    t if t.starts_with(|c: char| c.is_ascii_digit() || c == '.') => {
                        side.width = Some(style_len(
                            key,
                            &Value::String(token.to_string()),
                            LenUnit::Pt,
                        )?);
                    }
                    _ => color_tokens.push(token),
                }
            }
            if !color_tokens.is_empty() {
                side.color = Some(color_tokens.join(" "));
            }
            Ok(side)
        }
        _ => Err(format!(
            "styleHints key {key:?} expects a border object or shorthand string"
        )),
    }
}

/// Object shape, or the legacy CSS shorthand (number = all sides mm; string of
/// 1–4 lengths in CSS order: all / tb lr / t lr b / t r b l).
fn style_padding(value: &serde_json::Value) -> Result<StylePadding, String> {
    use serde_json::Value;
    let err = || "styleHints padding expects an object or a CSS shorthand".to_string();
    match value {
        Value::Object(_) => serde_json::from_value(value.clone()).map_err(|e| format!("{e}")),
        Value::Number(n) => {
            let v = n.as_f64().ok_or_else(err)?;
            Ok(StylePadding {
                top: Some(v),
                right: Some(v),
                bottom: Some(v),
                left: Some(v),
            })
        }
        Value::String(s) => {
            let lengths: Vec<f64> = s
                .split_whitespace()
                .map(|t| style_len("padding", &Value::String(t.to_string()), LenUnit::Mm))
                .collect::<Result<_, _>>()?;
            let mut padding = StylePadding::default();
            match lengths.as_slice() {
                [a] => {
                    padding.top = Some(*a);
                    padding.right = Some(*a);
                    padding.bottom = Some(*a);
                    padding.left = Some(*a);
                }
                [tb, lr] => {
                    padding.top = Some(*tb);
                    padding.bottom = Some(*tb);
                    padding.right = Some(*lr);
                    padding.left = Some(*lr);
                }
                [t, lr, b] => {
                    padding.top = Some(*t);
                    padding.right = Some(*lr);
                    padding.bottom = Some(*b);
                    padding.left = Some(*lr);
                }
                [t, r, b, l] => {
                    padding.top = Some(*t);
                    padding.right = Some(*r);
                    padding.bottom = Some(*b);
                    padding.left = Some(*l);
                }
                _ => return Err(err()),
            }
            Ok(padding)
        }
        _ => Err(err()),
    }
}

/// Legacy `fontWeight`: 600+/"bold" → bold. "normal"/lighter weights carry no
/// information over the absent value.
fn legacy_font_weight(value: &serde_json::Value) -> Option<bool> {
    use serde_json::Value;
    let bold = match value {
        Value::Number(n) => n.as_f64().is_some_and(|v| v >= 600.0),
        Value::String(s) => {
            s.eq_ignore_ascii_case("bold")
                || s.trim().parse::<f64>().ok().is_some_and(|v| v >= 600.0)
        }
        _ => false,
    };
    bold.then_some(true)
}

/// Legacy `fontStyle`: italic/oblique → italic; "normal" stays absent.
fn legacy_font_style(value: &serde_json::Value) -> Option<bool> {
    let s = value.as_str()?;
    (s.eq_ignore_ascii_case("italic") || s.eq_ignore_ascii_case("oblique")).then_some(true)
}

/// Legacy `textDecoration`: space-separated tokens ("underline line-through").
fn legacy_text_decoration(value: &serde_json::Value) -> Result<(bool, bool), String> {
    let s = value
        .as_str()
        .ok_or_else(|| "styleHints textDecoration expects a string".to_string())?;
    let mut underline = false;
    let mut strike = false;
    for token in s.split_whitespace() {
        match token.to_ascii_lowercase().as_str() {
            "underline" => underline = true,
            "line-through" => strike = true,
            "none" => {}
            other => {
                return Err(format!(
                    "styleHints textDecoration: unknown token {other:?}"
                ));
            }
        }
    }
    Ok((underline, strike))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrError {
    InvalidNodeId(String),
    TextNodeWithoutText(String),
    UnsupportedSchemaVersion(String),
    DuplicateNodeId(String),
    UnknownBindingNode(String),
    BindingTargetNotField(String),
    EmptyBindingPath(String),
    UnknownRepeatNode(String),
    RepeatTargetNotRepeat(String),
    EmptyRepeatBinding(String),
    UnknownConditionNode(String),
    ConditionTargetNotConditional(String),
    EmptyConditionPath(String),
    ConditionValueMissing(String),
    ConditionValueNotApplicable(String),
    ConditionValueNotScalar(String),
    DuplicateFieldPath(String),
    EmptyFieldDefinition,
    LossEntryIncomplete(String),
    LossOccurrenceMismatch(String),
    LossDuplicateOccurrence(String),
    LossDecisionIncomplete(String),
    PositionedNeedsSchema1,
    Schema1NeedsPositioned,
    FrameOutsidePositioned(String),
    MissingFrame(String),
    RoleOutsidePositioned(String),
    RoleOnNonSection(String),
    ColumnsOutsidePositioned,
    InvalidColumns(u32),
    UnsupportedLayout(String),
    InvalidTotalId(String),
    DuplicateTotalId(String),
    TotalFieldPathRequired(String),
    TotalResetOnMissing(String),
    TotalResetOnUnexpected(String),
    UnknownTotalNode(String, String),
    TotalNodeNotField(String, String),
    TotalNodeShared(String, String),
    TotalNodeAlsoBound(String, String),
    BindingExprWithPath(String),
    InvalidExprLang(String),
    InvalidFieldFormat(String),
    InvalidFieldPrompt(String),
    InvalidFieldDefault(String),
    UnknownVisibilityNode(String),
    InvalidVisibilityLang(String),
    EmptyVisibilityScript(String),
    DuplicateVisibilityNode(String),
    GroupsOutsidePositioned(String),
    InvalidGroupId(String),
    DuplicateGroupId(String),
    EmptyGroupKeyPath(String),
    GroupBandNotSection(String),
    // WP11 (docs/FORMAT.md §Filters)
    InvalidRepeatFilterLang(String),
    EmptyRepeatFilterScript(String),
    RoleInsideGroupBand(String),
    // WP9 (docs/FORMAT.md §Runs / §Images / §Tables)
    RunsOutsideTextNode(String),
    TextRunsMixed(String),
    EmptyRunText(String),
    InvalidRun(String, String),
    InvalidRunStyle(String),
    AssetRefOutsideImage(String),
    EmptyImageAssetRef(String),
    UnknownAssetRef(String, String),
    InvalidAssetId(String),
    DuplicateAssetId(String),
    InvalidAssetMediaType(String),
    InvalidAssetData(String),
    TableOnNonTableNode(String),
    TableNodeWithoutDef(String),
    TableWithoutColumns(String),
    InvalidColumnWidth(String),
    TableWithoutRows(String),
    TableRowWithoutCells(String),
    InvalidColSpan(String),
    InvalidRowSpan(String),
    TableCellsExceedColumns(String, usize),
    // WP10 (docs/FORMAT.md §Checkbox)
    CheckboxOnNonCheckboxNode(String),
    CheckboxNodeWithoutDef(String),
    // WP10 (docs/FORMAT.md §Barcode)
    BarcodeOnNonBarcodeNode(String),
    BarcodeNodeWithoutDef(String),
    // WP10 (docs/FORMAT.md §Crosstab)
    CrosstabOnNonCrosstabNode(String),
    CrosstabNodeWithoutDef(String),
    CrosstabEmptyRowKey(String),
    CrosstabEmptyColKey(String),
    CrosstabInvalidAgg(String),
    // WP10 (docs/FORMAT.md §Chart)
    ChartOnNonChartNode(String),
    ChartNodeWithoutDef(String),
    ChartEmptyCategoryPath(String),
    ChartWithoutSeries(String),
    ChartEmptySeriesPath(String),
    ChartInvalidAgg(String),
    ChartPieMultipleSeries(String),
    ChartEmptyWithShape(String),
}

impl fmt::Display for IrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IrError::InvalidNodeId(s) => {
                write!(f, "invalid node id {s:?}: must match ^[A-Za-z0-9_-]+$")
            }
            IrError::TextNodeWithoutText(id) => write!(f, "text node {id:?} is missing its text"),
            IrError::UnsupportedSchemaVersion(v) => {
                write!(
                    f,
                    "unsupported schemaVersion {v:?}; expected {IR_SCHEMA_VERSION:?}"
                )
            }
            IrError::DuplicateNodeId(id) => write!(f, "node id {id:?} is used more than once"),
            IrError::UnknownBindingNode(id) => {
                write!(f, "binding references node {id:?} which does not exist")
            }
            IrError::BindingTargetNotField(id) => {
                write!(
                    f,
                    "binding references node {id:?} which is not a field or checkbox node"
                )
            }
            IrError::EmptyBindingPath(id) => {
                write!(f, "binding for node {id:?} has an empty fieldPath")
            }
            IrError::UnknownRepeatNode(id) => {
                write!(
                    f,
                    "repeat definition references node {id:?} which does not exist"
                )
            }
            IrError::RepeatTargetNotRepeat(id) => {
                write!(
                    f,
                    "repeat definition references node {id:?} which is not a repeat node"
                )
            }
            IrError::EmptyRepeatBinding(id) => {
                write!(
                    f,
                    "repeat definition for node {id:?} has an empty collectionPath or alias"
                )
            }
            IrError::UnknownConditionNode(id) => {
                write!(f, "condition references node {id:?} which does not exist")
            }
            IrError::ConditionTargetNotConditional(id) => {
                write!(
                    f,
                    "condition references node {id:?} which is not a conditional node"
                )
            }
            IrError::EmptyConditionPath(id) => {
                write!(f, "condition for node {id:?} has an empty fieldPath")
            }
            IrError::ConditionValueMissing(id) => write!(
                f,
                "condition for node {id:?} uses equals/notEquals and needs a scalar value"
            ),
            IrError::ConditionValueNotApplicable(id) => write!(
                f,
                "condition for node {id:?} uses truthy/falsy and must not carry a value"
            ),
            IrError::ConditionValueNotScalar(id) => write!(
                f,
                "condition for node {id:?} has a value that is not a string, number, or boolean"
            ),
            IrError::DuplicateFieldPath(path) => {
                write!(f, "field path {path:?} is declared more than once")
            }
            IrError::EmptyFieldDefinition => write!(f, "a field definition has an empty path"),
            IrError::LossEntryIncomplete(id) => write!(
                f,
                "loss entry {id:?} is missing a non-empty catalogId, sourceRef, or occurrenceId"
            ),
            IrError::LossOccurrenceMismatch(id) => write!(
                f,
                "loss entry {id:?} has an occurrenceId that does not match its catalogId + sourceRef"
            ),
            IrError::LossDuplicateOccurrence(id) => {
                write!(f, "loss occurrenceId {id:?} appears more than once")
            }
            IrError::LossDecisionIncomplete(id) => write!(
                f,
                "loss decision {id:?} is missing a non-empty occurrenceId, catalogId, or sourceRef"
            ),
            IrError::PositionedNeedsSchema1 => write!(
                f,
                "layout \"positioned\" requires schemaVersion {IR_SCHEMA_VERSION_POSITIONED:?}"
            ),
            IrError::Schema1NeedsPositioned => write!(
                f,
                "schemaVersion {IR_SCHEMA_VERSION_POSITIONED:?} requires layout \"positioned\" (flow documents stay {IR_SCHEMA_VERSION_FLOW:?})"
            ),
            IrError::FrameOutsidePositioned(id) => write!(
                f,
                "node {id:?} carries a frame but layout is \"flow\" (frames are positioned-only; a flow file carrying frames lies about its schemaVersion)"
            ),
            IrError::MissingFrame(id) => write!(
                f,
                "positioned node {id:?} has no frame (every node of a positioned document carries one)"
            ),
            IrError::RoleOutsidePositioned(id) => write!(
                f,
                "node {id:?} carries a role but layout is \"flow\" (pageHeader/pageFooter roles are positioned-only)"
            ),
            IrError::RoleOnNonSection(id) => {
                write!(f, "node {id:?} carries a role but is not a section")
            }
            IrError::ColumnsOutsidePositioned => write!(
                f,
                "pageSetup.columns is positioned-only (the flow paginator does not interpret it)"
            ),
            IrError::InvalidColumns(n) => write!(f, "pageSetup.columns must be >= 1, got {n}"),
            IrError::UnsupportedLayout(v) => {
                write!(
                    f,
                    "unsupported layout {v:?}; expected \"flow\" or \"positioned\""
                )
            }
            IrError::InvalidTotalId(id) => {
                write!(f, "invalid total id {id:?}: must match ^[A-Za-z0-9_-]+$")
            }
            IrError::DuplicateTotalId(id) => write!(f, "total id {id:?} is used more than once"),
            IrError::TotalFieldPathRequired(id) => write!(
                f,
                "total {id:?} aggregates a field: only count/rowNumber may carry an empty fieldPath"
            ),
            IrError::TotalResetOnMissing(id) => write!(
                f,
                "total {id:?} has group scope: resetOn (the key path whose change resets the bucket) is required"
            ),
            IrError::TotalResetOnUnexpected(id) => write!(
                f,
                "total {id:?} is not group-scoped: resetOn must be omitted (page boundaries are implied, report scope never resets)"
            ),
            IrError::UnknownTotalNode(total, node) => write!(
                f,
                "total {total:?} displays on node {node:?} which does not exist"
            ),
            IrError::TotalNodeNotField(total, node) => write!(
                f,
                "total {total:?} displays on node {node:?} which is not a field node"
            ),
            IrError::TotalNodeShared(total, node) => write!(
                f,
                "node {node:?} is a display node of total {total:?} and of another total"
            ),
            IrError::TotalNodeAlsoBound(total, node) => write!(
                f,
                "node {node:?} displays total {total:?} and carries a binding (one data source per node)"
            ),
            IrError::InvalidExprLang(lang) => write!(
                f,
                "binding expression language {lang:?} is not supported (this producer writes \"rhai\" only)"
            ),
            IrError::BindingExprWithPath(id) => write!(
                f,
                "binding for node {id:?} carries both a script expression and a fieldPath (a script binding has exactly one data source)"
            ),
            IrError::InvalidFieldFormat(pattern) => write!(
                f,
                "field format pattern {pattern:?} is outside the closed token grammar (docs/FORMAT.md §Formatting)"
            ),
            IrError::InvalidFieldPrompt(prompt) => write!(
                f,
                "field parameter prompt {prompt:?} is empty (drop the key instead)"
            ),
            IrError::InvalidFieldDefault(path) => write!(
                f,
                "field {path:?} carries a default value that is not a scalar (string, number, boolean)"
            ),
            IrError::UnknownVisibilityNode(id) => {
                write!(f, "visibility references node {id:?} which does not exist")
            }
            IrError::InvalidVisibilityLang(lang) => write!(
                f,
                "visibility expression language {lang:?} is not supported (this producer writes \"rhai\" only)"
            ),
            IrError::EmptyVisibilityScript(id) => {
                write!(
                    f,
                    "visibility for node {id:?} carries an empty script (drop the key or carry the lowered source)"
                )
            }
            IrError::DuplicateVisibilityNode(id) => {
                write!(f, "node {id:?} carries more than one visibility entry")
            }
            IrError::GroupsOutsidePositioned(id) => write!(
                f,
                "repeat {id:?} carries groups but layout is \"flow\" (group bands break on key change — only the positioned paginator executes them; a flow document switches layout instead)"
            ),
            IrError::InvalidGroupId(id) => {
                write!(f, "invalid group id {id:?}: must match ^[A-Za-z0-9_-]+$")
            }
            IrError::DuplicateGroupId(id) => {
                write!(f, "group id {id:?} is used more than once in its repeat")
            }
            IrError::EmptyGroupKeyPath(id) => {
                write!(
                    f,
                    "group {id:?} has an empty keyPath (drop the group instead)"
                )
            }
            IrError::GroupBandNotSection(id) => write!(
                f,
                "group {id:?} header/footer must be a section node (a band box)"
            ),
            IrError::RoleInsideGroupBand(id) => write!(
                f,
                "node {id:?} carries a role inside a group band (page stamps live at document level only; bands break on key change)"
            ),
            IrError::InvalidRepeatFilterLang(lang) => write!(
                f,
                "repeat filter carries lang {lang:?} (this producer writes \"rhai\" only - readers apply the documented fallback for other values)"
            ),
            IrError::EmptyRepeatFilterScript(id) => {
                write!(
                    f,
                    "repeat {id:?} carries an empty filter script (drop the key or carry the lowered source)"
                )
            }
            IrError::RunsOutsideTextNode(id) => write!(
                f,
                "node {id:?} carries runs but is not a text node (rich runs are the text node's content shape)"
            ),
            IrError::TextRunsMixed(id) => write!(
                f,
                "text node {id:?} carries both `text` and `runs` (or neither) — exactly one content shape per text node"
            ),
            IrError::EmptyRunText(id) => write!(
                f,
                "text node {id:?} carries a run with empty text (drop the run; a line break is the \"\\n\" run)"
            ),
            IrError::InvalidRun(id, reason) => {
                write!(f, "text node {id:?} carries an invalid run: {reason}")
            }
            IrError::InvalidRunStyle(key) => write!(
                f,
                "run style key {key:?} is outside the closed run grammar (fontFamily, fontSize, bold, italic, underline, strike, color, letterSpacing — docs/FORMAT.md §Runs)"
            ),
            IrError::AssetRefOutsideImage(id) => {
                write!(f, "node {id:?} carries an assetId but is not an image node")
            }
            IrError::EmptyImageAssetRef(id) => {
                write!(
                    f,
                    "image node {id:?} carries an empty assetId (drop the key)"
                )
            }
            IrError::UnknownAssetRef(id, asset) => write!(
                f,
                "image node {id:?} references asset {asset:?} which does not exist in `assets[]`"
            ),
            IrError::InvalidAssetId(id) => {
                write!(f, "invalid asset id {id:?}: must match ^[A-Za-z0-9_-]+$")
            }
            IrError::DuplicateAssetId(id) => {
                write!(f, "asset id {id:?} is declared more than once")
            }
            IrError::InvalidAssetMediaType(media) => write!(
                f,
                "asset media type {media:?} is not an image type (mediaType must start with \"image/\"; anything else stays an Open ledger row)"
            ),
            IrError::InvalidAssetData(id) => {
                write!(f, "asset {id:?} carries empty or non-decodable base64 data")
            }
            IrError::TableOnNonTableNode(id) => write!(
                f,
                "node {id:?} carries a `table` definition but is not a table node"
            ),
            IrError::TableNodeWithoutDef(id) => {
                write!(f, "table node {id:?} is missing its `table` definition")
            }
            IrError::TableWithoutColumns(id) => {
                write!(f, "table node {id:?} declares no columns")
            }
            IrError::InvalidColumnWidth(id) => write!(
                f,
                "table node {id:?} has a column width that is not a positive millimetre value"
            ),
            IrError::TableWithoutRows(id) => {
                write!(f, "table node {id:?} declares no rows")
            }
            IrError::TableRowWithoutCells(id) => write!(
                f,
                "table node {id:?} has a row with no cells (drop the row instead)"
            ),
            IrError::InvalidColSpan(id) => {
                write!(f, "table node {id:?} has a cell with colSpan < 1")
            }
            IrError::InvalidRowSpan(id) => {
                write!(f, "table node {id:?} has a cell with rowSpan < 1")
            }
            IrError::TableCellsExceedColumns(id, row) => write!(
                f,
                "table node {id:?} row {row}: the cells (with their spans) do not fit the declared columns"
            ),
            IrError::CheckboxOnNonCheckboxNode(id) => write!(
                f,
                "node {id:?} carries a checkbox definition but is not a checkbox node"
            ),
            IrError::CheckboxNodeWithoutDef(id) => {
                write!(f, "checkbox node {id:?} is missing its checkbox definition")
            }
            IrError::BarcodeOnNonBarcodeNode(id) => write!(
                f,
                "node {id:?} carries a barcode definition but is not a barcode node"
            ),
            IrError::BarcodeNodeWithoutDef(id) => {
                write!(f, "barcode node {id:?} is missing its barcode definition")
            }
            IrError::CrosstabOnNonCrosstabNode(id) => write!(
                f,
                "node {id:?} carries a crosstab definition but is not a crosstab node"
            ),
            IrError::CrosstabNodeWithoutDef(id) => {
                write!(f, "crosstab node {id:?} is missing its crosstab definition")
            }
            IrError::CrosstabEmptyRowKey(id) => {
                write!(f, "crosstab node {id:?} carries an empty rowKeyPath")
            }
            IrError::CrosstabEmptyColKey(id) => {
                write!(f, "crosstab node {id:?} carries an empty colKeyPath")
            }
            IrError::CrosstabInvalidAgg(id) => write!(
                f,
                "crosstab node {id:?} carries an aggregation a cell cannot compute (a row-counting kind needs no measurePath; running kinds and unknown kinds never finalize)"
            ),
            IrError::ChartOnNonChartNode(id) => write!(
                f,
                "node {id:?} carries a chart definition but is not a chart node"
            ),
            IrError::ChartNodeWithoutDef(id) => {
                write!(f, "chart node {id:?} is missing its chart definition")
            }
            IrError::ChartEmptyCategoryPath(id) => {
                write!(f, "chart node {id:?} carries an empty categoryPath")
            }
            IrError::ChartWithoutSeries(id) => {
                write!(
                    f,
                    "chart node {id:?} carries no series (at least one value series is required)"
                )
            }
            IrError::ChartEmptySeriesPath(id) => {
                write!(f, "chart node {id:?} carries a series with an empty path")
            }
            IrError::ChartInvalidAgg(id) => write!(
                f,
                "chart node {id:?} carries an aggregation a point cannot compute (running kinds and unknown kinds never finalize)"
            ),
            IrError::ChartPieMultipleSeries(id) => write!(
                f,
                "chart node {id:?} is a pie with more than one series (a pie renders one ring; the producer never drops series silently)"
            ),
            IrError::ChartEmptyWithShape(id) => write!(
                f,
                "chart node {id:?} claims an empty chart but carries a category path or series"
            ),
        }
    }
}

impl std::error::Error for IrError {}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct NodeId(String);

impl NodeId {
    pub fn new(id: impl Into<String>) -> Result<Self, IrError> {
        let id = id.into();
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(IrError::InvalidNodeId(id));
        }
        Ok(Self(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for NodeId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        Self::new(s).map_err(serde::de::Error::custom)
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

mod schema_version {
    use super::{IR_SCHEMA_VERSION_FLOW, IR_SCHEMA_VERSION_POSITIONED, SUPPORTED_SCHEMA_VERSIONS};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &str, s: S) -> Result<S::Ok, S::Error> {
        if !SUPPORTED_SCHEMA_VERSIONS.contains(&v) {
            return Err(serde::ser::Error::custom(format_args!(
                "unsupported schemaVersion {v:?}; expected one of {SUPPORTED_SCHEMA_VERSIONS:?}"
            )));
        }
        s.serialize_str(v)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        let s = String::deserialize(d)?;
        if !SUPPORTED_SCHEMA_VERSIONS.contains(&s.as_str()) {
            return Err(serde::de::Error::custom(format_args!(
                "unsupported schemaVersion {s:?}; expected one of {SUPPORTED_SCHEMA_VERSIONS:?} ({IR_SCHEMA_VERSION_FLOW:?} = flow, {IR_SCHEMA_VERSION_POSITIONED:?} = positioned)"
            )));
        }
        Ok(s)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIr {
    #[serde(with = "schema_version")]
    pub schema_version: String,
    pub meta: Meta,
    pub page_setup: PageSetup,
    pub fields: Vec<Field>,
    pub document: Node,
    /// Placement model (`docs/FORMAT.md` §Positioned layout): `flow` (default,
    /// schema `"0"`) or `positioned` (schema `"1"`, frames on every node).
    #[serde(default)]
    pub layout: Layout,
    pub bindings: Vec<Binding>,
    pub repeats: Vec<Repeat>,
    /// Serialized always (sibling registry of bindings/repeats); `default` keeps
    /// reading pre-conditions files. Producers write the newest shape.
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// Visibility guards (D014 / WP7, `docs/FORMAT.md` §Visibility): the node is
    /// hidden where its script evaluates truthy (suppress semantics — Crystal
    /// `Suppress`/RDL `Hidden` lower direct, jrxml `printWhenExpression`
    /// negated). An entry without `expr` marks a guard the import could not
    /// lower: the object stays hidden, the ledger keeps the `Open` row with the
    /// source payload. `default` keeps reading pre-WP7 files; producers write it.
    #[serde(default)]
    pub visibilities: Vec<Visibility>,
    /// Loss ledger (D014 / [docs/LOSS-MAP.md](../../docs/LOSS-MAP.md)): only
    /// `Open` and `OutOfScope` entries, each with a stable `occurrenceId` and the
    /// source payload. `default` keeps reading pre-ledger files; producers write it.
    #[serde(default)]
    pub losses: Vec<LossEntry>,
    /// Re-import decisions keyed by `occurrenceId`. Orphan decisions (whose
    /// occurrence no longer exists) are conserved, never pruned.
    #[serde(default)]
    pub decisions: Vec<LossDecision>,
    /// Aggregate registry (D014 / WP4, `docs/FORMAT.md` §Totals): computed values
    /// displayed on `field` nodes via `nodeIds`. `default` keeps reading
    /// pre-totals files; producers write it.
    #[serde(default)]
    pub totals: Vec<TotalDef>,
    /// Embedded media (D014 / WP9, `docs/FORMAT.md` §Images): `image` nodes
    /// reference entries by `assetId`. Only `image/*` media types are
    /// producers' destination (anything else stays an `Open` ledger row at
    /// import). `default` keeps reading pre-WP9 files; producers always write
    /// it (like the other registries).
    #[serde(default)]
    pub assets: Vec<Asset>,
}

impl ProjectIr {
    /// Normative `.rpts` invariants ([docs/FORMAT.md](../../docs/FORMAT.md), producer
    /// contract): every consumer may rely on these without re-checking.
    pub fn validate(&self) -> Result<(), IrError> {
        if !SUPPORTED_SCHEMA_VERSIONS.contains(&self.schema_version.as_str()) {
            return Err(IrError::UnsupportedSchemaVersion(
                self.schema_version.clone(),
            ));
        }
        // Layout ⇔ schemaVersion agreement (docs/FORMAT.md invariant 11).
        match self.layout {
            Layout::Positioned if self.schema_version != IR_SCHEMA_VERSION_POSITIONED => {
                return Err(IrError::PositionedNeedsSchema1);
            }
            Layout::Flow if self.schema_version != IR_SCHEMA_VERSION_FLOW => {
                return Err(IrError::Schema1NeedsPositioned);
            }
            _ => {}
        }
        if self.layout == Layout::Positioned {
            check_frames(&self.document)?;
            // Group-band subtrees (WP8) are positioned-only and carry frames
            // like every node; page roles never appear inside a band.
            for band in self.group_bands() {
                check_band_frames(band)?;
            }
        } else {
            if self.page_setup.columns.is_some() {
                return Err(IrError::ColumnsOutsidePositioned);
            }
            check_no_frames(&self.document)?;
        }
        if let Some(columns) = self.page_setup.columns
            && columns == 0
        {
            return Err(IrError::InvalidColumns(columns));
        }
        self.document.validate()?;
        // Group-band subtrees (WP8) are full node storage: the per-node shape
        // contract (text/runs/image/table, docs/FORMAT.md §Runs/§Images/
        // §Tables) holds inside bands like everywhere else.
        for band in self.group_bands() {
            band.validate()?;
        }
        let mut ids = std::collections::HashSet::new();
        collect_node_ids(&self.document, &mut ids)?;
        // Group-band subtrees (WP8) are full node storage: their ids join the
        // global uniqueness set (bindings/guards/totals may target them).
        for band in self.group_bands() {
            collect_node_ids(band, &mut ids)?;
        }
        for binding in &self.bindings {
            if binding.field_path.trim().is_empty() && binding.expr.is_none() {
                return Err(IrError::EmptyBindingPath(binding.node_id.to_string()));
            }
            // A script binding never carries a fallback fieldPath next to the
            // script (docs/FORMAT.md §Expressions): when the producer writes
            // both, the file lies about its data source.
            if binding.expr.is_some() && !binding.field_path.trim().is_empty() {
                return Err(IrError::BindingExprWithPath(binding.node_id.to_string()));
            }
            if let Some(expr) = &binding.expr
                && expr.lang != "rhai"
            {
                return Err(IrError::InvalidExprLang(expr.lang.clone()));
            }
            match self.find_node_anywhere(binding.node_id.as_str()) {
                None => return Err(IrError::UnknownBindingNode(binding.node_id.to_string())),
                // WP10 (docs/FORMAT.md §Checkbox): a checkbox value resolves
                // through the bindings registry exactly like a field — both
                // kinds are valid binding targets. §Barcode: the barcode
                // value resolves the same way (docs/FORMAT.md §Barcode).
                Some(node)
                    if node.kind != NodeKind::Field
                        && node.kind != NodeKind::Checkbox
                        && node.kind != NodeKind::Barcode =>
                {
                    return Err(IrError::BindingTargetNotField(binding.node_id.to_string()));
                }
                Some(_) => {}
            }
        }
        for repeat in &self.repeats {
            if repeat.collection_path.trim().is_empty() || repeat.alias.trim().is_empty() {
                return Err(IrError::EmptyRepeatBinding(repeat.node_id.to_string()));
            }
            match self.find_node_anywhere(repeat.node_id.as_str()) {
                None => return Err(IrError::UnknownRepeatNode(repeat.node_id.to_string())),
                Some(node) if node.kind != NodeKind::Repeat => {
                    return Err(IrError::RepeatTargetNotRepeat(repeat.node_id.to_string()));
                }
                Some(_) => {}
            }
            // Groups (WP8, docs/FORMAT.md §Groups): positioned-only (the flow
            // chunker cannot break on key change); ids unique per repeat over
            // the node-id pattern; the key path is never empty; the bands are
            // section boxes. Band node ids already joined the global set.
            if self.layout != Layout::Positioned && !repeat.groups.is_empty() {
                return Err(IrError::GroupsOutsidePositioned(repeat.node_id.to_string()));
            }
            let mut seen_groups = std::collections::HashSet::new();
            for group in &repeat.groups {
                if group.id.is_empty()
                    || !group
                        .id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    return Err(IrError::InvalidGroupId(group.id.clone()));
                }
                if !seen_groups.insert(group.id.clone()) {
                    return Err(IrError::DuplicateGroupId(group.id.clone()));
                }
                if group.key_path.trim().is_empty() {
                    return Err(IrError::EmptyGroupKeyPath(group.id.clone()));
                }
                for node in [&group.header, &group.footer].into_iter().flatten() {
                    if node.kind != NodeKind::Section {
                        return Err(IrError::GroupBandNotSection(group.id.clone()));
                    }
                }
            }
            // Row filter (WP11, docs/FORMAT.md §Filters): a lowered script is
            // rhai and non-empty; the absent key renders the full collection
            // (an unlowered selection stays an `Open` ledger row, never a
            // silent marker).
            if let Some(filter) = &repeat.filter {
                if filter.lang != "rhai" {
                    return Err(IrError::InvalidRepeatFilterLang(filter.lang.clone()));
                }
                if filter.source.trim().is_empty() {
                    return Err(IrError::EmptyRepeatFilterScript(repeat.node_id.to_string()));
                }
            }
        }
        for condition in &self.conditions {
            if condition.field_path.trim().is_empty() {
                return Err(IrError::EmptyConditionPath(condition.node_id.to_string()));
            }
            match self.find_node_anywhere(condition.node_id.as_str()) {
                None => return Err(IrError::UnknownConditionNode(condition.node_id.to_string())),
                Some(node) if node.kind != NodeKind::Conditional => {
                    return Err(IrError::ConditionTargetNotConditional(
                        condition.node_id.to_string(),
                    ));
                }
                Some(_) => {}
            }
            match (&condition.operator, &condition.value) {
                (ConditionOperator::Equals | ConditionOperator::NotEquals, None) => {
                    return Err(IrError::ConditionValueMissing(
                        condition.node_id.to_string(),
                    ));
                }
                (ConditionOperator::Truthy | ConditionOperator::Falsy, Some(_)) => {
                    return Err(IrError::ConditionValueNotApplicable(
                        condition.node_id.to_string(),
                    ));
                }
                _ => {}
            }
            if let Some(value) = &condition.value
                && !matches!(
                    value,
                    serde_json::Value::String(_)
                        | serde_json::Value::Number(_)
                        | serde_json::Value::Bool(_)
                )
            {
                return Err(IrError::ConditionValueNotScalar(
                    condition.node_id.to_string(),
                ));
            }
        }
        // Visibility guards (WP7, docs/FORMAT.md §Visibility): the guard
        // targets an existing node of any kind; a lowered script is rhai and
        // non-empty; an unresolved guard (`expr: null`) is the hidden marker;
        // one entry per node. The absent-entry default is always visible.
        let mut visibility_nodes = std::collections::HashSet::new();
        for visibility in &self.visibilities {
            if !visibility_nodes.insert(visibility.node_id.clone()) {
                return Err(IrError::DuplicateVisibilityNode(
                    visibility.node_id.to_string(),
                ));
            }
            if self
                .find_node_anywhere(visibility.node_id.as_str())
                .is_none()
            {
                return Err(IrError::UnknownVisibilityNode(
                    visibility.node_id.to_string(),
                ));
            }
            if let Some(expr) = &visibility.expr {
                if expr.lang != "rhai" {
                    return Err(IrError::InvalidVisibilityLang(expr.lang.clone()));
                }
                if expr.source.trim().is_empty() {
                    return Err(IrError::EmptyVisibilityScript(
                        visibility.node_id.to_string(),
                    ));
                }
            }
        }
        let mut paths = std::collections::HashSet::new();
        // Assets registry (WP9, docs/FORMAT.md §Images): unique pattern ids,
        // `image/*` media types only (a non-image resource stays an Open
        // ledger row at import), decodable base64 — and every `assetId` an
        // image node carries resolves here.
        let mut asset_ids = std::collections::HashSet::new();
        for asset in &self.assets {
            if asset.id.is_empty()
                || !asset
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(IrError::InvalidAssetId(asset.id.clone()));
            }
            if !asset_ids.insert(asset.id.clone()) {
                return Err(IrError::DuplicateAssetId(asset.id.clone()));
            }
            if !asset.media_type.starts_with("image/") {
                return Err(IrError::InvalidAssetMediaType(asset.media_type.clone()));
            }
            if asset.decoded().is_none_or(|bytes| bytes.is_empty()) {
                return Err(IrError::InvalidAssetData(asset.id.clone()));
            }
        }
        fn walk_image_refs(node: &Node, out: &mut Vec<(String, String)>) {
            if node.kind == NodeKind::Image
                && let Some(asset) = &node.asset_id
            {
                out.push((node.id.to_string(), asset.clone()));
            }
            for child in node.child_subtrees() {
                walk_image_refs(child, out);
            }
        }
        let mut image_refs: Vec<(String, String)> = Vec::new();
        walk_image_refs(&self.document, &mut image_refs);
        for band in self.group_bands() {
            walk_image_refs(band, &mut image_refs);
        }
        for (node, asset) in image_refs {
            if asset.trim().is_empty() {
                return Err(IrError::EmptyImageAssetRef(node));
            }
            if !asset_ids.contains(&asset) {
                return Err(IrError::UnknownAssetRef(node, asset));
            }
        }
        for field in &self.fields {
            if field.path.trim().is_empty() {
                return Err(IrError::EmptyFieldDefinition);
            }
            if !paths.insert(field.path.clone()) {
                return Err(IrError::DuplicateFieldPath(field.path.clone()));
            }
            // WP6 field metadata: formats speak the closed token grammar;
            // prompts are non-empty; defaults are scalars (a composite default
            // would lie about the value a host prompts with).
            if let Some(format) = &field.format {
                check_format_pattern(format.kind, &format.pattern)?;
            }
            if let Some(prompt) = &field.prompt
                && prompt.trim().is_empty()
            {
                return Err(IrError::InvalidFieldPrompt(prompt.clone()));
            }
            if let Some(default) = &field.default
                && !matches!(
                    default,
                    serde_json::Value::String(_)
                        | serde_json::Value::Number(_)
                        | serde_json::Value::Bool(_)
                )
            {
                return Err(IrError::InvalidFieldDefault(field.path.clone()));
            }
        }
        let mut occurrences = std::collections::HashSet::new();
        for loss in &self.losses {
            if loss.catalog_id.trim().is_empty()
                || loss.source_ref.trim().is_empty()
                || loss.occurrence_id.trim().is_empty()
            {
                return Err(IrError::LossEntryIncomplete(loss.occurrence_id.clone()));
            }
            let expected = loss_occurrence_id(&loss.catalog_id, &loss.source_ref);
            if loss.occurrence_id != expected {
                return Err(IrError::LossOccurrenceMismatch(loss.occurrence_id.clone()));
            }
            if !occurrences.insert(loss.occurrence_id.clone()) {
                return Err(IrError::LossDuplicateOccurrence(loss.occurrence_id.clone()));
            }
        }
        for decision in &self.decisions {
            if decision.occurrence_id.trim().is_empty()
                || decision.catalog_id.trim().is_empty()
                || decision.source_ref.trim().is_empty()
            {
                return Err(IrError::LossDecisionIncomplete(
                    decision.occurrence_id.clone(),
                ));
            }
        }
        let mut total_ids = std::collections::HashSet::new();
        let mut display_owner: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for total in &self.totals {
            if total.id.is_empty()
                || !total
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(IrError::InvalidTotalId(total.id.clone()));
            }
            if !total_ids.insert(total.id.clone()) {
                return Err(IrError::DuplicateTotalId(total.id.clone()));
            }
            // The fixed kind list of WP4: a field-aggregating kind needs a
            // fieldPath; count/rowNumber (and unknown kinds - documented fallback
            // degradation) may carry an empty one.
            if total.field_path.trim().is_empty()
                && matches!(
                    total.kind,
                    TotalKind::Sum
                        | TotalKind::CountDistinct
                        | TotalKind::Avg
                        | TotalKind::Min
                        | TotalKind::Max
                        | TotalKind::StDev
                        | TotalKind::StDevP
                        | TotalKind::Var
                        | TotalKind::VarP
                        | TotalKind::RunningValue
                )
            {
                return Err(IrError::TotalFieldPathRequired(total.id.clone()));
            }
            match (&total.scope, &total.reset_on) {
                (TotalScope::Group, Some(key)) if !key.trim().is_empty() => {}
                (TotalScope::Group, _) => {
                    return Err(IrError::TotalResetOnMissing(total.id.clone()));
                }
                (TotalScope::Report | TotalScope::Page, Some(_)) => {
                    return Err(IrError::TotalResetOnUnexpected(total.id.clone()));
                }
                _ => {}
            }
            for node in &total.node_ids {
                match self.find_node_anywhere(node.as_str()) {
                    None => {
                        return Err(IrError::UnknownTotalNode(
                            total.id.clone(),
                            node.to_string(),
                        ));
                    }
                    Some(node_tree) if node_tree.kind != NodeKind::Field => {
                        return Err(IrError::TotalNodeNotField(
                            total.id.clone(),
                            node.to_string(),
                        ));
                    }
                    Some(_) => {}
                }
                // `insert` returns Some when the node is already a display node of
                // another total (or listed twice in this one).
                if display_owner
                    .insert(node.as_str().to_string(), total.id.clone())
                    .is_some()
                {
                    return Err(IrError::TotalNodeShared(total.id.clone(), node.to_string()));
                }
            }
        }
        for total in &self.totals {
            for node in &total.node_ids {
                if self
                    .bindings
                    .iter()
                    .any(|b| b.node_id.as_str() == node.as_str())
                {
                    return Err(IrError::TotalNodeAlsoBound(
                        total.id.clone(),
                        node.to_string(),
                    ));
                }
            }
        }
        Ok(())
    }
}

fn collect_node_ids(
    node: &Node,
    ids: &mut std::collections::HashSet<String>,
) -> Result<(), IrError> {
    if !ids.insert(node.id.to_string()) {
        return Err(IrError::DuplicateNodeId(node.id.to_string()));
    }
    for child in node.child_subtrees() {
        collect_node_ids(child, ids)?;
    }
    Ok(())
}

fn find_node<'n>(node: &'n Node, id: &str) -> Option<&'n Node> {
    if node.id.as_str() == id {
        return Some(node);
    }
    // Table cell subtrees (WP9) are full node storage: bindings, guards,
    // conditions and total displays may target nodes inside a cell.
    node.child_subtrees().find_map(|child| find_node(child, id))
}

impl ProjectIr {
    /// Every node of the project: the document tree **plus** the group-band
    /// subtrees of the repeats registry (WP8 — bands are full nodes, and
    /// bindings/guards/conditions/total displays may target them).
    pub fn find_node_anywhere(&self, id: &str) -> Option<&Node> {
        find_node(&self.document, id)
            .or_else(|| self.group_bands().find_map(|band| find_node(band, id)))
    }

    /// Whether any binding targets a `barcode` node (D014 / WP10, docs/
    /// FORMAT.md §Barcode): the exporter model dictionaries (`Model.Barcodes`
    /// and the target equivalents) exist only when an engine call has a node
    /// to resolve — unbound barcode nodes emit no call, so no dictionary.
    pub fn has_barcode_bindings(&self) -> bool {
        self.bindings.iter().any(|b| {
            self.find_node_anywhere(b.node_id.as_str())
                .is_some_and(|n| n.kind == NodeKind::Barcode)
        })
    }

    /// Whether the document carries any `crosstab` node (D014 / WP10, docs/
    /// FORMAT.md §Crosstab): the exporter model dictionaries (`Model.Crosstabs`
    /// and the target equivalents) exist only when an engine call has a node
    /// to resolve.
    pub fn has_crosstabs(&self) -> bool {
        fn walk(node: &Node) -> bool {
            node.kind == NodeKind::Crosstab || node.child_subtrees().any(walk)
        }
        walk(&self.document) || self.group_bands().any(walk)
    }

    /// Whether the document carries any `chart` node (D014 / WP10, docs/
    /// FORMAT.md §Chart): the exporter model dictionaries (`Model.Charts`
    /// and the target equivalents) exist only when an engine call has a node
    /// to resolve.
    pub fn has_charts(&self) -> bool {
        fn walk(node: &Node) -> bool {
            node.kind == NodeKind::Chart || node.child_subtrees().any(walk)
        }
        walk(&self.document) || self.group_bands().any(walk)
    }

    /// The group-band subtrees (`repeat.groups[].header/footer`), document
    /// order of the registry.
    pub fn group_bands(&self) -> impl Iterator<Item = &Node> {
        self.repeats
            .iter()
            .flat_map(|r| r.groups.iter())
            .flat_map(|g| [&g.header, &g.footer])
            .flatten()
    }
}

/// Positioned invariant: every node of the tree carries a frame, and `role`
/// appears on sections only.
fn check_frames(node: &Node) -> Result<(), IrError> {
    if node.frame.is_none() {
        return Err(IrError::MissingFrame(node.id.to_string()));
    }
    if node.role.is_some() && node.kind != NodeKind::Section {
        return Err(IrError::RoleOnNonSection(node.id.to_string()));
    }
    for child in node.child_subtrees() {
        check_frames(child)?;
    }
    Ok(())
}

/// Flow invariant: no frames and no roles may ride along on a `"0"` file —
/// serde would silently drop them and the flow render would look like success.
fn check_no_frames(node: &Node) -> Result<(), IrError> {
    if node.frame.is_some() {
        return Err(IrError::FrameOutsidePositioned(node.id.to_string()));
    }
    if node.role.is_some() {
        return Err(IrError::RoleOutsidePositioned(node.id.to_string()));
    }
    for child in node.child_subtrees() {
        check_no_frames(child)?;
    }
    Ok(())
}

/// Group-band subtree check (WP8, positioned-only): frames required like every
/// node, and `role` never appears inside a band — page stamps live at document
/// level; bands break on key change, never stamp pages.
fn check_band_frames(node: &Node) -> Result<(), IrError> {
    if node.frame.is_none() {
        return Err(IrError::MissingFrame(node.id.to_string()));
    }
    if node.role.is_some() {
        return Err(IrError::RoleInsideGroupBand(node.id.to_string()));
    }
    for child in node.child_subtrees() {
        check_band_frames(child)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The importer that produced the file (D014 / WP12): the ledger panel's
    /// importer filter reads it. Absent for hand-written files; additive,
    /// schema `"0"`/`"1"` unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub importer: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mm(serde_json::Number);

impl Mm {
    pub fn from_f64(v: f64) -> Option<Self> {
        if v < 0.0 {
            return None;
        }
        serde_json::Number::from_f64(v).map(Self)
    }

    pub fn from_i64(v: i64) -> Option<Self> {
        if v < 0 {
            return None;
        }
        Some(Self(serde_json::Number::from(v)))
    }

    pub fn as_f64(&self) -> f64 {
        self.0.as_f64().unwrap_or(f64::NAN)
    }

    pub fn as_number(&self) -> &serde_json::Number {
        &self.0
    }
}

impl Serialize for Mm {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Mm {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let n = serde_json::Number::deserialize(deserializer)?;
        if n.as_f64().is_some_and(|v| v < 0.0) {
            return Err(serde::de::Error::custom("mm value must be >= 0"));
        }
        Ok(Self(n))
    }
}

impl fmt::Display for Mm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Signed millimetres: frame origin offsets (`frame.x`/`frame.y`) may be
/// negative — overlap and out-of-band art are coordinates, not losses
/// (EXECUTIVE-PLAN §3.1). Extent lengths use [`Mm`] (≥ 0).
#[derive(Debug, Clone, PartialEq)]
pub struct MmSigned(serde_json::Number);

impl MmSigned {
    pub fn from_f64(v: f64) -> Option<Self> {
        serde_json::Number::from_f64(v).map(Self)
    }

    pub fn from_i64(v: i64) -> Self {
        Self(serde_json::Number::from(v))
    }

    pub fn as_f64(&self) -> f64 {
        self.0.as_f64().unwrap_or(f64::NAN)
    }

    pub fn as_number(&self) -> &serde_json::Number {
        &self.0
    }
}

impl Serialize for MmSigned {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for MmSigned {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let n = serde_json::Number::deserialize(deserializer)?;
        if n.as_f64().is_none() {
            return Err(serde::de::Error::custom("mm value must be finite"));
        }
        Ok(Self(n))
    }
}

impl fmt::Display for MmSigned {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Positioned-layout placement box (`docs/FORMAT.md` §Positioned layout):
/// origin = the parent's content box (root: the page content box); `x`/`y`
/// signed mm, `width`/`height` mm ≥ 0. Overlap is allowed; z-order is sibling
/// order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub x: MmSigned,
    pub y: MmSigned,
    pub width: Mm,
    pub height: Mm,
}

impl Frame {
    pub fn new(x: MmSigned, y: MmSigned, width: Mm, height: Mm) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Frame from micrometre integers (the units-module quantum).
    pub fn from_um(x_um: i64, y_um: i64, w_um: i64, h_um: i64) -> Option<Self> {
        Some(Self {
            x: units::mm_signed_from_um(x_um)?,
            y: units::mm_signed_from_um(y_um)?,
            width: units::mm_from_um(w_um)?,
            height: units::mm_from_um(h_um)?,
        })
    }
}

/// Positional role of a section in a positioned document: the paginator stamps
/// it on every page. Meaningless in flow documents (validate rejects it there).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SectionRole {
    PageHeader,
    PageFooter,
    /// Inert provenance role (v2 `reportHeader`): the positioned paginator
    /// places it at the top of the first page, before the page header stamp.
    ReportHeader,
    ReportFooter,
    GroupHeader,
    GroupFooter,
    Detail,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageSetup {
    pub size: PageSize,
    pub margins: Margins,
    /// Positioned layout only: number of page columns, interpreted by the
    /// paginator (down-then-across). Frames stay column-relative.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_header: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_footer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_page_numbers: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Margins {
    pub top: Mm,
    pub right: Mm,
    pub bottom: Mm,
    pub left: Mm,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PageSize {
    Preset(PresetSize),
    Custom(CustomSize),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PresetSize {
    A4,
    A5,
    #[serde(rename = "Letter")]
    Letter,
    #[serde(rename = "Legal")]
    Legal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomSize {
    pub width: Mm,
    pub height: Mm,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub path: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Display format (WP6, EXECUTIVE-PLAN §3.5): `{ kind, pattern }` over the
    /// closed token grammar (`check_format_pattern`). Importers attach only
    /// patterns they translate exactly; an unknown source token stays `Open`
    /// in the ledger and the raw value renders (docs/FORMAT.md §Formatting).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<FieldFormat>,
    /// Parameter prompt text (the string a host shows when asking for a
    /// value). Absent = not a prompted parameter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// Parameter default value (scalar). Absent = no default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    /// Parameter accepts multiple values (binds as an array).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multi: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    String,
    Number,
    Date,
    Boolean,
}

/// The value class a format applies to (EXECUTIVE-PLAN §3.5: number, date,
/// boolean — strings have no formatting).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FormatKind {
    Number,
    Date,
    Boolean,
}

/// Display format of a field value: `field.format = { kind, pattern, … }`.
/// `pattern` is a token string over the closed grammar of
/// [`check_format_pattern`]; the runtime and the designer render it, the
/// exporters emit an engine call (`{{rs-format "nodeId"}}` /
/// `@Model.Formats["nodeId"]` / `{{ formats["nodeId"] }}`).
///
/// The two presentation flags are the smallest closed extension for the
/// Crystal `NumericFieldFormat` display intents (PR4): `suppressIfZero` renders
/// the empty string for a zero magnitude, `reverseSign` flips the displayed
/// sign (a positive value renders as negative and vice versa; zero stays
/// zero). Both default to `false` and are omitted from JSON when off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldFormat {
    pub kind: FormatKind,
    pub pattern: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub suppress_if_zero: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverse_sign: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl FieldFormat {
    /// A format without presentation flags (the v1-compatible shape).
    pub fn new(kind: FormatKind, pattern: impl Into<String>) -> Self {
        Self {
            kind,
            pattern: pattern.into(),
            suppress_if_zero: false,
            reverse_sign: false,
        }
    }
}

impl Field {
    /// A plain field declaration without WP6 metadata.
    pub fn new(path: impl Into<String>, kind: FieldType) -> Self {
        Self {
            path: path.into(),
            kind,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        }
    }
}

/// Number token grammar: optional single-quoted literal prefix/suffix, then a
/// numeric core `[#]*([,][#]{3})*0([.][0]+)?[%]?` — grouping via `,`,
/// decimals as fixed `0`s, optional percent. An optional `;`-separated
/// negative section renders the magnitude; a `(…)` negative section is
/// bracketed (PR4). Examples: `0`, `#,##0`, `0.00`, `#,##0.00`,
/// `'$'#,##0.00`, `#,##0.0%`, `#,##0.00;(#,##0.00)`. The separators are
/// self-describing: the later of `.`/`,` is decimal when both appear, and a
/// lone separator followed only by `0`s is decimal, so the locale variant
/// `#.##0,00` carries the same meaning and renders with its own symbols.
/// Date token grammar: elements
/// `yyyy|yy|MMMM|MMM|MM|M|dddd|ddd|dd|d|HH|hh|mm|m|ss|s|a` joined by
/// separator characters (anything outside the element letters), at least one
/// date/time element. `dddd`/`ddd` are the full/abbreviated English weekday.
/// Examples: `yyyy-MM-dd`, `dddd dd/MM/yyyy HH:mm`.
/// Boolean tokens: `trueFalse | yesNo | onOff | oneZero | tF | yN`.
pub fn check_format_pattern(kind: FormatKind, pattern: &str) -> Result<(), IrError> {
    let err = || IrError::InvalidFieldFormat(pattern.to_string());
    match kind {
        FormatKind::Boolean => {
            if matches!(
                pattern,
                "trueFalse" | "yesNo" | "onOff" | "oneZero" | "tF" | "yN"
            ) {
                Ok(())
            } else {
                Err(err())
            }
        }
        FormatKind::Number => {
            // PR4: `positive;negative` sections. The negative section renders
            // the magnitude; `(…)` around it is the bracketed presentation.
            let check_section = |section: &str| -> Result<(), IrError> {
                let core = quoted_core(section).ok_or_else(err)?;
                let digits = core.strip_suffix('%').unwrap_or(core);
                let (int_part, decimals, _decimal_sep, grouping_sep) =
                    split_number_core(digits).ok_or_else(err)?;
                if !decimals.is_empty() && !decimals.chars().all(|c| c == '0') {
                    return Err(err());
                }
                // Grouping grammar: every group is `[#]`, the last group carries
                // the mandatory `0` digit (`#,##0`, `#,###,##0`, `0`, `##0`).
                let groups: Vec<&str> = match grouping_sep {
                    Some(separator) => int_part.split(separator).collect(),
                    None => vec![int_part],
                };
                let (last, head) = groups.split_last().ok_or_else(err)?;
                let last_ok =
                    last.ends_with('0') && last[..last.len() - 1].chars().all(|c| c == '#');
                let head_ok = head
                    .iter()
                    .all(|g| (1..=3).contains(&g.len()) && g.chars().all(|c| c == '#'));
                if !last_ok || !head_ok {
                    return Err(err());
                }
                Ok(())
            };
            let (positive, negative) = crate::format::split_number_sections(pattern);
            check_section(&positive)?;
            if let Some(negative) = negative {
                if negative.is_empty() {
                    return Err(err());
                }
                let inner = if negative.starts_with('(') && negative.ends_with(')') {
                    &negative[1..negative.len() - 1]
                } else {
                    &negative
                };
                if inner.is_empty() {
                    return Err(err());
                }
                check_section(inner)?;
            }
            Ok(())
        }
        FormatKind::Date => {
            let bytes: Vec<char> = pattern.chars().collect();
            let mut i = 0usize;
            let mut date_elements = 0usize;
            while i < bytes.len() {
                let rest: String = bytes[i..].iter().collect();
                let Some(element) = crate::format::DATE_ELEMENTS
                    .iter()
                    .find(|e| rest.starts_with(**e))
                else {
                    return Err(err());
                };
                let element: &str = element;
                if matches!(
                    element,
                    "yyyy"
                        | "yy"
                        | "MMMM"
                        | "MMM"
                        | "MM"
                        | "M"
                        | "dddd"
                        | "ddd"
                        | "dd"
                        | "d"
                        | "HH"
                        | "hh"
                        | "mm"
                        | "m"
                        | "ss"
                        | "s"
                        | "a"
                ) {
                    date_elements += 1;
                }
                i += element.len();
                // Separator run: any characters that cannot start an element.
                while i < bytes.len() {
                    let r: String = bytes[i..].iter().collect();
                    if crate::format::DATE_ELEMENTS
                        .iter()
                        .any(|e| r.starts_with(&**e))
                    {
                        break;
                    }
                    if bytes[i].is_ascii_alphabetic() {
                        return Err(err());
                    }
                    i += 1;
                }
            }
            if date_elements == 0 {
                return Err(err());
            }
            Ok(())
        }
    }
}

/// Splits a number pattern core (literals and `%` already removed) into its
/// integer part, decimal part and separators. The later of `.`/`,` is the
/// decimal separator when both appear; with one separator, an all-`0` tail
/// marks it as decimal, anything else marks it as grouping. The returned
/// decimal separator is meaningful only when the decimal part is non-empty.
pub fn split_number_core(core: &str) -> Option<(&str, &str, char, Option<char>)> {
    let dot = core.rfind('.');
    let comma = core.rfind(',');
    let (index, decimal_sep, grouping_sep) = match (dot, comma) {
        (Some(dot), Some(comma)) if dot > comma => (dot, '.', Some(',')),
        (Some(_), Some(comma)) => (comma, ',', Some('.')),
        (Some(dot), None) => {
            if !core[dot + 1..].is_empty() && core[dot + 1..].chars().all(|c| c == '0') {
                (dot, '.', None)
            } else {
                return Some((core, "", '.', Some('.')));
            }
        }
        (None, Some(comma)) => {
            if !core[comma + 1..].is_empty() && core[comma + 1..].chars().all(|c| c == '0') {
                (comma, ',', None)
            } else {
                return Some((core, "", ',', Some(',')));
            }
        }
        (None, None) => return Some((core, "", '.', None)),
    };
    Some((
        &core[..index],
        &core[index + 1..],
        decimal_sep,
        grouping_sep,
    ))
}

/// Strips an optional single-quoted literal prefix/suffix from a number
/// pattern and returns the numeric core (literals carry no quotes inside).
fn quoted_core(pattern: &str) -> Option<&str> {
    let mut s = pattern;
    if let Some(rest) = s.strip_prefix('\'') {
        let end = rest.find('\'')?;
        let literal = &rest[..end];
        if literal.is_empty() || rest[end + 1..].contains('\'') {
            return None;
        }
        s = &rest[end + 1..];
    }
    if let Some(rest) = s.strip_suffix('\'') {
        let start = rest.rfind('\'')?;
        let literal = &rest[start + 1..];
        if literal.is_empty() {
            return None;
        }
        s = &rest[..start];
    }
    if s.contains('\'') || s.is_empty() {
        return None;
    }
    Some(s)
}

/// The format declared for a binding path: exact catalog match first, then the
/// path with its first segment (loop alias / table qualifier) stripped
/// (docs/FORMAT.md §Formatting). Absent format = the raw value renders.
pub fn field_format_for<'a>(fields: &'a [Field], path: &str) -> Option<&'a FieldFormat> {
    let exact = fields.iter().find(|f| f.path == path);
    if let Some(field) = exact {
        return field.format.as_ref();
    }
    let (_, rest) = path.split_once('.')?;
    fields
        .iter()
        .find(|f| f.path == rest)
        .and_then(|f| f.format.as_ref())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Rich runs (D014 / WP9, docs/FORMAT.md §Runs): the alternative content
    /// shape of a `text` node — `text` (plain) or non-empty `runs`, never both.
    /// A run whose text is exactly `"\n"` is the line/paragraph break marker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<Vec<TextRun>>,
    /// Image asset reference (D014 / WP9, docs/FORMAT.md §Images): the
    /// `assets[]` entry this image node renders. Absent = a placement without
    /// data (empty box + runtime warning).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    /// Table definition (D014 / WP9, docs/FORMAT.md §Tables): columns, rows and
    /// spanned cells. Present on `table` nodes only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<TableDef>,
    /// Checkbox definition (D014 / WP10, docs/FORMAT.md §Checkbox): present on
    /// `checkbox` nodes only. The node's boolean value resolves through the
    /// bindings registry (`fieldPath` or `expr`), like a field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkbox: Option<CheckboxDef>,
    /// Barcode definition (D014 / WP10, docs/FORMAT.md §Barcode): present on
    /// `barcode` nodes only. The symbology is closed (`code128 | code39 |
    /// ean13 | qr`); the value resolves through the bindings registry
    /// (`fieldPath` or `expr`), like a field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub barcode: Option<BarcodeDef>,
    /// Crosstab definition (D014 / WP10, docs/FORMAT.md §Crosstab): present on
    /// `crosstab` nodes only. The closed pivot shape (one row key, one column
    /// key, one measure, one aggregation); the runtime computes the matrix
    /// from the row source at render time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crosstab: Option<CrosstabDef>,
    /// Chart definition (D014 / WP10, docs/FORMAT.md §Chart): present on
    /// `chart` nodes only. The closed shape (one kind, one category path, the
    /// value series); the runtime aggregates the points from the row source
    /// at render time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<ChartDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Node>>,
    /// Closed style struct (WP6, EXECUTIVE-PLAN §3.5). Never a free map:
    /// unknown keys fail the read, out-of-struct source attributes are `Open`
    /// ledger rows at import time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_hints: Option<NodeStyle>,
    /// Positioned layout only (schema `"1"`): the placement box. Absent in flow
    /// documents — `validate` rejects frames on `"0"` files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
    /// Positioned layout only: `pageHeader`/`pageFooter` stamp on every page.
    /// Sections only; `validate` rejects it elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<SectionRole>,
}

impl Node {
    pub fn section(id: impl AsRef<str>, children: Vec<Node>) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Section,
            text: None,
            runs: None,
            asset_id: None,
            table: None,
            children: Some(children),
            style_hints: None,
            frame: None,
            role: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
        })
    }

    pub fn text(id: impl AsRef<str>, text: impl Into<String>) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Text,
            text: Some(text.into()),
            runs: None,
            asset_id: None,
            table: None,
            children: None,
            style_hints: None,
            frame: None,
            role: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
        })
    }

    /// A rich text node: `runs` is the content shape (docs/FORMAT.md §Runs).
    pub fn rich(id: impl AsRef<str>, runs: Vec<TextRun>) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Text,
            text: None,
            runs: Some(runs),
            asset_id: None,
            table: None,
            children: None,
            style_hints: None,
            frame: None,
            role: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
        })
    }

    /// An image leaf (docs/FORMAT.md §Images): `asset_id` references the
    /// `assets[]` entry; `None` = a placement without data.
    pub fn image(id: impl AsRef<str>, asset_id: Option<String>) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Image,
            text: None,
            runs: None,
            asset_id,
            table: None,
            children: None,
            style_hints: None,
            frame: None,
            role: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
        })
    }

    /// A table node (docs/FORMAT.md §Tables): the grid definition rides on
    /// `table`; cell subtrees are full nodes.
    pub fn table(id: impl AsRef<str>, table: TableDef) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Table,
            text: None,
            runs: None,
            asset_id: None,
            table: Some(table),
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,

            children: None,
            style_hints: None,
            frame: None,
            role: None,
        })
    }

    pub fn field(id: impl AsRef<str>) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Field,
            text: None,
            runs: None,
            asset_id: None,
            table: None,
            children: None,
            style_hints: None,
            frame: None,
            role: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
        })
    }

    /// A checkbox leaf (D014 / WP10, docs/FORMAT.md §Checkbox): the boolean
    /// value resolves through the bindings registry (`fieldPath` or `expr`),
    /// like a field. The def rides on `checkbox` (currently empty — the closed
    /// anchor of the additive WP10 kind pattern).
    pub fn checkbox(id: impl AsRef<str>) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Checkbox,
            text: None,
            runs: None,
            asset_id: None,
            table: None,
            checkbox: Some(CheckboxDef::default()),
            barcode: None,
            crosstab: None,
            chart: None,
            children: None,
            style_hints: None,
            frame: None,
            role: None,
        })
    }

    /// A barcode leaf (D014 / WP10, docs/FORMAT.md §Barcode): the value
    /// resolves through the bindings registry (`fieldPath` or `expr`), like a
    /// field. The symbology is part of the closed def — an out-of-list source
    /// symbology stays an `Open` ledger row at import time (never widened).
    pub fn barcode(id: impl AsRef<str>, symbology: BarcodeSymbology) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Barcode,
            text: None,
            runs: None,
            asset_id: None,
            table: None,
            checkbox: None,
            barcode: Some(BarcodeDef { symbology }),
            crosstab: None,
            chart: None,
            children: None,
            style_hints: None,
            frame: None,
            role: None,
        })
    }

    /// A crosstab leaf (D014 / WP10, docs/FORMAT.md §Crosstab): the closed
    /// pivot shape rides on `crosstab`; the matrix aggregates at render time
    /// over the row source (the repeat the measure path names, else the
    /// primary repeat).
    pub fn crosstab(
        id: impl AsRef<str>,
        row_key_path: impl Into<String>,
        col_key_path: impl Into<String>,
        measure_path: impl Into<String>,
        agg: TotalKind,
    ) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Crosstab,
            text: None,
            runs: None,
            asset_id: None,
            table: None,
            checkbox: None,
            barcode: None,
            crosstab: Some(CrosstabDef {
                row_key_path: row_key_path.into(),
                col_key_path: col_key_path.into(),
                measure_path: measure_path.into(),
                agg,
                totals: None,
                grid: false,
                suppress_empty_rows: false,
                suppress_empty_columns: false,
                row_keys: Vec::new(),
                col_keys: Vec::new(),
            }),
            chart: None,
            children: None,
            style_hints: None,
            frame: None,
            role: None,
        })
    }

    /// A chart leaf (D014 / WP10, docs/FORMAT.md §Chart): the closed
    /// definition rides on `chart`; the points aggregate at render time over
    /// the row source (the repeat the category path names, else the primary
    /// repeat). Not a binding target — the def paths are the data source.
    pub fn chart(
        id: impl AsRef<str>,
        kind: ChartKind,
        category_path: impl Into<String>,
        series: Vec<ChartSeries>,
    ) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Chart,
            text: None,
            runs: None,
            asset_id: None,
            table: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: Some(ChartDef {
                kind,
                category_path: category_path.into(),
                series,
                empty: false,
            }),
            children: None,
            style_hints: None,
            frame: None,
            role: None,
        })
    }

    pub fn repeat(id: impl AsRef<str>, children: Vec<Node>) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Repeat,
            text: None,
            runs: None,
            asset_id: None,
            table: None,
            children: Some(children),
            style_hints: None,
            frame: None,
            role: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
        })
    }

    pub fn conditional(id: impl AsRef<str>, children: Vec<Node>) -> Result<Self, IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind: NodeKind::Conditional,
            text: None,
            runs: None,
            asset_id: None,
            table: None,
            children: Some(children),
            style_hints: None,
            frame: None,
            role: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
        })
    }

    /// Attaches the positioned placement box (builder; producers of schema-1
    /// documents call this on every node).
    pub fn framed(mut self, frame: Frame) -> Self {
        self.frame = Some(frame);
        self
    }

    /// Attaches the closed style struct (builder).
    pub fn styled(mut self, style: NodeStyle) -> Self {
        self.style_hints = style.into_option();
        self
    }

    /// Attaches rich runs to a text node (builder).
    pub fn with_runs(mut self, runs: Vec<TextRun>) -> Self {
        self.runs = Some(runs);
        self.text = None;
        self
    }

    /// Attaches the table definition to a table node (builder).
    pub fn with_table(mut self, table: TableDef) -> Self {
        self.table = Some(table);
        self
    }

    /// Marks a section as the page header/footer stamp of a positioned document.
    pub fn with_role(mut self, role: SectionRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Every child subtree of this node: `children`, plus the table cell
    /// subtrees when this is a table node (WP9 — cells are full node storage).
    pub fn child_subtrees(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().flatten().chain(
            self.table
                .iter()
                .flat_map(|t| t.rows.iter())
                .flat_map(|r| &r.cells)
                .flat_map(|c| &c.children),
        )
    }

    pub fn validate(&self) -> Result<(), IrError> {
        if self.kind == NodeKind::Text && self.text.is_none() && self.runs.is_none() {
            return Err(IrError::TextNodeWithoutText(self.id.to_string()));
        }
        // WP9 per-kind shape (docs/FORMAT.md §Runs / §Images / §Tables): a
        // construct on the wrong node kind is a producer lie, never a silent
        // attribute.
        if self.runs.is_some() && self.kind != NodeKind::Text {
            return Err(IrError::RunsOutsideTextNode(self.id.to_string()));
        }
        if self.asset_id.is_some() && self.kind != NodeKind::Image {
            return Err(IrError::AssetRefOutsideImage(self.id.to_string()));
        }
        if self.table.is_some() && self.kind != NodeKind::Table {
            return Err(IrError::TableOnNonTableNode(self.id.to_string()));
        }
        // WP10 per-kind shape (docs/FORMAT.md §Checkbox): same producer-lie
        // rule as tables — the def exists only on checkbox nodes.
        if self.checkbox.is_some() && self.kind != NodeKind::Checkbox {
            return Err(IrError::CheckboxOnNonCheckboxNode(self.id.to_string()));
        }
        // WP10 per-kind shape (docs/FORMAT.md §Barcode): same producer-lie
        // rule — the def exists only on barcode nodes.
        if self.barcode.is_some() && self.kind != NodeKind::Barcode {
            return Err(IrError::BarcodeOnNonBarcodeNode(self.id.to_string()));
        }
        // WP10 per-kind shape (docs/FORMAT.md §Crosstab): same producer-lie
        // rule — the def exists only on crosstab nodes.
        if self.crosstab.is_some() && self.kind != NodeKind::Crosstab {
            return Err(IrError::CrosstabOnNonCrosstabNode(self.id.to_string()));
        }
        // WP10 per-kind shape (docs/FORMAT.md §Chart): same producer-lie
        // rule — the def exists only on chart nodes.
        if self.chart.is_some() && self.kind != NodeKind::Chart {
            return Err(IrError::ChartOnNonChartNode(self.id.to_string()));
        }
        match self.kind {
            NodeKind::Text => {
                if self.runs.is_some() && self.text.is_some() {
                    return Err(IrError::TextRunsMixed(self.id.to_string()));
                }
                if let Some(runs) = &self.runs {
                    if runs.is_empty() {
                        return Err(IrError::TextRunsMixed(self.id.to_string()));
                    }
                    for run in runs {
                        // The historical error keeps its identity: a literal
                        // run with no text and no binding is the empty-run case.
                        if !run.is_break() && !run.is_dynamic() && run.text.is_empty() {
                            return Err(IrError::EmptyRunText(self.id.to_string()));
                        }
                        if let Err(reason) = run.validate() {
                            return Err(IrError::InvalidRun(self.id.to_string(), reason));
                        }
                    }
                }
            }
            NodeKind::Image => {
                if let Some(asset) = &self.asset_id
                    && asset.trim().is_empty()
                {
                    return Err(IrError::EmptyImageAssetRef(self.id.to_string()));
                }
            }
            NodeKind::Table => {
                let Some(table) = &self.table else {
                    return Err(IrError::TableNodeWithoutDef(self.id.to_string()));
                };
                table.validate(&self.id.to_string())?;
            }
            NodeKind::Checkbox => {
                if self.checkbox.is_none() {
                    return Err(IrError::CheckboxNodeWithoutDef(self.id.to_string()));
                }
            }
            NodeKind::Barcode => {
                if self.barcode.is_none() {
                    return Err(IrError::BarcodeNodeWithoutDef(self.id.to_string()));
                }
            }
            NodeKind::Crosstab => {
                let Some(def) = &self.crosstab else {
                    return Err(IrError::CrosstabNodeWithoutDef(self.id.to_string()));
                };
                if def.row_key_path.trim().is_empty() {
                    return Err(IrError::CrosstabEmptyRowKey(self.id.to_string()));
                }
                if def.col_key_path.trim().is_empty() {
                    return Err(IrError::CrosstabEmptyColKey(self.id.to_string()));
                }
                // The measure path feeds the cell buckets: a value aggregation
                // needs it; the row-counting kinds count rows without it.
                // Running/row-number kinds never finalize a cell — rejected.
                let row_counting = matches!(def.agg, TotalKind::Count | TotalKind::CountDistinct);
                if def.measure_path.trim().is_empty() && !row_counting {
                    return Err(IrError::CrosstabInvalidAgg(self.id.to_string()));
                }
                if !def.agg.is_final() {
                    return Err(IrError::CrosstabInvalidAgg(self.id.to_string()));
                }
            }
            NodeKind::Chart => {
                let Some(def) = &self.chart else {
                    return Err(IrError::ChartNodeWithoutDef(self.id.to_string()));
                };
                if def.empty {
                    // D018 / CE6: the explicit empty chart - the source
                    // declared a placement with no definition. The renderer
                    // draws the bare axes and warns `chart.empty`; a def that
                    // claims `empty` while carrying a shape is a producer lie.
                    if !def.category_path.trim().is_empty() || !def.series.is_empty() {
                        return Err(IrError::ChartEmptyWithShape(self.id.to_string()));
                    }
                } else {
                    if def.category_path.trim().is_empty() {
                        return Err(IrError::ChartEmptyCategoryPath(self.id.to_string()));
                    }
                    if def.series.is_empty() {
                        return Err(IrError::ChartWithoutSeries(self.id.to_string()));
                    }
                    for series in &def.series {
                        if series.path.trim().is_empty() {
                            return Err(IrError::ChartEmptySeriesPath(self.id.to_string()));
                        }
                        // A point aggregates the series values per category:
                        // running/row-number kinds never finalize one - rejected.
                        if !series.agg.is_final() {
                            return Err(IrError::ChartInvalidAgg(self.id.to_string()));
                        }
                    }
                    // A pie renders one ring: the closed shape carries exactly one
                    // series, so a multi-series pie never drops a series silently.
                    if def.kind == ChartKind::Pie && def.series.len() != 1 {
                        return Err(IrError::ChartPieMultipleSeries(self.id.to_string()));
                    }
                }
            }
            _ => {}
        }
        for child in self.child_subtrees() {
            child.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Section,
    Text,
    Field,
    Repeat,
    Conditional,
    /// Embedded media leaf (D014 / WP9, docs/FORMAT.md §Images): the node
    /// references an `assets[]` entry by `assetId`. `assetId` may be absent
    /// when the source declared the placement without data — the runtime
    /// renders the empty box and warns.
    Image,
    /// Grid leaf (D014 / WP9, docs/FORMAT.md §Tables): `table` carries the
    /// columns, rows and spanned cells; cell subtrees are full nodes.
    Table,
    /// Boolean leaf (D014 / WP10, docs/FORMAT.md §Checkbox): `checkbox` marks
    /// the node kind; the boolean value resolves through the bindings
    /// registry (`fieldPath` or `expr`), like a field. Unbound = unchecked +
    /// runtime warning (never a guessed true).
    Checkbox,
    /// Symbol leaf (D014 / WP10, docs/FORMAT.md §Barcode): `barcode` carries
    /// the closed symbology; the value resolves through the bindings registry
    /// (`fieldPath` or `expr`), like a field. The runtime encodes the value to
    /// the module matrix and renders it (HTML SVG / PDF rects) — the PDF bars
    /// ship in the same WP as the kind (docs/EXECUTIVE-PLAN.md §WP10).
    Barcode,
    /// Pivot leaf (D014 / WP10, docs/FORMAT.md §Crosstab): `crosstab` carries
    /// the closed definition (one row key, one column key, one measure, one
    /// aggregation). The runtime aggregates the row source into the dense
    /// matrix at render time — the matrix is never stored on the node (data
    /// lives with the host), and a missing row×column combination renders the
    /// empty cell.
    Crosstab,
    /// Chart leaf (D014 / WP10, docs/FORMAT.md §Chart): `chart` carries the
    /// closed definition (one kind, one category path, the value series). The
    /// runtime aggregates the row source into the points at render time — the
    /// points are never stored on the node — and renders the same geometry in
    /// HTML SVG and PDF vector ops.
    Chart,
    /// Gauge leaf (D018 / CE3, docs/FORMAT.md §Gauge): `gauge` carries the
    /// closed definition (kind, value path, min/max, bands). The runtime
    /// resolves the value per placement and draws the dial/bar in HTML SVG and
    /// PDF vector ops.
    Gauge,
    /// Sparkline leaf (D018 / CE3, docs/FORMAT.md §Sparkline): `sparkline`
    /// carries the closed compact-series definition; the points aggregate over
    /// the row source at render time and draw as a line/bar strip.
    Sparkline,
    /// Map leaf (D018 / CE3, docs/FORMAT.md §Map): `map` carries the closed
    /// choropleth definition; the feature geometry is host data (GeoJSON
    /// polygons) and the runtime projects it into the frame.
    Map,
}

/// The checkbox definition (`checkbox` on a `checkbox` node, D014 / WP10,
/// docs/FORMAT.md §Checkbox). Empty by design in WP10: the kind carries the
/// semantics, the binding carries the value, the label is not a supported
/// source attribute yet. The struct stays closed — an unknown key fails the
/// read — and gives later work a versioned anchor (the WP10 kind pattern).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckboxDef {}

/// The closed barcode symbology set (D014 / WP10, docs/FORMAT.md §Barcode):
/// `code128 | code39 | ean13 | qr`. A source symbology outside the set is an
/// `Open` ledger row at import time — the set never widens silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BarcodeSymbology {
    Code128,
    Code39,
    Ean13,
    Qr,
}

impl BarcodeSymbology {
    pub fn as_str(&self) -> &'static str {
        match self {
            BarcodeSymbology::Code128 => "code128",
            BarcodeSymbology::Code39 => "code39",
            BarcodeSymbology::Ean13 => "ean13",
            BarcodeSymbology::Qr => "qr",
        }
    }
}

/// The barcode definition (`barcode` on a `barcode` node, D014 / WP10,
/// docs/FORMAT.md §Barcode): the closed symbology plus the binding-carried
/// value. The struct stays closed — an unknown key fails the read — and the
/// value itself is never stored on the node (data lives with the host).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BarcodeDef {
    pub symbology: BarcodeSymbology,
}

impl Default for BarcodeDef {
    fn default() -> Self {
        // The defensive default for lenient readers (validate still requires
        // the def on every barcode node): Code 128 — the general-purpose
        // symbology, never a guessed data value.
        BarcodeDef {
            symbology: BarcodeSymbology::Code128,
        }
    }
}

/// The crosstab totals flags (`totals` on a crosstab def, D014 / WP10,
/// docs/FORMAT.md §Crosstab): `perRow` = the trailing "Total" **column**
/// (each row's value across all columns), `perColumn` = the trailing
/// "Total" **row** (each column's value across all rows). Absent = no
/// totals; both flags ride the same closed aggregation as the cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrosstabTotals {
    #[serde(default)]
    pub per_row: bool,
    #[serde(default)]
    pub per_column: bool,
}

/// The crosstab definition (`crosstab` on a `crosstab` node, D014 / WP10,
/// docs/FORMAT.md §Crosstab): the closed pivot shape — exactly one row key,
/// one column key, one measure, one aggregation over the row source (the
/// repeat the measure path names, else the primary repeat). The matrix is
/// computed at render time from the host data: multi-measure, multi-level
/// and irregular source pivots never narrow into this shape — they stay
/// `Open` ledger rows at import time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrosstabDef {
    /// The row-dimension key path (resolved per source row, alias-head aware).
    pub row_key_path: String,
    /// The column-dimension key path (resolved per source row).
    pub col_key_path: String,
    /// The measure path feeding the aggregation per cell. Empty is legal only
    /// with the row-counting aggregations (`count`/`countDistinct` — the cells
    /// count rows, not values; validate enforces).
    #[serde(default)]
    pub measure_path: String,
    /// The cell aggregation (closed `TotalKind`): `sum | count | countDistinct
    /// | avg | min | max | stDev | stDevP | var | varP`. Running/row-number
    /// kinds never finalize a cell — validate rejects them here.
    pub agg: TotalKind,
    /// The optional grand totals (`None` = no totals row/column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totals: Option<CrosstabTotals>,
    /// Grid lines between the cells (`def.grid`, WP10 D3): `true` draws the
    /// pinned cell border (0.5pt solid #999999, `border-collapse`) on HTML
    /// and PDF alike. Import-only knob — the designer does not edit it.
    #[serde(default)]
    pub grid: bool,
    /// Suppress rows whose every cell stayed empty (Crystal
    /// `EnableSuppressEmptyRows` semantics): an all-empty row drops after
    /// finalize; a row with at least one valued cell always stays.
    #[serde(default)]
    pub suppress_empty_rows: bool,
    /// Suppress columns whose every cell stayed empty (Crystal
    /// `EnableSuppressEmptyColumns` semantics); same drop-after-finalize rule.
    #[serde(default)]
    pub suppress_empty_columns: bool,
    /// Multi-level row keys (D018 / CE3, docs/FORMAT.md §Crosstab): when
    /// present this is the **complete** level list and `row_key_path` must
    /// equal its first entry. Absent = the single `row_key_path` level.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub row_keys: Vec<String>,
    /// Multi-level column keys, same rule as `row_keys`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub col_keys: Vec<String>,
}

/// The closed chart kind set (D014 / WP10, docs/FORMAT.md §Chart). A source
/// chart outside it (3D, dual-axis, radar, …) stays an `Open` ledger row at
/// import — the set never widens silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    Bar,
    Line,
    Pie,
}

impl ChartKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ChartKind::Bar => "bar",
            ChartKind::Line => "line",
            ChartKind::Pie => "pie",
        }
    }
}

/// One chart series (docs/FORMAT.md §Chart): the value path, resolved per
/// source row exactly like a crosstab measure path, aggregated per category.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartSeries {
    /// The value path feeding the series (alias-head aware, like a total's
    /// `fieldPath`).
    pub path: String,
    /// The per-category aggregation (closed finalizable `TotalKind`; running
    /// kinds never finalize a point — validate rejects them here).
    pub agg: TotalKind,
}

/// The closed chart def (D014 / WP10, docs/FORMAT.md §Chart): one kind, one
/// category path, one or more series. The points aggregate at render time
/// from the row source and are never stored on the node - a category a
/// series never observed renders without the point (the gap, never an
/// invented zero). `empty` (D018 / CE6) is the explicit empty chart: the
/// source declared a placement with no definition, the runtime draws the
/// bare axes and warns `chart.empty`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartDef {
    /// The closed kind: `bar | line | pie` (pie renders the first series).
    pub kind: ChartKind,
    /// The category path (resolved per source row, alias-head aware).
    pub category_path: String,
    /// The value series; pie charts render the first series only.
    pub series: Vec<ChartSeries>,
    /// Explicit empty chart (D018 / CE6): the source carried no definition.
    /// `categoryPath`/`series` are empty and the kind is the default frame.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub empty: bool,
}

/// One rich run (D014 / WP9 + PR2, docs/FORMAT.md §Runs): the literal text plus
/// the run's own style overrides over the node's `styleHints`. The closed style
/// grammar is `fontFamily`, `fontSize` (pt), `bold`, `italic`, `underline`,
/// `strike`, `color`, `letterSpacing` (mm) — a source attribute outside it
/// stays an `Open` ledger row on the run (importers never widen the struct).
///
/// A run is **literal xor dynamic**: either `text` carries the content, or the
/// run carries exactly one of `fieldPath`/`expr` and the value resolves inline
/// at render time (the text flow keeps the literal runs and the dynamic value
/// in one paragraph — never an absolute-frame flatten). `paragraph` starts a
/// paragraph at this run (the first run after a `"\n"` break or the first run
/// of the list) and carries the paragraph's line spacing and indents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextRun {
    /// The literal content; exactly `"\n"` marks the line/paragraph break
    /// (consumers translate: `<br>` in HTML, a hard line break in the PDF).
    /// Absent on a dynamic run.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The run's style overrides; `None` inherits the node's style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<RunStyle>,
    /// Inline field reference (docs/FORMAT.md §Runs): the data path resolved
    /// with the same loop-alias-first rules a field node uses. The value
    /// renders in the run's slot; a missing value renders empty (never a
    /// placeholder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_path: Option<String>,
    /// Inline expression script (docs/FORMAT.md §Expressions): the lowered
    /// Rhai binding, evaluated with the same cursor a field node uses. The
    /// value renders in the run's slot; a missing value renders empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr: Option<Expr>,
    /// Paragraph attributes starting at this run (line spacing and indents).
    /// Absent = the paragraph keeps the node's style (the natural line height,
    /// no indent). Never carried by the `"\n"` break marker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paragraph: Option<ParagraphStyle>,
}

impl TextRun {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: None,
            field_path: None,
            expr: None,
            paragraph: None,
        }
    }

    pub fn styled(text: impl Into<String>, style: RunStyle) -> Self {
        Self {
            text: text.into(),
            style: Some(style),
            field_path: None,
            expr: None,
            paragraph: None,
        }
    }

    /// A dynamic run bound to a data path (literal text stays empty).
    pub fn field(path: impl Into<String>) -> Self {
        Self {
            text: String::new(),
            style: None,
            field_path: Some(path.into()),
            expr: None,
            paragraph: None,
        }
    }

    /// A dynamic run bound to a lowered script (literal text stays empty).
    pub fn script(expr: Expr) -> Self {
        Self {
            text: String::new(),
            style: None,
            field_path: None,
            expr: Some(expr),
            paragraph: None,
        }
    }

    pub fn with_style(mut self, style: RunStyle) -> Self {
        self.style = Some(style);
        self
    }

    pub fn with_paragraph(mut self, paragraph: ParagraphStyle) -> Self {
        self.paragraph = Some(paragraph);
        self
    }

    /// The `"\n"` break marker.
    pub fn is_break(&self) -> bool {
        self.text == "\n"
    }

    /// A dynamic run carries a field path or a script (exactly one).
    pub fn is_dynamic(&self) -> bool {
        self.field_path.is_some() || self.expr.is_some()
    }

    /// The closed run invariant (docs/FORMAT.md §Runs): literal xor dynamic,
    /// `fieldPath` xor `expr`, a valid script language, and paragraph
    /// attributes only on a run that starts a paragraph.
    pub fn validate(&self) -> Result<(), String> {
        if self.is_break() {
            if self.is_dynamic() {
                return Err("the \"\\n\" break marker carries no data binding".to_string());
            }
            if self.paragraph.is_some() {
                return Err(
                    "the \"\\n\" break marker starts no paragraph (put `paragraph` on the first run after the break)"
                        .to_string(),
                );
            }
            return Ok(());
        }
        match (&self.field_path, &self.expr) {
            (Some(_), Some(_)) => {
                return Err("a run carries fieldPath xor expr, never both".to_string());
            }
            (Some(path), None) => {
                if path.trim().is_empty() {
                    return Err("a run fieldPath must not be empty".to_string());
                }
                if !self.text.is_empty() {
                    return Err(
                        "a dynamic run carries no literal text (a run is literal xor dynamic)"
                            .to_string(),
                    );
                }
            }
            (None, Some(expr)) => {
                if expr.source.trim().is_empty() {
                    return Err("a run expression script must not be empty".to_string());
                }
                if expr.lang != "rhai" {
                    return Err(format!(
                        "run expression language {:?} is not supported (this producer writes \"rhai\" only)",
                        expr.lang
                    ));
                }
                if !self.text.is_empty() {
                    return Err(
                        "a dynamic run carries no literal text (a run is literal xor dynamic)"
                            .to_string(),
                    );
                }
            }
            (None, None) => {
                if self.text.is_empty() {
                    return Err(
                        "a run carries literal text or a fieldPath/expr binding (drop the run; a line break is the \"\\n\" run)"
                            .to_string(),
                    );
                }
            }
        }
        if let Some(paragraph) = &self.paragraph {
            paragraph.validate()?;
        }
        Ok(())
    }
}

/// Paragraph attributes of one rich-text paragraph (PR2, docs/FORMAT.md §Runs):
/// the line pitch and the left/right/first-line indents. The paragraph starts
/// at the run that carries this object (the first run of the list or the first
/// run after a `"\n"` break). Lengths are mm.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParagraphStyle {
    /// The paragraph's line pitch (a multiple of the natural line height or a
    /// fixed mm value); absent = the node's style (`styleHints.lineHeight`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<LineSpacing>,
    /// The paragraph's indents in mm; absent = no indent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indent: Option<ParagraphIndent>,
}

impl ParagraphStyle {
    pub fn is_empty(&self) -> bool {
        self.line_spacing.is_none() && self.indent.is_none()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.is_empty() {
            return Err(
                "a paragraph object carries lineSpacing or indent (drop the empty object)"
                    .to_string(),
            );
        }
        if let Some(spacing) = &self.line_spacing {
            spacing.validate()?;
        }
        if let Some(indent) = &self.indent
            && indent.is_empty()
        {
            return Err(
                "a paragraph indent carries left/right/firstLine (drop the empty object)"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// Paragraph line spacing (PR2): exactly one of `multiple` (a positive ratio
/// of the natural line height) or `exact` (a fixed line pitch in mm). The
/// Crystal model's `LineSpacing` maps one-to-one (`multiple` / `exact_twips`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineSpacing {
    /// A multiple of the natural line height (e.g. `1.5`); must be positive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiple: Option<f64>,
    /// A fixed line pitch in mm; must be positive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact: Option<Mm>,
}

impl LineSpacing {
    pub fn validate(&self) -> Result<(), String> {
        match (self.multiple, &self.exact) {
            (Some(multiple), None) => {
                if !multiple.is_finite() || multiple <= 0.0 {
                    return Err("lineSpacing.multiple must be a positive finite number".to_string());
                }
                Ok(())
            }
            (None, Some(exact)) => {
                let value = exact.as_f64();
                if value.is_nan() || value <= 0.0 {
                    return Err("lineSpacing.exact must be a positive mm value".to_string());
                }
                Ok(())
            }
            (Some(_), Some(_)) => {
                Err("lineSpacing carries multiple xor exact, never both".to_string())
            }
            (None, None) => {
                Err("lineSpacing carries multiple or exact (drop the empty object)".to_string())
            }
        }
    }
}

/// Paragraph indents (PR2), mm: `left`/`right` shift the paragraph's line
/// box, `firstLine` indents the first line only (negative = hanging indent).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParagraphIndent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<Mm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<Mm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_line: Option<MmSigned>,
}

impl ParagraphIndent {
    pub fn is_empty(&self) -> bool {
        self.left.is_none() && self.right.is_none() && self.first_line.is_none()
    }
}

/// The closed run-style struct (`runs[].style`, docs/FORMAT.md §Runs). A
/// hand-written deserializer rejects unknown keys — the map-era sink (§4)
/// never returns through rich runs.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Font size in pt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    /// Strikethrough (PR2: the Crystal run grammar's `Strikethrough`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strike: Option<bool>,
    /// CSS color syntax as authored (same rule as `NodeStyle::color`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Extra tracking in mm (PR2: the Crystal run grammar's character
    /// spacing; negative values are allowed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter_spacing: Option<f64>,
}

impl RunStyle {
    pub fn is_empty(&self) -> bool {
        self == &RunStyle::default()
    }
}

impl<'de> Deserialize<'de> for RunStyle {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = serde_json::Map::<String, serde_json::Value>::deserialize(deserializer)?;
        let mut style = RunStyle::default();
        for (key, value) in &map {
            match key.as_str() {
                "fontFamily" => {
                    style.font_family = Some(
                        value
                            .as_str()
                            .map(str::to_string)
                            .ok_or_else(|| "run style key fontFamily expects a string".to_string())
                            .map_err(serde::de::Error::custom)?,
                    );
                }
                "fontSize" => {
                    style.font_size = Some(
                        value
                            .as_f64()
                            .filter(|v| *v > 0.0)
                            .ok_or_else(|| {
                                "run style key fontSize expects a positive pt number".to_string()
                            })
                            .map_err(serde::de::Error::custom)?,
                    );
                }
                "bold" => {
                    style.bold = Some(
                        value
                            .as_bool()
                            .ok_or_else(|| "run style key bold expects a boolean".to_string())
                            .map_err(serde::de::Error::custom)?,
                    );
                }
                "italic" => {
                    style.italic = Some(
                        value
                            .as_bool()
                            .ok_or_else(|| "run style key italic expects a boolean".to_string())
                            .map_err(serde::de::Error::custom)?,
                    );
                }
                "underline" => {
                    style.underline = Some(
                        value
                            .as_bool()
                            .ok_or_else(|| "run style key underline expects a boolean".to_string())
                            .map_err(serde::de::Error::custom)?,
                    );
                }
                "strike" => {
                    style.strike = Some(
                        value
                            .as_bool()
                            .ok_or_else(|| "run style key strike expects a boolean".to_string())
                            .map_err(serde::de::Error::custom)?,
                    );
                }
                "letterSpacing" => {
                    style.letter_spacing = Some(
                        value
                            .as_f64()
                            .filter(|v| v.is_finite())
                            .ok_or_else(|| {
                                "run style key letterSpacing expects a finite mm number".to_string()
                            })
                            .map_err(serde::de::Error::custom)?,
                    );
                }
                "color" => {
                    style.color = Some(
                        value
                            .as_str()
                            .map(str::to_string)
                            .ok_or_else(|| "run style key color expects a string".to_string())
                            .map_err(serde::de::Error::custom)?,
                    );
                }
                other => {
                    return Err(serde::de::Error::custom(
                        IrError::InvalidRunStyle(other.to_string()).to_string(),
                    ));
                }
            }
        }
        Ok(style)
    }
}

/// One embedded media entry (`assets[]`, D014 / WP9, docs/FORMAT.md §Images):
/// bytes travel inside the `.rpts` as base64; the loss ledger only ever keeps
/// the sha256 of the decoded bytes (§3.3 — never the base64).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    /// Unique within the file (`^[A-Za-z0-9_-]+$`).
    pub id: String,
    /// IANA media type; producers write `image/*` only (validate rejects
    /// anything else — a non-image resource stays an `Open` ledger row).
    pub media_type: String,
    /// Base64 of the media bytes.
    pub data_base64: String,
}

impl Asset {
    /// The decoded media bytes; `None` when the base64 is not decodable
    /// (validate rejects those, this is the defensive read path).
    pub fn decoded(&self) -> Option<Vec<u8>> {
        crate::b64::decode(&self.data_base64)
    }
}

/// The grid definition of a table node (`Node.table`, D014 / WP9,
/// docs/FORMAT.md §Tables): the column widths in millimetres and the rows of
/// spanned cells. Cell subtrees are full nodes (ids, bindings, guards) and
/// their ids join the document's global id set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableDef {
    /// Column widths in mm (all positive; the grid is exactly this wide).
    pub columns: Vec<Mm>,
    pub rows: Vec<TableRow>,
}

impl TableDef {
    pub fn validate(&self, node_id: &str) -> Result<(), IrError> {
        if self.columns.is_empty() {
            return Err(IrError::TableWithoutColumns(node_id.to_string()));
        }
        if self.columns.iter().any(|c| c.as_f64() <= 0.0) {
            return Err(IrError::InvalidColumnWidth(node_id.to_string()));
        }
        if self.rows.is_empty() {
            return Err(IrError::TableWithoutRows(node_id.to_string()));
        }
        // Grid placement (docs/FORMAT.md §Tables): a cell auto-places at the
        // first free column of its row; spans occupy the covered region.
        // Collisions and overflows are producer lies — validate rejects them.
        let columns = self.columns.len();
        let mut occupied: std::collections::HashSet<(usize, usize)> =
            std::collections::HashSet::new();
        for (r, row) in self.rows.iter().enumerate() {
            if row.cells.is_empty() {
                return Err(IrError::TableRowWithoutCells(node_id.to_string()));
            }
            let mut c = 0usize;
            for cell in &row.cells {
                let cs = cell.col_span.unwrap_or(1) as usize;
                let rs = cell.row_span.unwrap_or(1) as usize;
                if cs == 0 {
                    return Err(IrError::InvalidColSpan(node_id.to_string()));
                }
                if rs == 0 {
                    return Err(IrError::InvalidRowSpan(node_id.to_string()));
                }
                while occupied.contains(&(r, c)) {
                    c += 1;
                }
                if c + cs > columns {
                    return Err(IrError::TableCellsExceedColumns(node_id.to_string(), r + 1));
                }
                for dr in 0..rs {
                    for dc in 0..cs {
                        if !occupied.insert((r + dr, c + dc)) {
                            return Err(IrError::TableCellsExceedColumns(
                                node_id.to_string(),
                                r + 1,
                            ));
                        }
                    }
                }
                c += cs;
            }
        }
        Ok(())
    }
}

/// One row of a table (`TableDef.rows`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableRow {
    pub cells: Vec<TableCell>,
}

/// One cell of a table row: the leaf content subtree (text/field/image —
/// containers inside a cell are not part of the WP9 capability), the span
/// over the grid and the cell's own closed style (background/borders/padding).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableCell {
    #[serde(default)]
    pub children: Vec<Node>,
    /// Columns covered (default 1; the grid validator keeps spans in bounds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_span: Option<u32>,
    /// Rows covered (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_span: Option<u32>,
    /// The cell's closed style struct (same grammar as `Node.styleHints`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_hints: Option<NodeStyle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub node_id: NodeId,
    pub field_path: String,
    /// Script expression (D014 / WP5, docs/FORMAT.md §Expressions): the lowered
    /// Rhai script of a compound/fieldless formula. `None` for plain field
    /// bindings; when present, `fieldPath` stays empty (exactly one data source
    /// per node — validate rejects a fallback path next to a script).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr: Option<Expr>,
}

/// A lowered expression script (`bindings[].expr`, docs/FORMAT.md §Expressions).
/// The only language producers write is `"rhai"`; the field stays open for
/// additive engines of later versions (readers apply the documented fallback).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expr {
    pub lang: String,
    pub source: String,
}

/// Visibility guard (D014 / WP7, docs/FORMAT.md §Visibility): the node is
/// hidden where the script evaluates truthy (suppress semantics). `expr`
/// serializes explicitly: `null` is the *unresolved-guard* marker (the source
/// guard exists but does not lower — the object stays hidden and the ledger
/// keeps the `Open` row with the payload), never a shorthand for "no guard"
/// (absence from the registry is the always-visible default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Visibility {
    pub node_id: NodeId,
    /// `Some` = the lowered Rhai script (truthy → hidden); `None` = the guard
    /// the import could not lower (hidden, `Open` ledger row).
    #[serde(default)]
    pub expr: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repeat {
    pub node_id: NodeId,
    pub collection_path: String,
    pub alias: String,
    /// Groups (D014 / WP8, docs/FORMAT.md §Groups): ordered = nesting order
    /// (outermost first). The positioned paginator sorts the row source by the
    /// keys (stable, per-level [`GroupDef::sort_dir`]) and breaks the row
    /// stream at key change, printing `header`/`footer` bands. Positioned-only
    /// (the flow chunker cannot break on key change — validate rejects groups
    /// on `"0"` files, like frames/roles/columns). `default` keeps reading
    /// pre-WP8 files; producers write it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupDef>,
    /// Row filter (D014 / WP11, docs/FORMAT.md §Filters): the lowered Rhai
    /// script of the source record selection — a row stays in the repeat's row
    /// source where the script evaluates truthy (the cursor reads the row and
    /// its source index during selection). `None` = no filter: an import that
    /// could not lower its record selection keeps the `Open` ledger row with
    /// the payload and the repeat renders the full collection. `default` keeps
    /// reading pre-WP11 files; producers write it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Expr>,
}

/// Row order the positioned paginator applies per group key
/// (docs/FORMAT.md §Groups). `Other` preserves values from newer producers —
/// additive enum values share the same `schemaVersion`; consumers degrade
/// to the documented fallback (no reorder, like `none`), they never fail hard.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum SortDir {
    #[default]
    Asc,
    Desc,
    /// Keep the data order (Crystal "in original order"): break-on-change only.
    None,
    Other(String),
}

impl SortDir {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
            Self::None => "none",
            Self::Other(s) => s,
        }
    }
}

impl Serialize for SortDir {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for SortDir {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(match s.as_str() {
            "asc" => Self::Asc,
            "desc" => Self::Desc,
            "none" => Self::None,
            other => Self::Other(other.to_string()),
        })
    }
}

/// One group of a repeat (`repeat.groups[]`, D014 / WP8, docs/FORMAT.md
/// §Groups): the key whose consecutive-row change opens a new group instance,
/// plus the header/footer bands printed at the boundaries. Bands are section
/// nodes with frames relative to the repeat's content box (the row-box origin);
/// their subtrees are full nodes (ids, bindings, guards) but never live in
/// `document` — the paginator places them at the group boundaries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupDef {
    /// Unique within the repeat (`^[A-Za-z0-9_-]+$`).
    pub id: String,
    /// Row-relative key path (same head rules as `totals[].fieldPath`:
    /// `OrderLines.Name` resolves to `row["Name"]` when the row source's alias
    /// or collection head is `OrderLines`).
    pub key_path: String,
    /// Bucket the key value by a calendar period before sorting/breaking
    /// (PR5, docs/FORMAT.md §Groups): the value must be an ISO date string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<crate::v2::GroupPeriod>,
    /// Row ordering the paginator applies before breaking (default `asc`).
    #[serde(default)]
    pub sort_dir: SortDir,
    /// Re-print the header when the group continues on the next page
    /// (default `true` — the positioned contract; producers write `false`
    /// only when the source disables the repeat, e.g. Crystal
    /// `RepeatGroupHeader`).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub repeat_header: bool,
    /// Group pagination options (D018 / CE3): the runtime adapter carries them
    /// from the v2 model to the paginator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_together: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_groups_per_page: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_new_page: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub union: Option<crate::v2::GroupUnion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height_to_start_new_page: Option<Mm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_page_number: Option<bool>,
    /// Band printed when a group opens (frame relative to the repeat content
    /// box; the first row of the group is the active loop scope). Sections only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<Node>,
    /// Band printed when the group closes (the last row of the group is the
    /// active loop scope). Sections only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footer: Option<Node>,
}

fn default_true() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

/// Conditional guard operator. `Other` preserves operators from newer producers
/// (additive enum values share the same `schemaVersion`): consumers degrade
/// to the documented fallback (children once), they never fail hard on same-version files.
#[derive(Debug, Clone, PartialEq)]
pub enum ConditionOperator {
    Truthy,
    Falsy,
    Equals,
    NotEquals,
    Other(String),
}

impl ConditionOperator {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Truthy => "truthy",
            Self::Falsy => "falsy",
            Self::Equals => "equals",
            Self::NotEquals => "notEquals",
            Self::Other(s) => s,
        }
    }
}

impl Serialize for ConditionOperator {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ConditionOperator {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(match s.as_str() {
            "truthy" => Self::Truthy,
            "falsy" => Self::Falsy,
            "equals" => Self::Equals,
            "notEquals" => Self::NotEquals,
            _ => Self::Other(s),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Condition {
    pub node_id: NodeId,
    pub field_path: String,
    pub operator: ConditionOperator,
    /// Scalar literal (string/number/boolean) for equals/notEquals; absent for
    /// truthy/falsy. Enforced by `ProjectIr::validate`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

/// Aggregate operation of a `totals[]` entry (`docs/FORMAT.md` §Totals, D014
/// WP4). The twelve named kinds are the fixed list of the format: an importer
/// never writes anything else (an aggregate outside the list stays an `Open`
/// ledger row). `Other` preserves operators from newer producers — additive
/// enum values share the same `schemaVersion`; the reader reports `enum.unsupported`
/// (placeholder + children), they never fail hard on same-version files.
#[derive(Debug, Clone, PartialEq)]
pub enum TotalKind {
    Sum,
    Count,
    CountDistinct,
    Avg,
    Min,
    Max,
    StDev,
    StDevP,
    Var,
    VarP,
    RunningValue,
    RowNumber,
    Other(String),
}

impl TotalKind {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Sum => "sum",
            Self::Count => "count",
            Self::CountDistinct => "countDistinct",
            Self::Avg => "avg",
            Self::Min => "min",
            Self::Max => "max",
            Self::StDev => "stDev",
            Self::StDevP => "stDevP",
            Self::Var => "var",
            Self::VarP => "varP",
            Self::RunningValue => "runningValue",
            Self::RowNumber => "rowNumber",
            Self::Other(s) => s,
        }
    }

    /// `true` for the kinds whose displayed value is the completed bucket
    /// (`false` for the running kinds `runningValue`/`rowNumber`).
    pub fn is_final(&self) -> bool {
        !matches!(self, Self::RunningValue | Self::RowNumber | Self::Other(_))
    }
}

impl Serialize for TotalKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TotalKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(match s.as_str() {
            "sum" => Self::Sum,
            "count" => Self::Count,
            "countDistinct" => Self::CountDistinct,
            "avg" => Self::Avg,
            "min" => Self::Min,
            "max" => Self::Max,
            "stDev" => Self::StDev,
            "stDevP" => Self::StDevP,
            "var" => Self::Var,
            "varP" => Self::VarP,
            "runningValue" => Self::RunningValue,
            "rowNumber" => Self::RowNumber,
            other => Self::Other(other.to_string()),
        })
    }
}

/// Bucket of a total's accumulator (`docs/FORMAT.md` §Totals). `Other`
/// preserves values from newer producers for forward-compatible reading.
#[derive(Debug, Clone, PartialEq)]
pub enum TotalScope {
    Report,
    Group,
    Page,
    Other(String),
}

impl TotalScope {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Report => "report",
            Self::Group => "group",
            Self::Page => "page",
            Self::Other(s) => s,
        }
    }
}

impl Serialize for TotalScope {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TotalScope {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(match s.as_str() {
            "report" => Self::Report,
            "group" => Self::Group,
            "page" => Self::Page,
            other => Self::Other(other.to_string()),
        })
    }
}

/// One aggregate (`docs/FORMAT.md` §Totals): a computed value displayed on the
/// `field` nodes in `nodeIds` (which carry no `bindings` entry — one data
/// source per node). `fieldPath` is resolved row-relative against the row
/// source (the repeat whose alias — or collection head — matches the path's
/// head); empty only for `count`/`rowNumber`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TotalDef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_ids: Vec<NodeId>,
    pub kind: TotalKind,
    pub field_path: String,
    pub scope: TotalScope,
    /// `group` scope only: the key path whose change between consecutive rows
    /// resets the bucket. Enforced by `ProjectIr::validate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_on: Option<String>,
}

/// Ledger status of a loss entry ([docs/LOSS-MAP.md](../../docs/LOSS-MAP.md) §1).
/// There is no `Covered`/`CarriedWithPayload`: a closed construct is in the IR
/// and produces no entry at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LossStatus {
    Open,
    OutOfScope,
}

impl LossStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::OutOfScope => "outOfScope",
        }
    }
}

impl Serialize for LossStatus {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for LossStatus {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(match s.as_str() {
            "open" => Self::Open,
            "outOfScope" => Self::OutOfScope,
            other => {
                return Err(serde::de::Error::unknown_variant(
                    other,
                    &["open", "outOfScope"],
                ));
            }
        })
    }
}

/// One catalogued occurrence ([docs/LOSS-MAP.md](../../docs/LOSS-MAP.md) §3.3):
/// `catalogId` is the LOSS-MAP row (repeatable across importers), `sourceRef` is
/// the stable source anchor (object name or XML path; collisions get a `#2`
/// suffix), `occurrenceId` is its hash fingerprint. `nodeIds` is a jump hint and
/// may dangle — node deletion never touches the ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LossEntry {
    pub catalog_id: String,
    pub status: LossStatus,
    pub source_ref: String,
    pub occurrence_id: String,
    /// Human-readable note (mandatory for decode entries without a payload).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Source blob for `Open` entries (formula, pattern, coordinates, …) — the
    /// input of the WP that closes this row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_ids: Vec<String>,
}

impl LossEntry {
    pub fn new(
        namer: &mut OccurrenceNamer,
        catalog_id: impl Into<String>,
        status: LossStatus,
        source_ref: impl Into<String>,
    ) -> Self {
        let catalog_id = catalog_id.into();
        let source_ref: String = source_ref.into();
        // The occurrence id is derived from the raw anchor (decision replay
        // stays stable); the stored anchor is a serialized surface too, so a
        // secret-looking name is redacted before the ledger row exists.
        let (source_ref, occurrence_id) = namer.resolve(&catalog_id, &source_ref);
        let source_ref = crate::redact::redact_secrets(&source_ref);
        Self {
            catalog_id,
            status,
            source_ref,
            occurrence_id,
            message: None,
            payload: None,
            node_ids: Vec::new(),
        }
    }

    pub fn with_message(&mut self, message: impl Into<String>) -> &mut Self {
        let message: String = message.into();
        self.message = Some(crate::redact::redact_secrets(&message));
        self
    }

    pub fn with_payload(&mut self, payload: impl Into<String>) -> &mut Self {
        // PR8: a loss payload is a serialized surface. A formula, pattern or
        // connection fragment that carries a credential is redacted here, once,
        // before it can reach the `.rpts` file or the ledger.
        let payload: String = payload.into();
        self.payload = Some(crate::redact::redact_secrets(&payload));
        self
    }

    pub fn with_node_ids(&mut self, node_ids: Vec<String>) -> &mut Self {
        self.node_ids = node_ids;
        self
    }
}

/// A recorded re-import decision: reapplied when the same `occurrenceId` turns
/// up again, otherwise kept as an orphan in the ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LossDecision {
    pub occurrence_id: String,
    pub catalog_id: String,
    pub source_ref: String,
    pub patch: serde_json::Value,
}

/// First 16 hex chars of sha256(`catalogId` + NUL + `sourceRef`) (D014 §3.3).
pub fn loss_occurrence_id(catalog_id: &str, source_ref: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(catalog_id.as_bytes());
    hasher.update([0u8]);
    hasher.update(source_ref.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Source-ref allocator for loss entries: within one family the first
/// occurrence keeps its `sourceRef`; repeats get `#2`, `#3`, … appended so the
/// derived `occurrenceId` stays unique.
#[derive(Debug, Default, Clone)]
pub struct OccurrenceNamer {
    seen: std::collections::HashMap<(String, String), usize>,
}

impl OccurrenceNamer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the (possibly suffixed) `sourceRef` and its `occurrenceId`.
    pub fn resolve(&mut self, catalog_id: &str, source_ref: &str) -> (String, String) {
        let counter = self
            .seen
            .entry((catalog_id.to_string(), source_ref.to_string()))
            .or_insert(0);
        *counter += 1;
        let resolved = if *counter == 1 {
            source_ref.to_string()
        } else {
            format!("{source_ref}#{}", *counter)
        };
        let id = loss_occurrence_id(catalog_id, &resolved);
        (resolved, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_format_grammar_accepts_locale_separators() {
        for pattern in [
            "0", "#,##0", "0.00", "#,##0.00", "#.##0,00", "0,00", "#.##0",
        ] {
            assert!(
                check_format_pattern(FormatKind::Number, pattern).is_ok(),
                "{pattern} must be accepted"
            );
        }
        for pattern in ["#.##0.0", "0.0,00", "#,00", "0.", "#,##0,000"] {
            assert!(
                check_format_pattern(FormatKind::Number, pattern).is_err(),
                "{pattern} must be rejected"
            );
        }
    }

    #[test]
    fn negative_sections_and_weekday_tokens_validate() {
        for pattern in [
            "#,##0.00;(#,##0.00)",
            "'$'#,##0.00;('$'#,##0.00)",
            "0.00;0.00",
        ] {
            assert!(
                check_format_pattern(FormatKind::Number, pattern).is_ok(),
                "{pattern} must be accepted"
            );
        }
        for pattern in ["0;", "0;()", "0;(0);(0)"] {
            assert!(
                check_format_pattern(FormatKind::Number, pattern).is_err(),
                "{pattern} must be rejected"
            );
        }
        for pattern in [
            "dddd",
            "ddd dd/MM/yyyy",
            "dddd, dd MMMM yyyy",
            "HH:mm",
            "HH:mm:ss",
        ] {
            assert!(
                check_format_pattern(FormatKind::Date, pattern).is_ok(),
                "{pattern} must be accepted"
            );
        }
    }

    #[test]
    fn custom_page_size_round_trips() {
        let json = serde_json::json!({
            "width": 215.9, "height": 279.4
        });
        let size: PageSize = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(
            size,
            PageSize::Custom(CustomSize {
                width: Mm::from_f64(215.9).unwrap(),
                height: Mm::from_f64(279.4).unwrap()
            })
        );
        assert_eq!(serde_json::to_value(&size).unwrap(), json);
    }

    #[test]
    fn preset_page_sizes_round_trip_verbatim() {
        let cases = [
            (PresetSize::A4, "\"A4\""),
            (PresetSize::A5, "\"A5\""),
            (PresetSize::Letter, "\"Letter\""),
            (PresetSize::Legal, "\"Legal\""),
        ];
        for (size, expected) in cases {
            assert_eq!(serde_json::to_string(&size).unwrap(), expected);
            let back: PresetSize = serde_json::from_str(expected).unwrap();
            assert_eq!(back, size);
        }
    }

    #[test]
    fn wrong_schema_version_is_rejected() {
        let mut ir = blank_ir();
        ir.schema_version = "9".to_string();
        let err = serde_json::to_value(&ir).unwrap_err();
        assert!(err.to_string().contains("unsupported schemaVersion"));
    }

    #[test]
    fn invalid_node_id_is_rejected() {
        let json = serde_json::json!({
            "schemaVersion": "0",
            "meta": { "name": "x" },
            "pageSetup": {
                "size": "A4",
                "margins": { "top": 0.0, "right": 0.0, "bottom": 0.0, "left": 0.0 }
            },
            "fields": [],
            "document": { "id": "bad id!", "kind": "section" },
            "bindings": [],
            "repeats": []
        });
        let err = serde_json::from_value::<ProjectIr>(json).unwrap_err();
        assert!(err.to_string().contains("invalid node id"));
    }

    #[test]
    fn text_node_requires_text_on_validate() {
        let node = Node {
            id: NodeId::new("t").unwrap(),
            kind: NodeKind::Text,
            text: None,
            runs: None,
            asset_id: None,
            table: None,
            children: None,
            style_hints: None,
            frame: None,
            role: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
        };
        assert!(matches!(
            node.validate(),
            Err(IrError::TextNodeWithoutText(_))
        ));
    }

    #[test]
    fn blank_ir_validates_and_round_trips() {
        let ir = blank_ir();
        ir.validate().unwrap();
        let json = serde_json::to_value(&ir).unwrap();
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert_eq!(back, ir);
    }

    #[test]
    fn meta_importer_is_additive_and_round_trips() {
        // WP12: the producing importer is optional and additive.
        let mut ir = blank_ir();
        ir.meta.importer = Some("rdl".to_string());
        ir.validate().unwrap();
        let json = serde_json::to_value(&ir).unwrap();
        assert_eq!(json["meta"]["importer"], "rdl");
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert_eq!(back.meta.importer.as_deref(), Some("rdl"));
        // A pre-WP12 file has no key and reads with `None`.
        let json = serde_json::to_value(blank_ir()).unwrap();
        assert!(json["meta"].get("importer").is_none());
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert!(back.meta.importer.is_none());
    }

    #[test]
    fn validate_rejects_duplicate_node_ids() {
        let mut ir = blank_ir();
        let dup = Node::field("docTitle").unwrap();
        ir.document.children.as_mut().unwrap().push(dup);
        assert!(matches!(ir.validate(), Err(IrError::DuplicateNodeId(_))));
    }

    #[test]
    fn validate_rejects_unknown_binding_node() {
        let mut ir = blank_ir();
        ir.bindings.push(Binding {
            node_id: NodeId::new("ghost").unwrap(),
            field_path: "x".to_string(),
            expr: None,
        });
        assert!(matches!(ir.validate(), Err(IrError::UnknownBindingNode(_))));
    }

    #[test]
    fn validate_rejects_binding_to_non_field_node() {
        let mut ir = blank_ir();
        ir.bindings[0].node_id = NodeId::new("docTitle").unwrap();
        assert!(matches!(
            ir.validate(),
            Err(IrError::BindingTargetNotField(_))
        ));
    }

    #[test]
    fn validate_rejects_empty_binding_path() {
        let mut ir = blank_ir();
        ir.bindings[0].field_path = String::new();
        assert!(matches!(ir.validate(), Err(IrError::EmptyBindingPath(_))));
    }

    #[test]
    fn validate_rejects_repeat_targeting_non_repeat_node() {
        let mut ir = blank_ir();
        ir.repeats[0].node_id = NodeId::new("docTitle").unwrap();
        assert!(matches!(
            ir.validate(),
            Err(IrError::RepeatTargetNotRepeat(_))
        ));
    }

    #[test]
    fn validate_rejects_empty_repeat_binding() {
        let mut ir = blank_ir();
        ir.repeats[0].alias = String::new();
        assert!(matches!(ir.validate(), Err(IrError::EmptyRepeatBinding(_))));
    }

    #[test]
    fn validate_rejects_duplicate_field_paths() {
        let mut ir = blank_ir();
        ir.fields.push(Field {
            path: "customer.name".to_string(),
            kind: FieldType::String,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        });
        assert!(matches!(ir.validate(), Err(IrError::DuplicateFieldPath(_))));
    }

    #[test]
    fn validate_rejects_wrong_schema_version() {
        let mut ir = blank_ir();
        ir.schema_version = "9".to_string();
        assert!(matches!(
            ir.validate(),
            Err(IrError::UnsupportedSchemaVersion(_))
        ));
    }

    fn blank_ir() -> ProjectIr {
        ProjectIr {
            schema_version: IR_SCHEMA_VERSION.to_string(),
            meta: Meta {
                importer: None,
                name: "Blank report".to_string(),
                description: None,
            },
            page_setup: PageSetup {
                size: PageSize::Preset(PresetSize::A4),
                margins: Margins {
                    top: Mm::from_i64(20).unwrap(),
                    right: Mm::from_i64(15).unwrap(),
                    bottom: Mm::from_i64(20).unwrap(),
                    left: Mm::from_i64(15).unwrap(),
                },
                columns: None,
                running_header: Some("{{reportName}}".to_string()),
                running_footer: None,
                show_page_numbers: Some(true),
            },
            fields: vec![
                Field {
                    path: "customer.name".to_string(),
                    kind: FieldType::String,
                    label: Some("Customer name".to_string()),
                    format: None,
                    prompt: None,
                    default: None,
                    multi: None,
                },
                Field {
                    path: "item.qty".to_string(),
                    kind: FieldType::Number,
                    label: None,
                    format: None,
                    prompt: None,
                    default: None,
                    multi: None,
                },
            ],
            document: Node {
                id: NodeId::new("root").unwrap(),
                kind: NodeKind::Section,
                text: None,
                runs: None,
                asset_id: None,
                table: None,
                children: Some(vec![
                    Node::text("docTitle", "Invoice").unwrap(),
                    Node::field("customerName").unwrap(),
                    Node::repeat("itemsBlock", vec![Node::field("itemQty").unwrap()]).unwrap(),
                ]),
                style_hints: None,
                frame: None,
                role: None,
                checkbox: None,
                barcode: None,
                crosstab: None,
                chart: None,
            },
            layout: Layout::Flow,
            bindings: vec![Binding {
                node_id: NodeId::new("customerName").unwrap(),
                field_path: "customer.name".to_string(),
                expr: None,
            }],
            repeats: vec![Repeat {
                node_id: NodeId::new("itemsBlock").unwrap(),
                collection_path: "items".to_string(),
                alias: "item".to_string(),
                groups: Vec::new(),
                filter: None,
            }],
            conditions: Vec::new(),
            visibilities: Vec::new(),
            losses: Vec::new(),
            decisions: Vec::new(),
            totals: Vec::new(),
            assets: Vec::new(),
        }
    }

    fn blank_ir_with_conditional() -> ProjectIr {
        let mut ir = blank_ir();
        ir.document
            .children
            .as_mut()
            .unwrap()
            .push(Node::conditional("vipBlock", vec![Node::field("vipNote").unwrap()]).unwrap());
        ir
    }

    // --- Groups (WP8, docs/FORMAT.md §Groups) --------------------------------

    /// A minimal positioned document: every node framed, one body-level repeat
    /// (built on the `positioned_ir` fixture of the WP3 tests).
    fn positioned_repeat_ir() -> ProjectIr {
        let mut ir = positioned_ir();
        let repeat = Node::repeat(
            "itemsBlock",
            vec![
                Node::field("itemQty")
                    .unwrap()
                    .framed(frame(0.0, 0.0, 180.0, 8.0)),
            ],
        )
        .unwrap()
        .framed(frame(0.0, 32.0, 180.0, 8.0));
        ir.document.children.as_mut().unwrap().push(repeat);
        ir.repeats.push(Repeat {
            node_id: NodeId::new("itemsBlock").unwrap(),
            collection_path: "OrderLines".to_string(),
            alias: "orderlines".to_string(),
            groups: Vec::new(),
            filter: None,
        });
        ir
    }

    fn group_fixture(sort_dir: SortDir) -> GroupDef {
        GroupDef {
            id: "byRegion".to_string(),
            key_path: "OrderLines.Region".to_string(),
            period: None,
            sort_dir,
            repeat_header: true,
            keep_together: None,
            visible_groups_per_page: None,
            start_new_page: None,
            union: None,
            min_height_to_start_new_page: None,
            reset_page_number: None,
            header: Some(
                Node::section(
                    "groupHeader",
                    vec![Node::field("groupLabel").unwrap().framed(Frame::new(
                        MmSigned::from_i64(0),
                        MmSigned::from_i64(0),
                        Mm::from_i64(60).unwrap(),
                        Mm::from_i64(8).unwrap(),
                    ))],
                )
                .unwrap()
                .framed(Frame::new(
                    MmSigned::from_i64(0),
                    MmSigned::from_i64(0),
                    Mm::from_i64(180).unwrap(),
                    Mm::from_i64(8).unwrap(),
                )),
            ),
            footer: None,
        }
    }

    #[test]
    fn groups_round_trip_and_missing_registry_defaults_empty() {
        let mut ir = positioned_repeat_ir();
        ir.repeats[0].groups = vec![group_fixture(SortDir::Desc)];
        // The header band's field node may carry a binding (a full node).
        ir.bindings.push(Binding {
            node_id: NodeId::new("groupLabel").unwrap(),
            field_path: "OrderLines.Region".to_string(),
            expr: None,
        });
        ir.validate().unwrap();
        let json = serde_json::to_value(&ir).unwrap();
        assert!(json["repeats"][0]["groups"].is_array());
        assert_eq!(json["repeats"][0]["groups"][0]["id"], "byRegion");
        // repeatHeader defaults to true and is skipped when true.
        assert!(
            json["repeats"][0]["groups"][0]
                .get("repeatHeader")
                .is_none()
        );
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert_eq!(back, ir);
        // A pre-WP8 file reads with an empty registry and produces write it.
        let old = serde_json::json!({
            "schemaVersion": "1",
            "meta": { "name": "x" },
            "pageSetup": {
                "size": "A4",
                "margins": { "top": 0.0, "right": 0.0, "bottom": 0.0, "left": 0.0 }
            },
            "fields": [],
            "document": { "id": "root", "kind": "section", "frame": { "x": 0, "y": 0, "width": 180, "height": 8 } },
            "bindings": [],
            "repeats": []
        });
        let back: ProjectIr = serde_json::from_value(old).unwrap();
        assert!(back.repeats.is_empty());
    }

    #[test]
    fn sort_dir_round_trips_and_tolerates_unknowns() {
        for (dir, json) in [
            (SortDir::Asc, "\"asc\""),
            (SortDir::Desc, "\"desc\""),
            (SortDir::None, "\"none\""),
        ] {
            assert_eq!(serde_json::to_string(&dir).unwrap(), json);
            let back: SortDir = serde_json::from_str(json).unwrap();
            assert_eq!(back, dir);
        }
        let other: SortDir = serde_json::from_str("\"topN\"").unwrap();
        assert_eq!(other, SortDir::Other("topN".to_string()));
        assert_eq!(serde_json::to_string(&other).unwrap(), "\"topN\"");
    }

    #[test]
    fn validate_rejects_groups_on_flow_document() {
        let mut ir = blank_ir();
        ir.repeats[0].groups = vec![group_fixture(SortDir::Asc)];
        assert!(matches!(
            ir.validate(),
            Err(IrError::GroupsOutsidePositioned(_))
        ));
    }

    #[test]
    fn validate_rejects_bad_duplicate_or_empty_group_ids() {
        let mut ir = positioned_repeat_ir();
        ir.repeats[0].groups = vec![group_fixture(SortDir::Asc)];
        ir.repeats[0].groups[0].id = "bad id!".to_string();
        assert!(matches!(ir.validate(), Err(IrError::InvalidGroupId(_))));
        ir.repeats[0].groups[0].id = "g1".to_string();
        let mut duplicate = ir.repeats[0].groups[0].clone();
        // No bands on the duplicate: only the id collides (band ids collide
        // globally and are a different error, see the uniqueness test).
        duplicate.header = None;
        ir.repeats[0].groups.push(duplicate);
        assert!(matches!(ir.validate(), Err(IrError::DuplicateGroupId(_))));
        ir.repeats[0].groups[1].id = "g2".to_string();
        ir.repeats[0].groups[1].key_path = "   ".to_string();
        assert!(matches!(ir.validate(), Err(IrError::EmptyGroupKeyPath(_))));
    }

    // --- Row filters (WP11, docs/FORMAT.md §Filters) -------------------------

    #[test]
    fn repeat_filter_round_trips_and_defaults_absent() {
        let mut ir = positioned_repeat_ir();
        ir.repeats[0].filter = Some(Expr {
            lang: "rhai".to_string(),
            source: "field(\"OrderLines.Amount\") > 0".to_string(),
        });
        ir.validate().unwrap();
        let json = serde_json::to_value(&ir).unwrap();
        assert_eq!(json["repeats"][0]["filter"]["lang"], "rhai");
        assert!(
            json["repeats"][0]["filter"]["source"]
                .as_str()
                .unwrap()
                .contains("field(\"OrderLines.Amount\")")
        );
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert_eq!(back, ir);
        // A pre-WP11 file reads without the key (no filter).
        let bare = positioned_repeat_ir();
        let json = serde_json::to_value(&bare).unwrap();
        assert!(json["repeats"][0].get("filter").is_none());
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert!(back.repeats[0].filter.is_none());
    }

    #[test]
    fn validate_rejects_non_rhai_or_empty_filter_scripts() {
        let mut ir = positioned_repeat_ir();
        ir.repeats[0].filter = Some(Expr {
            lang: "js".to_string(),
            source: "field(\"x\") > 0".to_string(),
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::InvalidRepeatFilterLang(_))
        ));
        ir.repeats[0].filter = Some(Expr {
            lang: "rhai".to_string(),
            source: "   ".to_string(),
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::EmptyRepeatFilterScript(_))
        ));
    }

    #[test]
    fn validate_rejects_non_section_or_role_carrying_bands() {
        let mut ir = positioned_repeat_ir();
        ir.repeats[0].groups = vec![group_fixture(SortDir::Asc)];
        // A text node is not a band box.
        ir.repeats[0].groups[0].header = Some(
            Node::text("groupHeader", "not a box")
                .unwrap()
                .framed(Frame::new(
                    MmSigned::from_i64(0),
                    MmSigned::from_i64(0),
                    Mm::from_i64(180).unwrap(),
                    Mm::from_i64(8).unwrap(),
                )),
        );
        assert!(matches!(
            ir.validate(),
            Err(IrError::GroupBandNotSection(_))
        ));
        // A band subtree node carrying a page role: never executed there.
        ir.repeats[0].groups[0].header = Some(
            Node::section("groupHeader", vec![Node::field("groupLabel").unwrap()])
                .unwrap()
                .with_role(SectionRole::PageHeader)
                .framed(Frame::new(
                    MmSigned::from_i64(0),
                    MmSigned::from_i64(0),
                    Mm::from_i64(180).unwrap(),
                    Mm::from_i64(8).unwrap(),
                )),
        );
        // The band root carries a role; the subtree field is missing a frame.
        assert!(matches!(
            ir.validate(),
            Err(IrError::RoleInsideGroupBand(_))
        ));
    }

    #[test]
    fn group_band_ids_join_global_uniqueness() {
        let mut ir = positioned_repeat_ir();
        ir.repeats[0].groups = vec![group_fixture(SortDir::Asc)];
        // nameField already exists in the document: the band root may not reuse it.
        ir.repeats[0].groups[0].header = Some(
            Node::section(
                "nameField",
                vec![Node::field("groupLabel").unwrap().framed(Frame::new(
                    MmSigned::from_i64(0),
                    MmSigned::from_i64(0),
                    Mm::from_i64(60).unwrap(),
                    Mm::from_i64(8).unwrap(),
                ))],
            )
            .unwrap()
            .framed(Frame::new(
                MmSigned::from_i64(0),
                MmSigned::from_i64(0),
                Mm::from_i64(180).unwrap(),
                Mm::from_i64(8).unwrap(),
            )),
        );
        assert!(matches!(ir.validate(), Err(IrError::DuplicateNodeId(_))));
    }

    #[test]
    fn validate_rejects_band_node_without_frame() {
        let mut ir = positioned_repeat_ir();
        ir.repeats[0].groups = vec![group_fixture(SortDir::Asc)];
        // The header's child lost its frame: positioned nodes always carry one.
        if let Some(header) = &mut ir.repeats[0].groups[0].header {
            header.children.as_mut().unwrap()[0].frame = None;
        }
        assert!(matches!(ir.validate(), Err(IrError::MissingFrame(_))));
    }

    #[test]
    fn bindings_and_visibilities_reach_group_band_nodes() {
        let mut ir = positioned_repeat_ir();
        ir.repeats[0].groups = vec![group_fixture(SortDir::Asc)];
        // A binding to the band's field node resolves through find_node_anywhere.
        ir.bindings.push(Binding {
            node_id: NodeId::new("groupLabel").unwrap(),
            field_path: "OrderLines.Region".to_string(),
            expr: None,
        });
        ir.visibilities.push(Visibility {
            node_id: NodeId::new("groupLabel").unwrap(),
            expr: None,
        });
        ir.validate().unwrap();
        // …and an unknown node still fails.
        let mut ir = ir.clone();
        ir.bindings.push(Binding {
            node_id: NodeId::new("ghost").unwrap(),
            field_path: "x.y".to_string(),
            expr: None,
        });
        assert!(matches!(ir.validate(), Err(IrError::UnknownBindingNode(_))));
    }

    #[test]
    fn condition_operators_round_trip() {
        for (op, json) in [
            (ConditionOperator::Truthy, "\"truthy\""),
            (ConditionOperator::Falsy, "\"falsy\""),
            (ConditionOperator::Equals, "\"equals\""),
            (ConditionOperator::NotEquals, "\"notEquals\""),
        ] {
            assert_eq!(serde_json::to_string(&op).unwrap(), json);
            let back: ConditionOperator = serde_json::from_str(json).unwrap();
            assert_eq!(back, op);
        }
    }

    #[test]
    fn unknown_condition_operator_is_preserved_for_forward_compatibility() {
        let op: ConditionOperator = serde_json::from_str("\"gt\"").unwrap();
        assert_eq!(op, ConditionOperator::Other("gt".to_string()));
        assert_eq!(serde_json::to_string(&op).unwrap(), "\"gt\"");
    }

    #[test]
    fn conditional_ir_round_trips() {
        let mut ir = blank_ir_with_conditional();
        ir.conditions.push(Condition {
            node_id: NodeId::new("vipBlock").unwrap(),
            field_path: "customer.isVip".to_string(),
            operator: ConditionOperator::Truthy,
            value: None,
        });
        ir.validate().unwrap();
        let json = serde_json::to_value(&ir).unwrap();
        assert!(json["conditions"].is_array());
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert_eq!(back, ir);
    }

    #[test]
    fn missing_conditions_field_deserializes_empty() {
        // `conditions` is additive (same schemaVersion): old files keep loading;
        // producers always write the registry (sibling of bindings/repeats).
        let json = serde_json::json!({
            "schemaVersion": "0",
            "meta": { "name": "x" },
            "pageSetup": {
                "size": "A4",
                "margins": { "top": 0.0, "right": 0.0, "bottom": 0.0, "left": 0.0 }
            },
            "fields": [],
            "document": { "id": "root", "kind": "section" },
            "bindings": [],
            "repeats": []
        });
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert!(back.conditions.is_empty());
        assert_eq!(
            serde_json::to_value(&back).unwrap()["conditions"],
            serde_json::json!([])
        );
    }

    #[test]
    fn validate_rejects_unknown_condition_node() {
        let mut ir = blank_ir_with_conditional();
        ir.conditions.push(Condition {
            node_id: NodeId::new("ghost").unwrap(),
            field_path: "customer.isVip".to_string(),
            operator: ConditionOperator::Truthy,
            value: None,
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::UnknownConditionNode(_))
        ));
    }

    #[test]
    fn validate_rejects_condition_targeting_non_conditional_node() {
        let mut ir = blank_ir_with_conditional();
        ir.conditions.push(Condition {
            node_id: NodeId::new("docTitle").unwrap(),
            field_path: "customer.isVip".to_string(),
            operator: ConditionOperator::Truthy,
            value: None,
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::ConditionTargetNotConditional(_))
        ));
    }

    #[test]
    fn validate_rejects_empty_condition_path() {
        let mut ir = blank_ir_with_conditional();
        ir.conditions.push(Condition {
            node_id: NodeId::new("vipBlock").unwrap(),
            field_path: String::new(),
            operator: ConditionOperator::Truthy,
            value: None,
        });
        assert!(matches!(ir.validate(), Err(IrError::EmptyConditionPath(_))));
    }

    #[test]
    fn validate_rejects_equals_without_value() {
        let mut ir = blank_ir_with_conditional();
        ir.conditions.push(Condition {
            node_id: NodeId::new("vipBlock").unwrap(),
            field_path: "customer.status".to_string(),
            operator: ConditionOperator::Equals,
            value: None,
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::ConditionValueMissing(_))
        ));
    }

    #[test]
    fn validate_rejects_truthy_with_value() {
        let mut ir = blank_ir_with_conditional();
        ir.conditions.push(Condition {
            node_id: NodeId::new("vipBlock").unwrap(),
            field_path: "customer.isVip".to_string(),
            operator: ConditionOperator::Truthy,
            value: Some(serde_json::json!(true)),
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::ConditionValueNotApplicable(_))
        ));
    }

    #[test]
    fn validate_rejects_non_scalar_condition_value() {
        let mut ir = blank_ir_with_conditional();
        ir.conditions.push(Condition {
            node_id: NodeId::new("vipBlock").unwrap(),
            field_path: "customer.status".to_string(),
            operator: ConditionOperator::Equals,
            value: Some(serde_json::json!({ "x": 1 })),
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::ConditionValueNotScalar(_))
        ));
    }

    // --- Visibility (WP7, docs/FORMAT.md §Visibility) ------------------------

    #[test]
    fn visibility_round_trips_with_explicit_null_expr() {
        // The unresolved guard (`expr: null`) serializes explicitly: the
        // marker must survive the round trip and the absence of the registry
        // keeps pre-WP7 files reading (serde default).
        let json: serde_json::Value = serde_json::from_str(r#"{
            "schemaVersion": "0",
            "meta": { "name": "t" },
            "pageSetup": { "size": "A4", "margins": { "top": 0, "right": 0, "bottom": 0, "left": 0 } },
            "fields": [],
            "document": { "id": "root", "kind": "section" },
            "bindings": [],
            "repeats": [],
            "visibilities": [{ "nodeId": "root" }]
        }"#)
        .unwrap();
        let ir: ProjectIr = serde_json::from_value(json).unwrap();
        ir.validate().expect("the unresolved guard validates");
        assert_eq!(ir.visibilities.len(), 1);
        assert!(ir.visibilities[0].expr.is_none());
        let back = serde_json::to_value(&ir).unwrap();
        assert_eq!(
            back["visibilities"],
            serde_json::json!([{ "nodeId": "root", "expr": null }])
        );
    }

    #[test]
    fn validate_rejects_unknown_visibility_node() {
        let mut ir = blank_ir();
        ir.visibilities.push(Visibility {
            node_id: NodeId::new("ghost").unwrap(),
            expr: None,
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::UnknownVisibilityNode(_))
        ));
    }

    #[test]
    fn validate_rejects_duplicate_visibility_node() {
        let mut ir = blank_ir();
        for _ in 0..2 {
            ir.visibilities.push(Visibility {
                node_id: NodeId::new("docTitle").unwrap(),
                expr: None,
            });
        }
        assert!(matches!(
            ir.validate(),
            Err(IrError::DuplicateVisibilityNode(_))
        ));
    }

    #[test]
    fn validate_rejects_non_rhai_visibility_lang() {
        let mut ir = blank_ir();
        ir.visibilities.push(Visibility {
            node_id: NodeId::new("docTitle").unwrap(),
            expr: Some(Expr {
                lang: "js".to_string(),
                source: "true".to_string(),
            }),
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::InvalidVisibilityLang(_))
        ));
    }

    #[test]
    fn validate_rejects_empty_visibility_script() {
        let mut ir = blank_ir();
        ir.visibilities.push(Visibility {
            node_id: NodeId::new("docTitle").unwrap(),
            expr: Some(Expr {
                lang: "rhai".to_string(),
                source: "   ".to_string(),
            }),
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::EmptyVisibilityScript(_))
        ));
    }

    // --- Totals (WP4, docs/FORMAT.md §Totals) -------------------------------

    fn ir_with_total(kind: TotalKind, field_path: &str, scope: TotalScope) -> ProjectIr {
        let mut ir = blank_ir();
        // itemQty is a field node and carries no binding in the fixture: a
        // conformant display node out of the box.
        ir.totals.push(TotalDef {
            id: "totalQtySum".to_string(),
            node_ids: vec![NodeId::new("itemQty").unwrap()],
            kind,
            field_path: field_path.to_string(),
            scope,
            reset_on: None,
        });
        ir
    }

    #[test]
    fn totals_round_trip_and_missing_registry_defaults_empty() {
        let mut ir = ir_with_total(TotalKind::Sum, "item.qty", TotalScope::Report);
        ir.totals[0]
            .node_ids
            .push(NodeId::new("customerName").unwrap());
        // customerName was bound; a display node must not be.
        ir.bindings.clear();
        ir.validate().unwrap();
        let json = serde_json::to_value(&ir).unwrap();
        assert!(json["totals"].is_array());
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert_eq!(back, ir);
        // Pre-totals files deserialize with an empty registry and serialize
        // with the key present (producers always write it).
        let old = serde_json::json!({
            "schemaVersion": "0",
            "meta": { "name": "x" },
            "pageSetup": {
                "size": "A4",
                "margins": { "top": 0.0, "right": 0.0, "bottom": 0.0, "left": 0.0 }
            },
            "fields": [],
            "document": { "id": "root", "kind": "section" },
            "bindings": [],
            "repeats": []
        });
        let back: ProjectIr = serde_json::from_value(old).unwrap();
        assert!(back.totals.is_empty());
        assert_eq!(
            serde_json::to_value(&back).unwrap()["totals"],
            serde_json::json!([])
        );
    }

    #[test]
    fn total_kind_and_scope_round_trip_verbatim() {
        let cases = [
            (TotalKind::Sum, "\"sum\""),
            (TotalKind::Count, "\"count\""),
            (TotalKind::CountDistinct, "\"countDistinct\""),
            (TotalKind::Avg, "\"avg\""),
            (TotalKind::Min, "\"min\""),
            (TotalKind::Max, "\"max\""),
            (TotalKind::StDev, "\"stDev\""),
            (TotalKind::StDevP, "\"stDevP\""),
            (TotalKind::Var, "\"var\""),
            (TotalKind::VarP, "\"varP\""),
            (TotalKind::RunningValue, "\"runningValue\""),
            (TotalKind::RowNumber, "\"rowNumber\""),
        ];
        for (kind, json) in cases {
            assert_eq!(serde_json::to_string(&kind).unwrap(), json);
            let back: TotalKind = serde_json::from_str(json).unwrap();
            assert_eq!(back, kind);
        }
        // Additive tolerance: unknown kinds/scopes survive for forward-compatible
        // degradation (placeholder + warning), never a hard failure.
        let kind: TotalKind = serde_json::from_str("\"median\"").unwrap();
        assert_eq!(kind, TotalKind::Other("median".to_string()));
        assert_eq!(serde_json::to_string(&kind).unwrap(), "\"median\"");
        let scope: TotalScope = serde_json::from_str("\"column\"").unwrap();
        assert_eq!(scope, TotalScope::Other("column".to_string()));
    }

    #[test]
    fn validate_rejects_bad_total_ids_and_duplicates() {
        let mut ir = ir_with_total(TotalKind::Sum, "item.qty", TotalScope::Report);
        ir.totals[0].id = "bad id!".to_string();
        assert!(matches!(ir.validate(), Err(IrError::InvalidTotalId(_))));
        ir.totals[0].id = "t1".to_string();
        ir.totals.push(ir.totals[0].clone());
        assert!(matches!(ir.validate(), Err(IrError::DuplicateTotalId(_))));
    }

    #[test]
    fn validate_rejects_field_aggregates_without_field_path() {
        let ir = ir_with_total(TotalKind::Sum, "", TotalScope::Report);
        assert!(matches!(
            ir.validate(),
            Err(IrError::TotalFieldPathRequired(_))
        ));
        // count/rowNumber may carry an empty fieldPath.
        for kind in [TotalKind::Count, TotalKind::RowNumber] {
            ir_with_total(kind, "", TotalScope::Report)
                .validate()
                .unwrap();
        }
    }

    #[test]
    fn validate_enforces_reset_on_shape() {
        let mut ir = ir_with_total(TotalKind::Sum, "item.qty", TotalScope::Group);
        assert!(matches!(
            ir.validate(),
            Err(IrError::TotalResetOnMissing(_))
        ));
        ir.totals[0].reset_on = Some("order.customer".to_string());
        ir.validate().unwrap();
        let mut ir = ir_with_total(TotalKind::Sum, "item.qty", TotalScope::Report);
        ir.totals[0].reset_on = Some("order.customer".to_string());
        assert!(matches!(
            ir.validate(),
            Err(IrError::TotalResetOnUnexpected(_))
        ));
    }

    #[test]
    fn validate_rejects_unknown_shared_or_bound_display_nodes() {
        let mut ir = ir_with_total(TotalKind::Count, "", TotalScope::Report);
        ir.totals[0].node_ids = vec![NodeId::new("ghost").unwrap()];
        assert!(matches!(
            ir.validate(),
            Err(IrError::UnknownTotalNode(_, _))
        ));
        ir.totals[0].node_ids = vec![NodeId::new("docTitle").unwrap()];
        // docTitle is a section in the fixture: not a field node.
        assert!(matches!(
            ir.validate(),
            Err(IrError::TotalNodeNotField(_, _))
        ));
        // itemQty is a field node: valid display node.
        ir.totals[0].node_ids = vec![NodeId::new("itemQty").unwrap()];
        ir.bindings.retain(|b| b.node_id.as_str() != "itemQty");
        ir.validate().unwrap();
        // Two totals on the same node: rejected.
        ir.totals.push(TotalDef {
            id: "t2".to_string(),
            node_ids: vec![NodeId::new("itemQty").unwrap()],
            kind: TotalKind::Count,
            field_path: String::new(),
            scope: TotalScope::Report,
            reset_on: None,
        });
        assert!(matches!(ir.validate(), Err(IrError::TotalNodeShared(_, _))));
        // A display node carrying a binding: rejected (one data source per node).
        ir.totals.pop();
        ir.bindings.push(Binding {
            node_id: NodeId::new("itemQty").unwrap(),
            field_path: "item.qty".to_string(),
            expr: None,
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::TotalNodeAlsoBound(_, _))
        ));
    }

    // --- Loss ledger (WP1, docs/LOSS-MAP.md §3.3) ---------------------------

    fn loss_entry(catalog_id: &str, source_ref: &str) -> LossEntry {
        LossEntry::new(
            &mut OccurrenceNamer::new(),
            catalog_id,
            LossStatus::Open,
            source_ref,
        )
    }

    #[test]
    fn occurrence_id_is_sha256_prefix_and_stable() {
        // Precomputed externally: the first 16 hex chars of
        // sha256("loss.test.family\0object-1").
        assert_eq!(
            loss_occurrence_id("loss.test.family", "object-1"),
            "658feffb8915f4a4"
        );
        assert_eq!(
            loss_occurrence_id("loss.test.family", "object-2"),
            "20ee59616c198a2d"
        );
        // Independent of entry order: recomputing gives the same value.
        assert_eq!(
            loss_occurrence_id("loss.test.family", "object-1"),
            loss_occurrence_id("loss.test.family", "object-1")
        );
    }

    #[test]
    fn same_family_collision_gets_suffix_and_distinct_id() {
        let mut namer = OccurrenceNamer::new();
        let (first_ref, first_id) = namer.resolve("loss.test.family", "obj");
        assert_eq!(first_ref, "obj");
        let (second_ref, second_id) = namer.resolve("loss.test.family", "obj");
        assert_eq!(second_ref, "obj#2");
        assert_ne!(first_id, second_id);
        // Different families never collide, even with identical source refs.
        let (other_ref, other_id) = namer.resolve("loss.other.family", "obj");
        assert_eq!(other_ref, "obj");
        assert_ne!(first_id, other_id);
    }

    #[test]
    fn losses_and_decisions_round_trip() {
        let mut namer = OccurrenceNamer::new();
        let mut ir = blank_ir();
        let mut geometry = LossEntry::new(
            &mut namer,
            "loss.geometry.positions",
            LossStatus::Open,
            "obj-1",
        );
        geometry
            .with_payload("{ x: 12, y: 40 }")
            .with_node_ids(vec!["obj-1".to_string()]);
        ir.losses.push(geometry);
        let mut connections = LossEntry::new(
            &mut namer,
            "loss.data.connections",
            LossStatus::OutOfScope,
            "sql-1",
        );
        connections.with_message("hostData: connection stays with the host");
        ir.losses.push(connections);
        ir.decisions.push(LossDecision {
            occurrence_id: ir.losses[0].occurrence_id.clone(),
            catalog_id: "loss.geometry.positions".to_string(),
            source_ref: "obj-1".to_string(),
            patch: serde_json::json!({ "frame": { "x": 12.0, "y": 40.0 } }),
        });
        ir.validate().unwrap();
        let json = serde_json::to_value(&ir).unwrap();
        assert!(json["losses"].is_array());
        assert!(json["decisions"].is_array());
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert_eq!(back, ir);
    }

    #[test]
    fn missing_losses_and_decisions_deserialize_empty() {
        let json = serde_json::json!({
            "schemaVersion": "0",
            "meta": { "name": "x" },
            "pageSetup": {
                "size": "A4",
                "margins": { "top": 0.0, "right": 0.0, "bottom": 0.0, "left": 0.0 }
            },
            "fields": [],
            "document": { "id": "root", "kind": "section" },
            "bindings": [],
            "repeats": []
        });
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert!(back.losses.is_empty());
        assert!(back.decisions.is_empty());
        // Producers always write the registries.
        let out = serde_json::to_value(&back).unwrap();
        assert_eq!(out["losses"], serde_json::json!([]));
        assert_eq!(out["decisions"], serde_json::json!([]));
    }

    #[test]
    fn validate_rejects_loss_entry_with_empty_identity() {
        let mut ir = blank_ir();
        ir.losses.push(LossEntry {
            catalog_id: String::new(),
            status: LossStatus::Open,
            source_ref: "obj-1".to_string(),
            occurrence_id: loss_occurrence_id("", "obj-1"),
            message: None,
            payload: None,
            node_ids: Vec::new(),
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::LossEntryIncomplete(_))
        ));
    }

    #[test]
    fn validate_rejects_occurrence_mismatch() {
        let mut ir = blank_ir();
        ir.losses.push(LossEntry {
            catalog_id: "loss.geometry.positions".to_string(),
            status: LossStatus::Open,
            source_ref: "obj-1".to_string(),
            occurrence_id: "deadbeefdeadbeef".to_string(),
            message: None,
            payload: None,
            node_ids: Vec::new(),
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::LossOccurrenceMismatch(_))
        ));
    }

    #[test]
    fn validate_rejects_duplicate_occurrence() {
        let mut ir = blank_ir();
        let entry = loss_entry("loss.geometry.positions", "obj-1");
        ir.losses.push(entry.clone());
        ir.losses.push(entry);
        assert!(matches!(
            ir.validate(),
            Err(IrError::LossDuplicateOccurrence(_))
        ));
    }

    #[test]
    fn dangling_loss_node_ids_keep_file_valid() {
        let mut ir = blank_ir();
        let mut entry = loss_entry("loss.geometry.positions", "obj-1");
        entry.with_node_ids(vec!["ghost-node".to_string(), "another-ghost".to_string()]);
        ir.losses.push(entry);
        // nodeIds are jump hints and may dangle; deleting the referenced node
        // never invalidates the file and never touches the ledger.
        ir.validate().unwrap();
    }

    #[test]
    fn orphan_decision_is_conserved_and_valid() {
        let mut ir = blank_ir();
        ir.decisions.push(LossDecision {
            occurrence_id: "1111111111111111".to_string(),
            catalog_id: "loss.geometry.positions".to_string(),
            source_ref: "obj-1".to_string(),
            patch: serde_json::json!({ "note": "kept" }),
        });
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(back.decisions, ir.decisions);
    }

    #[test]
    fn validate_rejects_incomplete_decision() {
        let mut ir = blank_ir();
        ir.decisions.push(LossDecision {
            occurrence_id: String::new(),
            catalog_id: "loss.geometry.positions".to_string(),
            source_ref: "obj-1".to_string(),
            patch: serde_json::json!(null),
        });
        assert!(matches!(
            ir.validate(),
            Err(IrError::LossDecisionIncomplete(_))
        ));
    }

    // --- Positioned layout (WP3, docs/FORMAT.md §Positioned layout) ----------

    fn frame(x: f64, y: f64, w: f64, h: f64) -> Frame {
        Frame::new(
            MmSigned::from_f64(x).unwrap(),
            MmSigned::from_f64(y).unwrap(),
            Mm::from_f64(w).unwrap(),
            Mm::from_f64(h).unwrap(),
        )
    }

    /// A minimal positioned document: root + one header-role section + one body
    /// section with a text, all framed. `frame` coordinates may be negative.
    fn positioned_ir() -> ProjectIr {
        let mut ir = blank_ir();
        ir.layout = Layout::Positioned;
        ir.schema_version = IR_SCHEMA_VERSION_POSITIONED.to_string();
        // The positioned fixture replaces the flow document; drop the flow
        // registry entries that pointed at its nodes.
        ir.bindings = Vec::new();
        ir.repeats = Vec::new();
        let root = Node {
            id: NodeId::new("root").unwrap(),
            kind: NodeKind::Section,
            text: None,
            runs: None,
            asset_id: None,
            table: None,
            children: Some(vec![
                Node {
                    id: NodeId::new("pageHead").unwrap(),
                    kind: NodeKind::Section,
                    text: None,
                    runs: None,
                    asset_id: None,
                    table: None,
                    children: Some(vec![
                        Node::text("headTitle", "Report")
                            .unwrap()
                            .framed(frame(0.0, 0.0, 60.0, 6.0)),
                    ]),
                    style_hints: None,
                    frame: Some(frame(0.0, 0.0, 180.0, 10.0)),
                    role: Some(SectionRole::PageHeader),
                    checkbox: None,
                    barcode: None,
                    crosstab: None,
                    chart: None,
                },
                Node {
                    id: NodeId::new("body").unwrap(),
                    kind: NodeKind::Section,
                    text: None,
                    runs: None,
                    asset_id: None,
                    table: None,
                    children: Some(vec![
                        Node::field("nameField")
                            .unwrap()
                            .framed(frame(0.0, 0.0, 60.0, 6.0)),
                    ]),
                    style_hints: None,
                    frame: Some(frame(0.0, 12.0, 180.0, 20.0)),
                    role: None,
                    checkbox: None,
                    barcode: None,
                    crosstab: None,
                    chart: None,
                },
            ]),
            style_hints: None,
            frame: Some(frame(0.0, 0.0, 180.0, 257.0)),
            role: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
        };
        ir.document = root;
        ir
    }

    #[test]
    fn positioned_ir_validates_and_round_trips() {
        let ir = positioned_ir();
        ir.validate().unwrap();
        let json = serde_json::to_value(&ir).unwrap();
        assert_eq!(json["schemaVersion"], "1");
        assert_eq!(json["layout"], "positioned");
        assert_eq!(json["document"]["frame"]["x"], 0.0);
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert_eq!(back, ir);
    }
    #[test]
    fn negative_frame_coordinates_are_accepted() {
        let mut ir = positioned_ir();
        ir.document.children.as_mut().unwrap()[1]
            .frame
            .as_mut()
            .unwrap()
            .y = MmSigned::from_f64(-3.5).unwrap();
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(
            back.document.children.as_ref().unwrap()[1]
                .frame
                .as_ref()
                .unwrap()
                .y
                .as_f64(),
            -3.5
        );
    }

    #[test]
    fn flow_file_carrying_frames_is_rejected() {
        // A "0" file with frames lies about its version: validate must reject it
        // loudly (and the deserializer must not silently drop the frames).
        let mut ir = positioned_ir();
        ir.layout = Layout::Flow;
        ir.schema_version = IR_SCHEMA_VERSION_FLOW.to_string();
        let err = ir.validate().unwrap_err();
        assert!(matches!(err, IrError::FrameOutsidePositioned(_)));
        let json = serde_json::to_value(&ir).unwrap();
        let back: ProjectIr = serde_json::from_value(json).unwrap();
        assert!(back.document.frame.is_some(), "frames must survive serde");
    }

    #[test]
    fn positioned_layout_on_schema_0_is_rejected() {
        let mut ir = positioned_ir();
        ir.schema_version = IR_SCHEMA_VERSION_FLOW.to_string();
        assert!(matches!(
            ir.validate(),
            Err(IrError::PositionedNeedsSchema1)
        ));
    }

    #[test]
    fn schema_1_flow_document_is_rejected() {
        let mut ir = blank_ir();
        ir.schema_version = IR_SCHEMA_VERSION_POSITIONED.to_string();
        assert!(matches!(
            ir.validate(),
            Err(IrError::Schema1NeedsPositioned)
        ));
    }

    #[test]
    fn positioned_node_without_frame_is_rejected() {
        let mut ir = positioned_ir();
        ir.document.children.as_mut().unwrap()[1].frame = None;
        assert!(matches!(ir.validate(), Err(IrError::MissingFrame(_))));
    }

    #[test]
    fn role_on_flow_document_is_rejected() {
        let mut ir = positioned_ir();
        ir.layout = Layout::Flow;
        ir.schema_version = IR_SCHEMA_VERSION_FLOW.to_string();
        // Strip frames but keep the role.
        let strip = |node: &mut Node| node.frame = None;
        strip(&mut ir.document);
        for child in ir.document.children.iter_mut().flatten() {
            strip(child);
            for grand in child.children.iter_mut().flatten() {
                strip(grand);
            }
        }
        assert!(matches!(
            ir.validate(),
            Err(IrError::RoleOutsidePositioned(_))
        ));
    }

    #[test]
    fn role_on_non_section_is_rejected() {
        let mut ir = positioned_ir();
        let body = &mut ir.document.children.as_mut().unwrap()[1];
        body.role = Some(SectionRole::PageFooter);
        body.kind = NodeKind::Text;
        body.text = Some("x".to_string());
        assert!(matches!(ir.validate(), Err(IrError::RoleOnNonSection(_))));
    }

    #[test]
    fn columns_on_flow_document_is_rejected() {
        let mut ir = blank_ir();
        ir.page_setup.columns = Some(2);
        assert!(matches!(
            ir.validate(),
            Err(IrError::ColumnsOutsidePositioned)
        ));
    }

    #[test]
    fn zero_columns_is_rejected() {
        let mut ir = positioned_ir();
        ir.page_setup.columns = Some(0);
        assert!(matches!(ir.validate(), Err(IrError::InvalidColumns(0))));
    }

    #[test]
    fn columns_on_positioned_document_is_accepted() {
        let mut ir = positioned_ir();
        ir.page_setup.columns = Some(2);
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(back.page_setup.columns, Some(2));
    }

    #[test]
    fn pre_positioned_flow_file_still_loads() {
        // A "0" file without any positioned field keeps loading (serde default).
        let json = serde_json::json!({
            "schemaVersion": "0",
            "meta": { "name": "x" },
            "pageSetup": {
                "size": "A4",
                "margins": { "top": 0.0, "right": 0.0, "bottom": 0.0, "left": 0.0 }
            },
            "fields": [],
            "document": { "id": "root", "kind": "section" },
            "bindings": [],
            "repeats": []
        });
        let ir: ProjectIr = serde_json::from_value(json).unwrap();
        assert_eq!(ir.layout, Layout::Flow);
        assert_eq!(ir.schema_version, "0");
        ir.validate().unwrap();
    }

    #[test]
    fn schema_1_file_is_rejected_by_a_schema_0_reader() {
        // The reader that predates positioned layout accepted exactly "0":
        // feed it a "1" file and it must fail loudly, never guess.
        let ir = positioned_ir();
        let json = serde_json::to_value(&ir).unwrap();
        let schema0_only = |mut ir: ProjectIr| {
            ir.schema_version = IR_SCHEMA_VERSION_FLOW.to_string();
            ir.validate()
        };
        let mut schema1 = json.clone();
        schema1["schemaVersion"] = serde_json::json!("1");
        assert!(schema0_only(serde_json::from_value(schema1).unwrap()).is_err());
    }

    /// A WP9 canvas: the blank IR without the registry entries pointing at its
    /// default document children (tests replace those children).
    fn wp9_ir() -> ProjectIr {
        let mut ir = blank_ir();
        ir.bindings.clear();
        ir.repeats.clear();
        ir.conditions.clear();
        ir.visibilities.clear();
        ir.totals.clear();
        ir
    }

    // ------------------------------------------------------------------
    // WP9 — rich runs (docs/FORMAT.md §Runs, invariant 16)
    // ------------------------------------------------------------------

    #[test]
    fn rich_runs_round_trip_and_validate() {
        let mut ir = wp9_ir();
        ir.document.children = Some(vec![
            Node::rich(
                "richTitle",
                vec![
                    TextRun::styled(
                        "Invoice",
                        RunStyle {
                            bold: Some(true),
                            ..RunStyle::default()
                        },
                    ),
                    TextRun::plain(" "),
                    TextRun::plain("\n"),
                    TextRun::plain("2026"),
                ],
            )
            .unwrap(),
        ]);
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(back, ir);
        let json = serde_json::to_value(&back).unwrap();
        let runs = &json["document"]["children"][0]["runs"];
        assert_eq!(runs[0]["style"]["bold"], serde_json::json!(true));
        assert_eq!(runs[1]["text"], serde_json::json!(" "));
        assert_eq!(runs[2]["text"], serde_json::json!("\n"));
    }

    #[test]
    fn text_node_rejects_both_text_and_runs() {
        let mut ir = wp9_ir();
        let mut node = Node::text("t", "plain").unwrap();
        node.runs = Some(vec![TextRun::plain("rich")]);
        ir.document.children = Some(vec![node]);
        assert!(matches!(ir.validate(), Err(IrError::TextRunsMixed(_))));
    }

    #[test]
    fn empty_runs_and_empty_run_text_are_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::text("t", "plain").unwrap();
        node.text = None;
        node.runs = Some(Vec::new());
        ir.document.children = Some(vec![node]);
        assert!(matches!(ir.validate(), Err(IrError::TextRunsMixed(_))));

        let mut ir = wp9_ir();
        let node = Node::rich("t", vec![TextRun::plain("")]).unwrap();
        ir.document.children = Some(vec![node]);
        assert!(matches!(ir.validate(), Err(IrError::EmptyRunText(_))));
    }

    #[test]
    fn run_style_unknown_key_fails_the_read() {
        let err = serde_json::from_value::<RunStyle>(serde_json::json!({ "font": "Arial" }));
        assert!(err.is_err(), "unknown run style keys are hard read errors");
        let ok = serde_json::from_value::<RunStyle>(serde_json::json!({
            "fontFamily": "Arial", "fontSize": 10.0, "bold": true,
            "italic": false, "underline": true, "color": "#c00"
        }));
        assert!(ok.is_ok());
    }

    #[test]
    fn runs_outside_a_text_node_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::field("f").unwrap();
        node.runs = Some(vec![TextRun::plain("x")]);
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::RunsOutsideTextNode(_))
        ));
    }

    // ------------------------------------------------------------------
    // PR2 — rich-text paragraphs and inline field references
    // ------------------------------------------------------------------

    fn paragraph_fixture() -> ParagraphStyle {
        ParagraphStyle {
            line_spacing: Some(LineSpacing {
                multiple: Some(1.5),
                exact: None,
            }),
            indent: Some(ParagraphIndent {
                left: Some(Mm::from_i64(4).unwrap()),
                right: None,
                first_line: Some(MmSigned::from_i64(-2)),
            }),
        }
    }

    #[test]
    fn rich_runs_round_trip_paragraphs_and_inline_bindings() {
        let mut ir = wp9_ir();
        ir.document.children = Some(vec![
            Node::rich(
                "rich",
                vec![
                    TextRun::plain("Total: ")
                        .with_paragraph(paragraph_fixture())
                        .with_style(RunStyle {
                            bold: Some(true),
                            ..RunStyle::default()
                        }),
                    TextRun::field("order.total"),
                    TextRun::plain("\n"),
                    TextRun::script(Expr {
                        lang: "rhai".to_string(),
                        source: "field(\"order.qty\") * 2.0".to_string(),
                    }),
                ],
            )
            .unwrap(),
        ]);
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(back, ir);
        let json = serde_json::to_value(&back).unwrap();
        let runs = &json["document"]["children"][0]["runs"];
        assert_eq!(runs[0]["paragraph"]["lineSpacing"]["multiple"], 1.5);
        assert_eq!(runs[0]["paragraph"]["indent"]["left"], 4);
        assert_eq!(runs[0]["paragraph"]["indent"]["firstLine"], -2);
        assert_eq!(runs[1]["fieldPath"], "order.total");
        assert_eq!(runs[1]["text"], serde_json::Value::Null);
        assert_eq!(runs[3]["expr"]["lang"], "rhai");
    }

    #[test]
    fn dynamic_runs_are_literal_xor_binding() {
        let mut ir = wp9_ir();
        let mut node = Node::rich("t", vec![TextRun::plain("x")]).unwrap();
        let mut run = TextRun::field("order.total");
        run.text = "fallback".to_string();
        node.runs = Some(vec![run]);
        ir.document.children = Some(vec![node]);
        assert!(matches!(ir.validate(), Err(IrError::InvalidRun(_, _))));

        let mut ir = wp9_ir();
        let mut run = TextRun::field("order.total");
        run.expr = Some(Expr {
            lang: "rhai".to_string(),
            source: "1".to_string(),
        });
        ir.document.children = Some(vec![Node::rich("t", vec![run]).unwrap()]);
        assert!(matches!(ir.validate(), Err(IrError::InvalidRun(_, _))));
    }

    #[test]
    fn run_paragraph_invariants_are_closed() {
        let invalid = |paragraph: ParagraphStyle| {
            let mut ir = wp9_ir();
            let run = TextRun::plain("x").with_paragraph(paragraph);
            ir.document.children = Some(vec![Node::rich("t", vec![run]).unwrap()]);
            matches!(ir.validate(), Err(IrError::InvalidRun(_, _)))
        };
        // Empty paragraph object.
        assert!(invalid(ParagraphStyle::default()));
        // Empty indent object.
        assert!(invalid(ParagraphStyle {
            line_spacing: None,
            indent: Some(ParagraphIndent::default()),
        }));
        // Both spacing kinds / neither / non-positive.
        assert!(invalid(ParagraphStyle {
            line_spacing: Some(LineSpacing {
                multiple: Some(1.2),
                exact: Some(Mm::from_i64(5).unwrap()),
            }),
            indent: None,
        }));
        assert!(invalid(ParagraphStyle {
            line_spacing: Some(LineSpacing {
                multiple: None,
                exact: None,
            }),
            indent: None,
        }));
        assert!(invalid(ParagraphStyle {
            line_spacing: Some(LineSpacing {
                multiple: Some(0.0),
                exact: None,
            }),
            indent: None,
        }));
        // A break marker never starts a paragraph.
        let mut ir = wp9_ir();
        let run = TextRun::plain("\n").with_paragraph(ParagraphStyle {
            line_spacing: Some(LineSpacing {
                multiple: Some(1.5),
                exact: None,
            }),
            indent: None,
        });
        ir.document.children = Some(vec![Node::rich("t", vec![run]).unwrap()]);
        assert!(matches!(ir.validate(), Err(IrError::InvalidRun(_, _))));
    }

    #[test]
    fn run_style_accepts_strike_and_letter_spacing() {
        let style: RunStyle = serde_json::from_value(serde_json::json!({
            "strike": true,
            "letterSpacing": -0.4
        }))
        .expect("the closed grammar carries strike and letterSpacing");
        assert_eq!(style.strike, Some(true));
        assert_eq!(style.letter_spacing, Some(-0.4));
        let err = serde_json::from_value::<RunStyle>(serde_json::json!({
            "letterSpacing": "wide"
        }));
        assert!(err.is_err());
    }

    // ------------------------------------------------------------------
    // WP9 — images and the assets registry (docs/FORMAT.md §Images, 17)
    // ------------------------------------------------------------------

    #[test]
    fn image_node_round_trips_with_asset() {
        let mut ir = wp9_ir();
        let png = b"\x89PNG fake bytes";
        ir.assets = vec![Asset {
            id: "logo".to_string(),
            media_type: "image/png".to_string(),
            data_base64: b64::encode(png),
        }];
        ir.document.children = Some(vec![
            Node::image("logoBox", Some("logo".to_string())).unwrap(),
            Node::image("emptyBox", None).unwrap(),
        ]);
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(back, ir);
        assert_eq!(back.assets[0].decoded().as_deref(), Some(&png[..]));
    }

    #[test]
    fn image_asset_refs_must_resolve() {
        let mut ir = wp9_ir();
        ir.document.children = Some(vec![
            Node::image("logoBox", Some("missing".to_string())).unwrap(),
        ]);
        assert!(matches!(ir.validate(), Err(IrError::UnknownAssetRef(_, _))));
    }

    #[test]
    fn asset_registry_rules() {
        let mut ir = wp9_ir();
        ir.assets = vec![Asset {
            id: "a".to_string(),
            media_type: "text/plain".to_string(),
            data_base64: b64::encode(b"x"),
        }];
        assert!(matches!(
            ir.validate(),
            Err(IrError::InvalidAssetMediaType(_))
        ));

        let mut ir = wp9_ir();
        ir.assets = vec![Asset {
            id: "a".to_string(),
            media_type: "image/png".to_string(),
            data_base64: "!!!".to_string(),
        }];
        assert!(matches!(ir.validate(), Err(IrError::InvalidAssetData(_))));

        let mut ir = wp9_ir();
        ir.assets = vec![
            Asset {
                id: "a".to_string(),
                media_type: "image/png".to_string(),
                data_base64: b64::encode(b"x"),
            },
            Asset {
                id: "a".to_string(),
                media_type: "image/jpeg".to_string(),
                data_base64: b64::encode(b"y"),
            },
        ];
        assert!(matches!(ir.validate(), Err(IrError::DuplicateAssetId(_))));
    }

    #[test]
    fn asset_ref_outside_image_node_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::text("t", "x").unwrap();
        node.asset_id = Some("a".to_string());
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::AssetRefOutsideImage(_))
        ));
    }

    // ------------------------------------------------------------------
    // WP9 — tables (docs/FORMAT.md §Tables, invariant 18)
    // ------------------------------------------------------------------

    fn wp9_table(columns: usize, rows: Vec<Vec<TableCell>>) -> TableDef {
        TableDef {
            columns: vec![Mm::from_f64(30.0).unwrap(); columns],
            rows: rows.into_iter().map(|cells| TableRow { cells }).collect(),
        }
    }

    fn wp9_cell(children: Vec<Node>, col_span: Option<u32>, row_span: Option<u32>) -> TableCell {
        TableCell {
            children,
            col_span,
            row_span,
            style_hints: None,
        }
    }

    #[test]
    fn table_round_trips_and_validates_the_grid() {
        let mut ir = wp9_ir();
        let table = wp9_table(
            3,
            vec![
                vec![
                    wp9_cell(vec![Node::text("h1", "A").unwrap()], Some(2), None),
                    wp9_cell(vec![Node::text("h2", "B").unwrap()], None, None),
                ],
                vec![
                    wp9_cell(vec![Node::text("c1", "1").unwrap()], None, Some(2)),
                    wp9_cell(vec![Node::text("c2", "2").unwrap()], None, None),
                    wp9_cell(vec![Node::text("c3", "3").unwrap()], None, None),
                ],
                vec![
                    // Column 0 is occupied by the rowSpan above: auto-placement
                    // starts at column 1.
                    wp9_cell(vec![Node::text("d2", "x").unwrap()], None, None),
                    wp9_cell(vec![Node::text("d3", "y").unwrap()], None, None),
                ],
            ],
        );
        ir.document.children = Some(vec![Node::table("grid", table).unwrap()]);
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(back, ir);
    }

    #[test]
    fn table_grid_rejects_overflow_collision_and_bad_spans() {
        let overflow = wp9_table(
            2,
            vec![vec![
                wp9_cell(vec![], Some(3), None),
                wp9_cell(vec![], None, None),
            ]],
        );
        let mut ir = wp9_ir();
        ir.document.children = Some(vec![Node::table("grid", overflow).unwrap()]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::TableCellsExceedColumns(_, 1))
        ));

        // Two cells collide on the same grid region.
        let collision = wp9_table(
            2,
            vec![
                vec![
                    wp9_cell(vec![], None, Some(2)),
                    wp9_cell(vec![], None, None),
                ],
                vec![wp9_cell(vec![], None, None), wp9_cell(vec![], None, None)],
            ],
        );
        let mut ir = wp9_ir();
        ir.document.children = Some(vec![Node::table("grid", collision).unwrap()]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::TableCellsExceedColumns(_, _))
        ));

        let mut ir = wp9_ir();
        ir.document.children = Some(vec![
            Node::table(
                "grid",
                wp9_table(1, vec![vec![wp9_cell(vec![], Some(0), None)]]),
            )
            .unwrap(),
        ]);
        assert!(matches!(ir.validate(), Err(IrError::InvalidColSpan(_))));
    }

    #[test]
    fn table_node_requires_its_definition() {
        let mut ir = wp9_ir();
        let mut node = Node::table(
            "grid",
            wp9_table(1, vec![vec![wp9_cell(vec![], None, None)]]),
        )
        .unwrap();
        ir.document.children = Some(vec![node.clone()]);
        node.table = None;
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::TableNodeWithoutDef(_))
        ));
    }

    #[test]
    fn table_cell_ids_join_the_global_set_and_resolve() {
        let mut ir = wp9_ir();
        let table = wp9_table(
            2,
            vec![vec![
                wp9_cell(vec![Node::field("cellQty").unwrap()], None, None),
                wp9_cell(vec![Node::field("cellQty").unwrap()], None, None),
            ]],
        );
        ir.document.children = Some(vec![Node::table("grid", table).unwrap()]);
        assert!(matches!(ir.validate(), Err(IrError::DuplicateNodeId(_))));

        let table = wp9_table(
            2,
            vec![vec![
                wp9_cell(vec![Node::field("cellQty").unwrap()], None, None),
                wp9_cell(vec![Node::field("cellPrice").unwrap()], None, None),
            ]],
        );
        ir.document.children = Some(vec![Node::table("grid", table).unwrap()]);
        ir.bindings.push(Binding {
            node_id: NodeId::new("cellQty").unwrap(),
            field_path: "item.qty".to_string(),
            expr: None,
        });
        ir.validate().unwrap();
        assert!(ir.find_node_anywhere("cellPrice").is_some());
    }

    #[test]
    fn table_outside_table_node_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::text("t", "x").unwrap();
        node.table = Some(wp9_table(1, vec![vec![wp9_cell(vec![], None, None)]]));
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::TableOnNonTableNode(_))
        ));
    }

    #[test]
    fn positioned_table_cells_carry_frames() {
        let mut ir = positioned_ir();
        let table = wp9_table(
            1,
            vec![vec![wp9_cell(
                vec![
                    Node::text("cellText", "x")
                        .unwrap()
                        .framed(frame(0.0, 0.0, 10.0, 5.0)),
                ],
                None,
                None,
            )]],
        );
        ir.document.children = Some(vec![
            Node::table("grid", table)
                .unwrap()
                .framed(frame(0.0, 0.0, 30.0, 10.0)),
        ]);
        ir.validate().unwrap();
        // A frameless cell subtree fails the positioned invariant like any node.
        let table = wp9_table(
            1,
            vec![vec![wp9_cell(
                vec![Node::text("cellText2", "x").unwrap()],
                None,
                None,
            )]],
        );
        ir.document.children = Some(vec![
            Node::table("grid", table)
                .unwrap()
                .framed(frame(0.0, 0.0, 30.0, 10.0)),
        ]);
        assert!(matches!(ir.validate(), Err(IrError::MissingFrame(_))));
    }

    #[test]
    fn base64_and_hash_helpers() {
        assert_eq!(
            b64::encode(b"any carnal pleasure."),
            "YW55IGNhcm5hbCBwbGVhc3VyZS4="
        );
        assert_eq!(
            b64::decode("YW55IGNhcm5hbCBwbGVhc3VyZS4=").as_deref(),
            Some(b"any carnal pleasure.".as_ref())
        );
        assert!(b64::decode("aGVsbG8=").map(|v| v == b"hello") == Some(true));
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    // ------------------------------------------------------------------
    // WP10 — checkbox (docs/FORMAT.md §Checkbox, invariants 19-20)
    // ------------------------------------------------------------------

    #[test]
    fn checkbox_round_trips_and_binds_like_a_field() {
        let mut ir = wp9_ir();
        ir.fields.push(Field {
            path: "OrderLines.Paid".to_string(),
            kind: FieldType::Boolean,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        });
        ir.bindings.push(Binding {
            node_id: NodeId::new("paidBox").unwrap(),
            field_path: "OrderLines.Paid".to_string(),
            expr: None,
        });
        ir.document.children = Some(vec![Node::checkbox("paidBox").unwrap()]);
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(back, ir);
        assert_eq!(
            back.document.children.as_ref().unwrap()[0].kind,
            NodeKind::Checkbox
        );
        // Serialized shape: the def rides on `checkbox` (additive, invariants 19-20).
        let json = serde_json::to_value(&back).unwrap();
        assert_eq!(
            json["document"]["children"][0]["checkbox"],
            serde_json::json!({})
        );
    }

    #[test]
    fn checkbox_script_binding_validates() {
        let mut ir = wp9_ir();
        ir.bindings.push(Binding {
            node_id: NodeId::new("cb").unwrap(),
            field_path: String::new(),
            expr: Some(Expr {
                lang: "rhai".to_string(),
                source: "true".to_string(),
            }),
        });
        ir.document.children = Some(vec![Node::checkbox("cb").unwrap()]);
        ir.validate().unwrap();
    }

    #[test]
    fn checkbox_def_outside_a_checkbox_node_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::text("t", "x").unwrap();
        node.checkbox = Some(CheckboxDef::default());
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::CheckboxOnNonCheckboxNode(_))
        ));
    }

    #[test]
    fn checkbox_node_without_def_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::checkbox("cb").unwrap();
        node.checkbox = None;
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::CheckboxNodeWithoutDef(_))
        ));
    }

    #[test]
    fn checkbox_def_unknown_key_fails_the_read() {
        assert!(
            serde_json::from_value::<CheckboxDef>(serde_json::json!({ "checked": true })).is_err()
        );
        assert!(serde_json::from_value::<CheckboxDef>(serde_json::json!({})).is_ok());
    }

    #[test]
    fn binding_targets_stay_closed_outside_field_and_checkbox() {
        let mut ir = wp9_ir();
        ir.bindings.push(Binding {
            node_id: NodeId::new("t").unwrap(),
            field_path: "x".to_string(),
            expr: None,
        });
        ir.document.children = Some(vec![Node::text("t", "x").unwrap()]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::BindingTargetNotField(_))
        ));
    }

    // ------------------------------------------------------------------
    // WP10 — barcode (docs/FORMAT.md §Barcode, invariants 21-22)
    // ------------------------------------------------------------------

    #[test]
    fn barcode_round_trips_and_binds_like_a_field() {
        let mut ir = wp9_ir();
        ir.fields.push(Field {
            path: "Items.Code".to_string(),
            kind: FieldType::String,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        });
        ir.bindings.push(Binding {
            node_id: NodeId::new("codeBar").unwrap(),
            field_path: "Items.Code".to_string(),
            expr: None,
        });
        ir.document.children = Some(vec![
            Node::barcode("codeBar", BarcodeSymbology::Code128).unwrap(),
        ]);
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(back, ir);
        assert_eq!(
            back.document.children.as_ref().unwrap()[0].kind,
            NodeKind::Barcode
        );
        // Serialized shape: the closed symbology rides on `barcode`
        // (additive, invariants 21-22).
        let json = serde_json::to_value(&back).unwrap();
        assert_eq!(
            json["document"]["children"][0]["barcode"],
            serde_json::json!({ "symbology": "code128" })
        );
        // Every closed symbology reads back; an out-of-set value fails the
        // read (the set never widens silently — docs/FORMAT.md §Barcode).
        for symbology in ["code128", "code39", "ean13", "qr"] {
            assert!(
                serde_json::from_value::<BarcodeDef>(serde_json::json!({
                    "symbology": symbology
                }))
                .is_ok()
            );
        }
        assert!(
            serde_json::from_value::<BarcodeDef>(serde_json::json!({
                "symbology": "upca"
            }))
            .is_err()
        );
        assert!(serde_json::from_value::<BarcodeDef>(serde_json::json!({})).is_err());
    }

    #[test]
    fn barcode_script_binding_validates() {
        let mut ir = wp9_ir();
        ir.bindings.push(Binding {
            node_id: NodeId::new("codeBar").unwrap(),
            field_path: String::new(),
            expr: Some(Expr {
                lang: "rhai".to_string(),
                source: r#""400638133393""#.to_string(),
            }),
        });
        ir.document.children = Some(vec![
            Node::barcode("codeBar", BarcodeSymbology::Ean13).unwrap(),
        ]);
        ir.validate().unwrap();
    }

    #[test]
    fn barcode_def_outside_a_barcode_node_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::text("t", "x").unwrap();
        node.barcode = Some(BarcodeDef::default());
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::BarcodeOnNonBarcodeNode(_))
        ));
    }

    #[test]
    fn barcode_node_without_def_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::barcode("codeBar", BarcodeSymbology::Qr).unwrap();
        node.barcode = None;
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::BarcodeNodeWithoutDef(_))
        ));
    }

    // ------------------------------------------------------------------
    // WP10 — crosstab (docs/FORMAT.md §Crosstab, invariants 23-24)
    // ------------------------------------------------------------------

    fn crosstab_def() -> CrosstabDef {
        CrosstabDef {
            row_key_path: "Sales.Region".to_string(),
            col_key_path: "Sales.Quarter".to_string(),
            measure_path: "Sales.Amount".to_string(),
            agg: TotalKind::Sum,
            totals: Some(CrosstabTotals {
                per_row: true,
                per_column: true,
            }),
            grid: false,
            suppress_empty_rows: false,
            suppress_empty_columns: false,
            row_keys: Vec::new(),
            col_keys: Vec::new(),
        }
    }

    #[test]
    fn crosstab_round_trips_with_the_closed_def() {
        let mut ir = wp9_ir();
        ir.fields.push(Field {
            path: "Sales.Amount".to_string(),
            kind: FieldType::Number,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        });
        ir.document.children.get_or_insert_with(Vec::new).push(
            Node::crosstab(
                "pivot",
                "Sales.Region",
                "Sales.Quarter",
                "Sales.Amount",
                TotalKind::Sum,
            )
            .unwrap(),
        );
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(back, ir);
        let children = back.document.children.as_ref().unwrap();
        assert_eq!(children[children.len() - 1].kind, NodeKind::Crosstab);
        // Serialized shape: the closed def rides on `crosstab` (additive,
        // invariants 23-24); the aggregation speaks the TotalKind strings.
        let json = serde_json::to_value(&back).unwrap();
        assert_eq!(
            json["document"]["children"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()["crosstab"],
            serde_json::json!({
                "rowKeyPath": "Sales.Region",
                "colKeyPath": "Sales.Quarter",
                "measurePath": "Sales.Amount",
                "agg": "sum",
                "grid": false,
                "suppressEmptyRows": false,
                "suppressEmptyColumns": false
            })
        );
        // The import-only knobs (WP10 D3) read back with their defaults and
        // survive a round-trip when set: grid draws the pinned cell border,
        // the suppressions drop all-empty rows/columns after finalize.
        let def: CrosstabDef = serde_json::from_value(serde_json::json!({
            "rowKeyPath": "r", "colKeyPath": "c", "measurePath": "m", "agg": "sum",
            "grid": true, "suppressEmptyRows": true, "suppressEmptyColumns": true
        }))
        .unwrap();
        assert!(def.grid);
        assert!(def.suppress_empty_rows);
        assert!(def.suppress_empty_columns);
        // Every closed aggregation reads back; a running kind is not a cell
        // aggregation (it never finalizes — the read is fine, validate
        // rejects the shape).
        for agg in [
            "sum",
            "count",
            "countDistinct",
            "avg",
            "min",
            "max",
            "stDev",
            "stDevP",
            "var",
            "varP",
        ] {
            let def: CrosstabDef = serde_json::from_value(serde_json::json!({
                "rowKeyPath": "r", "colKeyPath": "c", "measurePath": "m", "agg": agg
            }))
            .unwrap();
            assert_eq!(def.agg.as_str(), agg);
        }
        let def: CrosstabDef = serde_json::from_value(serde_json::json!({
            "rowKeyPath": "r", "colKeyPath": "c", "agg": "count"
        }))
        .unwrap();
        // A row-counting aggregation needs no measure path (the cells count
        // rows); an unknown key fails the read (deny_unknown_fields).
        assert!(def.measure_path.is_empty());
        assert!(
            serde_json::from_value::<CrosstabDef>(serde_json::json!({
                "rowKeyPath": "r", "colKeyPath": "c", "measurePath": "m", "agg": "sum",
                "unknown": true
            }))
            .is_err()
        );
    }

    #[test]
    fn crosstab_def_outside_a_crosstab_node_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::text("t", "x").unwrap();
        node.crosstab = Some(crosstab_def());
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::CrosstabOnNonCrosstabNode(_))
        ));
    }

    #[test]
    fn crosstab_node_without_def_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::crosstab(
            "pivot",
            "Sales.Region",
            "Sales.Quarter",
            "Sales.Amount",
            TotalKind::Sum,
        )
        .unwrap();
        node.crosstab = None;
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::CrosstabNodeWithoutDef(_))
        ));
    }

    #[test]
    fn crosstab_empty_keys_and_invalid_aggs_are_rejected() {
        let mut ir = wp9_ir();
        let mut empty_row =
            Node::crosstab("pivot", "", "Sales.Quarter", "Sales.Amount", TotalKind::Sum).unwrap();
        empty_row.crosstab = Some(crosstab_def());
        empty_row.crosstab.as_mut().expect("def").row_key_path = String::new();
        ir.document.children = Some(vec![empty_row]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::CrosstabEmptyRowKey(_))
        ));

        let mut ir = wp9_ir();
        let mut empty_col =
            Node::crosstab("pivot", "Sales.Region", "", "Sales.Amount", TotalKind::Sum).unwrap();
        empty_col.crosstab = Some(crosstab_def());
        empty_col.crosstab.as_mut().expect("def").col_key_path = String::new();
        ir.document.children = Some(vec![empty_col]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::CrosstabEmptyColKey(_))
        ));

        // A value aggregation without a measure path has nothing to
        // aggregate: rejected.
        let mut ir = wp9_ir();
        let mut no_measure =
            Node::crosstab("pivot", "Sales.Region", "Sales.Quarter", "", TotalKind::Sum).unwrap();
        no_measure.crosstab = Some(crosstab_def());
        no_measure.crosstab.as_mut().expect("def").measure_path = String::new();
        ir.document.children = Some(vec![no_measure]);
        assert!(matches!(ir.validate(), Err(IrError::CrosstabInvalidAgg(_))));

        // Running/row-number kinds never finalize a cell: rejected.
        for kind in [TotalKind::RunningValue, TotalKind::RowNumber] {
            let mut ir = wp9_ir();
            let mut node = Node::crosstab(
                "pivot",
                "Sales.Region",
                "Sales.Quarter",
                "Sales.Amount",
                kind.clone(),
            )
            .unwrap();
            node.crosstab = Some(crosstab_def());
            node.crosstab.as_mut().expect("def").agg = kind;
            ir.document.children = Some(vec![node]);
            assert!(matches!(ir.validate(), Err(IrError::CrosstabInvalidAgg(_))));
        }

        // The row-counting kinds may carry an empty measure path (validate
        // accepts them — the cells count rows).
        let mut ir = wp9_ir();
        let count = Node::crosstab(
            "pivot",
            "Sales.Region",
            "Sales.Quarter",
            "",
            TotalKind::Count,
        )
        .unwrap();
        ir.document.children = Some(vec![count]);
        ir.validate().unwrap();
    }
    // ------------------------------------------------------------------
    // WP10 — chart (docs/FORMAT.md §Chart, invariants 25-26)
    // ------------------------------------------------------------------

    fn chart_def() -> ChartDef {
        ChartDef {
            kind: ChartKind::Bar,
            category_path: "Sales.Region".to_string(),
            series: vec![ChartSeries {
                path: "Sales.Amount".to_string(),
                agg: TotalKind::Sum,
            }],
            empty: false,
        }
    }

    #[test]
    fn chart_round_trips_with_the_closed_def() {
        let mut ir = wp9_ir();
        ir.fields.push(Field {
            path: "Sales.Amount".to_string(),
            kind: FieldType::Number,
            label: None,
            format: None,
            prompt: None,
            default: None,
            multi: None,
        });
        ir.document.children.get_or_insert_with(Vec::new).push(
            Node::chart(
                "revenue",
                ChartKind::Bar,
                "Sales.Region",
                vec![ChartSeries {
                    path: "Sales.Amount".to_string(),
                    agg: TotalKind::Sum,
                }],
            )
            .unwrap(),
        );
        ir.validate().unwrap();
        let back: ProjectIr = serde_json::from_value(serde_json::to_value(&ir).unwrap()).unwrap();
        assert_eq!(back, ir);
        let children = back.document.children.as_ref().unwrap();
        assert_eq!(children[children.len() - 1].kind, NodeKind::Chart);
        // Serialized shape: the closed def rides on `chart` (additive,
        // invariants 25-26); the kind speaks the closed set strings.
        let json = serde_json::to_value(&back).unwrap();
        assert_eq!(
            json["document"]["children"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()["chart"],
            serde_json::json!({
                "kind": "bar",
                "categoryPath": "Sales.Region",
                "series": [{ "path": "Sales.Amount", "agg": "sum" }]
            })
        );
        // Every closed kind reads back; an unknown key fails the read
        // (deny_unknown_fields).
        for kind in ["bar", "line", "pie"] {
            let def: ChartDef = serde_json::from_value(serde_json::json!({
                "kind": kind, "categoryPath": "c",
                "series": [{ "path": "v", "agg": "sum" }]
            }))
            .unwrap();
            assert_eq!(def.kind.as_str(), kind);
        }
        assert!(
            serde_json::from_value::<ChartDef>(serde_json::json!({
                "kind": "radar", "categoryPath": "c",
                "series": [{ "path": "v", "agg": "sum" }]
            }))
            .is_err()
        );
    }

    #[test]
    fn chart_def_outside_a_chart_node_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::text("t", "x").unwrap();
        node.chart = Some(chart_def());
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::ChartOnNonChartNode(_))
        ));
    }

    #[test]
    fn chart_node_without_def_is_rejected() {
        let mut ir = wp9_ir();
        let mut node = Node::chart(
            "revenue",
            ChartKind::Bar,
            "Sales.Region",
            vec![ChartSeries {
                path: "Sales.Amount".to_string(),
                agg: TotalKind::Sum,
            }],
        )
        .unwrap();
        node.chart = None;
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::ChartNodeWithoutDef(_))
        ));
    }

    #[test]
    fn chart_empty_def_is_the_explicit_empty_chart() {
        // D018 / CE6: `empty: true` with no shape validates and serializes the
        // marker; a def that claims empty while carrying a shape is rejected.
        let mut ir = wp9_ir();
        let mut node = Node::chart("revenue", ChartKind::Bar, "", vec![]).unwrap();
        node.chart = Some(ChartDef {
            kind: ChartKind::Bar,
            category_path: String::new(),
            series: Vec::new(),
            empty: true,
        });
        ir.document.children = Some(vec![node]);
        ir.validate().unwrap();
        let json = serde_json::to_value(&ir).unwrap();
        assert_eq!(
            json["document"]["children"].as_array().unwrap()[0]["chart"],
            serde_json::json!({ "kind": "bar", "categoryPath": "", "series": [], "empty": true })
        );

        // `empty` with a shape is a producer lie.
        let mut ir = wp9_ir();
        let mut node = Node::chart(
            "revenue",
            ChartKind::Bar,
            "Sales.Region",
            vec![ChartSeries {
                path: "Sales.Amount".to_string(),
                agg: TotalKind::Sum,
            }],
        )
        .unwrap();
        node.chart.as_mut().expect("def").empty = true;
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::ChartEmptyWithShape(_))
        ));
    }

    #[test]
    fn chart_empty_paths_series_and_running_aggs_are_rejected() {
        // An empty category path has nothing to bucket by.
        let mut ir = wp9_ir();
        let mut node = Node::chart("revenue", ChartKind::Bar, "", vec![]).unwrap();
        node.chart = Some(chart_def());
        node.chart.as_mut().expect("def").category_path = String::new();
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::ChartEmptyCategoryPath(_))
        ));

        // A chart without series has nothing to draw.
        let mut ir = wp9_ir();
        let mut node = Node::chart("revenue", ChartKind::Bar, "Sales.Region", vec![]).unwrap();
        node.chart = Some(chart_def());
        node.chart.as_mut().expect("def").series = Vec::new();
        ir.document.children = Some(vec![node]);
        assert!(matches!(ir.validate(), Err(IrError::ChartWithoutSeries(_))));

        // A series without a value path has nothing to aggregate.
        let mut ir = wp9_ir();
        let mut node = Node::chart("revenue", ChartKind::Bar, "Sales.Region", vec![]).unwrap();
        node.chart = Some(chart_def());
        node.chart.as_mut().expect("def").series[0].path = String::new();
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::ChartEmptySeriesPath(_))
        ));

        // Running/row-number kinds never finalize a point: rejected.
        for kind in [TotalKind::RunningValue, TotalKind::RowNumber] {
            let mut ir = wp9_ir();
            let mut node = Node::chart(
                "revenue",
                ChartKind::Bar,
                "Sales.Region",
                vec![ChartSeries {
                    path: "Sales.Amount".to_string(),
                    agg: kind.clone(),
                }],
            )
            .unwrap();
            node.chart = Some(chart_def());
            node.chart.as_mut().expect("def").series[0].agg = kind;
            ir.document.children = Some(vec![node]);
            assert!(matches!(ir.validate(), Err(IrError::ChartInvalidAgg(_))));
        }
    }

    #[test]
    fn chart_pie_requires_exactly_one_series() {
        // One ring = one series: the valid pie passes.
        let mut ir = wp9_ir();
        let mut node = Node::chart(
            "share",
            ChartKind::Pie,
            "Sales.Region",
            vec![ChartSeries {
                path: "Sales.Amount".to_string(),
                agg: TotalKind::Sum,
            }],
        )
        .unwrap();
        node.chart = Some(chart_def());
        node.chart.as_mut().expect("def").kind = ChartKind::Pie;
        node.chart.as_mut().expect("def").series.truncate(1);
        ir.document.children = Some(vec![node]);
        ir.validate().expect("a one-series pie validates");

        // A second series would be dropped by the renderer: rejected instead.
        let mut ir = wp9_ir();
        let mut node = Node::chart(
            "share",
            ChartKind::Pie,
            "Sales.Region",
            vec![ChartSeries {
                path: "Sales.Amount".to_string(),
                agg: TotalKind::Sum,
            }],
        )
        .unwrap();
        node.chart = Some(chart_def());
        node.chart.as_mut().expect("def").kind = ChartKind::Pie;
        node.chart.as_mut().expect("def").series.push(ChartSeries {
            path: "Sales.Amount".to_string(),
            agg: TotalKind::Sum,
        });
        ir.document.children = Some(vec![node]);
        assert!(matches!(
            ir.validate(),
            Err(IrError::ChartPieMultipleSeries(_))
        ));
    }

    #[test]
    fn field_format_for_requires_exact_case_and_supports_first_segment_fallback() {
        let mut field = Field::new("Customer.Total", FieldType::Number);
        field.format = Some(FieldFormat::new(FormatKind::Number, "#,##0.00"));
        let fields = vec![field.clone()];
        assert_eq!(
            field_format_for(&fields, "Customer.Total").map(|f| f.pattern.as_str()),
            Some("#,##0.00")
        );
        assert_eq!(
            field_format_for(&fields, "item.Customer.Total").map(|f| f.pattern.as_str()),
            Some("#,##0.00"),
            "the first-segment fallback matches the catalog path exactly"
        );
        assert!(
            field_format_for(&fields, "customer.total").is_none(),
            "a case-mismatched binding path resolves no format"
        );
        assert!(
            field_format_for(&fields, "item.customer.total").is_none(),
            "the first-segment fallback is exact too"
        );

        let mut exact = Field::new("customer.total", FieldType::Number);
        exact.format = Some(FieldFormat::new(FormatKind::Number, "0"));
        let fields = vec![field, exact];
        assert_eq!(
            field_format_for(&fields, "customer.total").map(|f| f.pattern.as_str()),
            Some("0"),
            "an exact path match wins"
        );
    }
}
