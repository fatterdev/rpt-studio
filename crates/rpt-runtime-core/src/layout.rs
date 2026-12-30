//! `.rpts` document evaluated against data → laid-out PDF pages (v2).
//!
//! Mirrors `render.rs` (HTML): same evaluation semantics (loop-alias-first
//! resolution, JS truthiness, structured diagnostics — [docs/FORMAT.md]
//! (../../docs/FORMAT.md)), but the output is a flow layout in points instead of
//! HTML. The block model follows the CSS conventions the HTML pipeline relies on
//! (browser defaults: `<p>` margin 1em, adjacent-margin collapsing, inline
//! `field` spans, `@page` margin boxes) so v2 PDF output matches the Paged.js
//! preview as closely as a base-14 engine can.

use crate::afm::{self, Face};
use crate::eval::{Scope, compare, js_truthy, resolve_path};
use crate::pdf::{self, Dash, Op, PT_PER_MM, PageContent, Rgb};
use crate::render::{
    Diagnostic, RenderError, checkbox_bool, codes, format_or_raw, substitute_page_tokens,
    value_to_string,
};
use rpt_core::{
    BorderLineStyle, BorderSide, ConditionOperator, HAlign, NodeStyle, PageSize, PresetSize,
    ProjectIr, TextTransform, VAlign,
};
use rpt_export_core::resolve::{ResolvedNode, known_condition, node_id, node_visibility};
use serde_json::Value;

/// Default body font: 12pt Times — what a browser's default (16px serif) maps
/// to in points, so unstyled documents match the HTML preview.
const DEFAULT_FONT_SIZE: f64 = 12.0;
const DEFAULT_LINE_HEIGHT: f64 = 1.2;
/// `<p>` user-agent default margin: 1em top and bottom.
const PARAGRAPH_MARGIN_EM: f64 = 1.0;
/// `@page` margin boxes (page_setup_css): 9pt, #444.
pub(crate) const MARGIN_BOX_SIZE: f64 = 9.0;
pub(crate) const MARGIN_BOX_COLOR: Rgb = Rgb(68, 68, 68);

/// Minimum width/height guard (degenerate page setups must not loop).
const MIN: f64 = 1.0;

/// The checkbox control size (D014 / WP10, docs/FORMAT.md §Checkbox): a fixed
/// 9 pt square (a browser input's intrinsic ~13 px @96dpi) — the checkbox is
/// a control, not text; positioned placement centers it in the frame box.
const CHECKBOX_SIDE_PT: f64 = 9.0;
/// Checkbox stroke width (border + 2-segment check path).
const CHECKBOX_STROKE_PT: f64 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Serif,
    Sans,
    Mono,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transform {
    None,
    Upper,
    Lower,
    Capitalize,
}

#[derive(Debug, Clone, Copy, Default)]
struct Edges {
    top: f64,
    right: f64,
    bottom: f64,
    left: f64,
}

#[derive(Debug, Clone, Copy)]
struct Border {
    width: f64,
    color: Rgb,
    dash: Option<Dash>,
}

#[derive(Debug, Clone)]
pub(crate) struct Style {
    family: Family,
    bold: bool,
    italic: bool,
    size: f64,
    line_height: f64,
    /// Exact line pitch in pt (PR2 paragraph `lineSpacing.exact`); overrides
    /// the ratio × font-size line height when set.
    line_height_abs: Option<f64>,
    color: Rgb,
    align: Align,
    /// Vertical alignment inside the box (positioned leaves; flow boxes are
    /// auto-height, so it is meaningless there).
    v_align: VAlign,
    underline: bool,
    strike: bool,
    letter_spacing: f64,
    transform: Transform,
    bg: Option<Rgb>,
    border_top: Option<Border>,
    border_bottom: Option<Border>,
    padding: Edges,
    margin: Edges,
    width: Option<f64>,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            family: Family::Serif,
            bold: false,
            italic: false,
            size: DEFAULT_FONT_SIZE,
            line_height: DEFAULT_LINE_HEIGHT,
            line_height_abs: None,
            color: Rgb(0, 0, 0),
            align: Align::Left,
            v_align: VAlign::Top,
            underline: false,
            strike: false,
            letter_spacing: 0.0,
            transform: Transform::None,
            bg: None,
            border_top: None,
            border_bottom: None,
            padding: Edges::default(),
            margin: Edges::default(),
            width: None,
        }
    }
}

impl Style {
    fn face(&self) -> Face {
        match (self.family, self.bold, self.italic) {
            (Family::Sans, false, false) => Face::Helvetica,
            (Family::Sans, true, false) => Face::HelveticaBold,
            (Family::Sans, false, true) => Face::HelveticaOblique,
            (Family::Sans, true, true) => Face::HelveticaBoldOblique,
            (Family::Serif, false, false) => Face::TimesRoman,
            (Family::Serif, true, false) => Face::TimesBold,
            (Family::Serif, false, true) => Face::TimesItalic,
            (Family::Serif, true, true) => Face::TimesBoldItalic,
            (Family::Mono, false, false) => Face::Courier,
            (Family::Mono, true, false) => Face::CourierBold,
            (Family::Mono, false, true) => Face::CourierOblique,
            (Family::Mono, true, true) => Face::CourierBoldOblique,
        }
    }

    fn ascent(&self) -> f64 {
        self.face().ascent() * self.size
    }

    fn descent(&self) -> f64 {
        self.face().descent() * self.size
    }

    fn line_h(&self) -> f64 {
        self.line_height_abs.unwrap_or(self.line_height * self.size)
    }

    fn half_leading(&self) -> f64 {
        (self.line_h() - (self.ascent() + self.descent())) / 2.0
    }

    /// CSS margin collapsing stops at padding/borders (backgrounds do not).
    fn stops_top(&self) -> bool {
        self.padding.top > 0.0 || self.border_top.is_some()
    }

    fn stops_bottom(&self) -> bool {
        self.padding.bottom > 0.0 || self.border_bottom.is_some()
    }
}

// ---------------------------------------------------------------------------
// NodeStyle → paint style (WP6; mirrors rpt_export_core::css declarations)
// ---------------------------------------------------------------------------

fn parse_style(style: Option<&NodeStyle>, base: &Style) -> Style {
    let mut s = base.clone();
    let Some(st) = style else {
        return s;
    };
    if let Some(f) = st.font_family.as_deref().and_then(parse_family) {
        s.family = f;
    }
    if let Some(bold) = st.bold {
        s.bold = bold;
    }
    if st.italic == Some(true) {
        s.italic = true;
    }
    if let Some(size) = st.font_size {
        // `fontSize` is pt (docs/FORMAT.md §styleHints).
        s.size = size.max(0.1);
    }
    if let Some(ratio) = st.line_height {
        s.line_height = ratio;
    }
    if let Some(align) = st.h_align {
        s.align = match align {
            HAlign::Left => Align::Left,
            HAlign::Center => Align::Center,
            HAlign::Right => Align::Right,
            // justify renders as left (v2 limitation, docs/RUNTIME.md).
            HAlign::Justify => Align::Left,
        };
    }
    if let Some(v_align) = st.v_align {
        s.v_align = v_align;
    }
    if st.underline == Some(true) {
        s.underline = true;
    }
    if st.strike == Some(true) {
        s.strike = true;
    }
    if let Some(transform) = st.text_transform {
        s.transform = match transform {
            TextTransform::Uppercase => Transform::Upper,
            TextTransform::Lowercase => Transform::Lower,
            TextTransform::Capitalize => Transform::Capitalize,
        };
    }
    if let Some(c) = st.color.as_deref().and_then(parse_color) {
        s.color = c;
    }
    if let Some(background) = &st.background {
        s.bg = parse_color(background);
    }
    if let Some(spacing) = st.letter_spacing {
        // `letterSpacing` is mm.
        s.letter_spacing = spacing * PT_PER_MM;
    }
    if let Some(padding) = &st.padding {
        s.padding = Edges {
            top: padding.top.unwrap_or(0.0) * PT_PER_MM,
            right: padding.right.unwrap_or(0.0) * PT_PER_MM,
            bottom: padding.bottom.unwrap_or(0.0) * PT_PER_MM,
            left: padding.left.unwrap_or(0.0) * PT_PER_MM,
        };
    }
    if let Some(side) = &st.border_top {
        s.border_top = border_from_side(side, s.color);
    }
    if let Some(side) = &st.border_bottom {
        s.border_bottom = border_from_side(side, s.color);
    }
    // breakBefore/breakAfter/keepWithNext steer the Paged.js chunker (D013);
    // the flow PDF engine lays out continuously — unchanged from the map era.
    s
}

/// Typed border side → paint data. Absent width = the old shorthand default
/// (2.25pt ≈ CSS `medium`); absent color = the text color; `double` degrades
/// to solid (v2 limitation, docs/RUNTIME.md).
fn border_from_side(side: &BorderSide, fallback: Rgb) -> Option<Border> {
    let width = side.width.unwrap_or(2.25);
    let color = side
        .color
        .as_deref()
        .and_then(parse_color)
        .unwrap_or(fallback);
    let dash = match side.style {
        Some(BorderLineStyle::Dashed) => Some(Dash(3.0 * width, width)),
        Some(BorderLineStyle::Dotted) => Some(Dash(width, width)),
        _ => None,
    };
    Some(Border { width, color, dash })
}

fn parse_family(value: &str) -> Option<Family> {
    // First resolvable keyword in a comma list wins.
    for part in value.split(',') {
        let p = part
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_ascii_lowercase();
        if p.contains("sans")
            || p.contains("arial")
            || p.contains("verdana")
            || p.contains("helvetica")
            || p == "system-ui"
            || p == "ui-sans-serif"
        {
            return Some(Family::Sans);
        }
        if p.contains("mono") || p.contains("courier") {
            return Some(Family::Mono);
        }
        if p.contains("serif") || p.contains("times") || p.contains("georgia") {
            return Some(Family::Serif);
        }
    }
    None
}

pub(crate) fn parse_color(s: &str) -> Option<Rgb> {
    let s = s.trim().to_ascii_lowercase();
    if s == "transparent" || s.is_empty() {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        return match hex.len() {
            3 => Some(Rgb(
                u8::from_str_radix(&hex[0..1].repeat(2), 16).ok()?,
                u8::from_str_radix(&hex[1..2].repeat(2), 16).ok()?,
                u8::from_str_radix(&hex[2..3].repeat(2), 16).ok()?,
            )),
            6 => Some(Rgb(
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
            )),
            12 => Some(Rgb(
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
                u8::from_str_radix(&hex[8..10], 16).ok()?,
            )),
            _ => None,
        };
    }
    if let Some(inner) = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))
        .and_then(|i| i.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split([',', ' ']).filter(|p| !p.is_empty()).collect();
        let vals: Vec<f64> = parts
            .iter()
            .map(|p| {
                if let Some(pct) = p.strip_suffix('%') {
                    pct.trim().parse::<f64>().map(|v| v * 2.55)
                } else {
                    p.parse::<f64>()
                }
            })
            .collect::<Result<_, _>>()
            .ok()?;
        if vals.len() >= 3 {
            let alpha = vals.get(3).copied().unwrap_or(1.0);
            // Alpha composites over white (the page background).
            let mix = |c: f64| (c * alpha + 255.0 * (1.0 - alpha)).round() as u8;
            return Some(Rgb(mix(vals[0]), mix(vals[1]), mix(vals[2])));
        }
        return None;
    }
    named_color(&s)
}

fn named_color(s: &str) -> Option<Rgb> {
    Some(match s {
        "black" => Rgb(0, 0, 0),
        "white" => Rgb(255, 255, 255),
        "red" => Rgb(255, 0, 0),
        "green" => Rgb(0, 128, 0),
        "blue" => Rgb(0, 0, 255),
        "yellow" => Rgb(255, 255, 0),
        "orange" => Rgb(255, 165, 0),
        "purple" => Rgb(128, 0, 128),
        "gray" | "grey" => Rgb(128, 128, 128),
        "silver" => Rgb(192, 192, 192),
        "maroon" => Rgb(128, 0, 0),
        "navy" => Rgb(0, 0, 128),
        "olive" => Rgb(128, 128, 0),
        "teal" => Rgb(0, 128, 128),
        "aqua" | "cyan" => Rgb(0, 255, 255),
        "fuchsia" | "magenta" => Rgb(255, 0, 255),
        "lime" => Rgb(0, 255, 0),
        "lightgray" | "lightgrey" => Rgb(211, 211, 211),
        "darkgray" | "darkgrey" => Rgb(169, 169, 169),
        "whitesmoke" => Rgb(245, 245, 245),
        "gainsboro" => Rgb(220, 220, 220),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Word {
    bytes: Vec<u8>,
    style: Style,
    width: f64,
    /// The line-break marker run (`"\n"`, docs/FORMAT.md §Runs): the line
    /// flushes here; nothing draws for this word.
    hard_break: bool,
}

impl Word {
    fn plain(bytes: Vec<u8>, style: Style, width: f64) -> Self {
        Self {
            bytes,
            style,
            width,
            hard_break: false,
        }
    }
}

/// The paragraph metrics a run list carries (PR2, docs/FORMAT.md §Runs):
/// line spacing (a multiple or an exact pitch) and the mm indents converted
/// to pt. The first run after a `"\n"` marker owns the next paragraph's
/// metrics; a paragraph without attributes keeps the node's style.
#[derive(Debug, Clone, Copy, Default)]
struct ParagraphMetrics {
    line_height: Option<f64>,
    line_height_abs: Option<f64>,
    indent_left: f64,
    indent_right: f64,
    indent_first: f64,
}

impl ParagraphMetrics {
    fn is_default(&self) -> bool {
        self.line_height.is_none()
            && self.line_height_abs.is_none()
            && self.indent_left == 0.0
            && self.indent_right == 0.0
            && self.indent_first == 0.0
    }

    fn from_style(style: Option<&rpt_core::ParagraphStyle>) -> Self {
        let mut metrics = Self::default();
        let Some(style) = style else {
            return metrics;
        };
        if let Some(spacing) = &style.line_spacing {
            if let Some(multiple) = spacing.multiple {
                metrics.line_height = Some(multiple);
            } else if let Some(exact) = &spacing.exact {
                metrics.line_height_abs = Some(exact.as_f64() * PT_PER_MM);
            }
        }
        if let Some(indent) = &style.indent {
            metrics.indent_left = indent
                .left
                .as_ref()
                .map(|mm| mm.as_f64() * PT_PER_MM)
                .unwrap_or(0.0);
            metrics.indent_right = indent
                .right
                .as_ref()
                .map(|mm| mm.as_f64() * PT_PER_MM)
                .unwrap_or(0.0);
            metrics.indent_first = indent
                .first_line
                .as_ref()
                .map(|mm| mm.as_f64() * PT_PER_MM)
                .unwrap_or(0.0);
        }
        metrics
    }
}

/// One laid-out paragraph: its words plus the paragraph metrics. A plain text
/// leaf is one paragraph with default metrics; a runs list splits at the
/// `"\n"` markers.
#[derive(Debug, Clone)]
struct ParagraphWords {
    words: Vec<Word>,
    metrics: ParagraphMetrics,
}

/// One open box (container frame or paragraph). Boxes fragment across pages:
/// backgrounds/borders are sliced like CSS `box-decoration-break: slice`.
#[derive(Clone)]
struct FrameState {
    bg: Option<Rgb>,
    border_top: Option<Border>,
    border_bottom: Option<Border>,
    box_x: f64,
    box_w: f64,
    stops_top: bool,
    stops_bottom: bool,
    pad_top: f64,
    pad_bottom: f64,
    margin_top: f64,
    margin_bottom: f64,
    parent_x0: f64,
    parent_x1: f64,
    first_fragment: bool,
    frag_page: usize,
    /// Top of the current fragment's box; `None` until content is placed
    /// (boxes that collapse through start at their first content).
    frag_top: Option<f64>,
}

pub(crate) struct Layouter<'a> {
    ir: &'a ProjectIr,
    data: &'a Value,
    scopes: Vec<Scope<'a>>,
    /// Expression engine (D014 / WP5): `bindings[].expr` scripts evaluate on
    /// the same sandbox the HTML pipeline uses.
    exprs: crate::exprs::ExprsEngine,
    /// The totals engine for script `total("id")` calls (same resolution rules
    /// as the HTML pipeline).
    totals: crate::totals::TotalEngine<'a>,
    /// The row list + index of the innermost repeat (expr print state).
    rows: Option<&'a [Value]>,
    row_index: Option<usize>,
    /// Binding paths the data model declares required (D019).
    required: &'a std::collections::HashSet<String>,
    diagnostics: Vec<Diagnostic>,
    pages: Vec<PageContent>,
    /// Section start pages in document order (D020 / WP41).
    bookmarks: Vec<(String, usize)>,
    page_w: f64,
    page_h: f64,
    m_top: f64,
    m_bottom: f64,
    cursor: f64,
    x0: f64,
    x1: f64,
    /// Unconsumed collapsing margin run (CSS adjacent-margin collapse).
    pending: f64,
    frames: Vec<FrameState>,
    /// Lines placed so far — detects content-less boxes.
    placed: usize,
    unsupported_count: usize,
    unsupported_node: Option<String>,
}

impl<'a> Layouter<'a> {
    pub(crate) fn new(
        ir: &'a ProjectIr,
        data: &'a Value,
        variables: &[rpt_core::v2::VariableDef],
        required: &'a std::collections::HashSet<String>,
    ) -> Self {
        let (page_w, page_h) = match &ir.page_setup.size {
            PageSize::Preset(preset) => match preset {
                PresetSize::A4 => (210.0, 297.0),
                PresetSize::A5 => (148.0, 210.0),
                PresetSize::Letter => (215.9, 279.4),
                PresetSize::Legal => (215.9, 355.6),
            },
            PageSize::Custom(custom) => (custom.width.as_f64(), custom.height.as_f64()),
        };
        let m = &ir.page_setup.margins;
        let mut exprs = crate::exprs::ExprsEngine::new(data);
        exprs.with_variables(variables.to_vec());
        let mut l = Layouter {
            ir,
            data,
            scopes: Vec::new(),
            exprs,
            totals: crate::totals::TotalEngine::build(ir, data),
            rows: None,
            row_index: None,
            required,
            diagnostics: Vec::new(),
            pages: Vec::new(),
            bookmarks: Vec::new(),
            page_w: (page_w * PT_PER_MM).max(2.0 * MIN),
            page_h: (page_h * PT_PER_MM).max(2.0 * MIN),
            m_top: m.top.as_f64() * PT_PER_MM,
            m_bottom: m.bottom.as_f64() * PT_PER_MM,
            cursor: 0.0,
            x0: 0.0,
            x1: 0.0,
            pending: 0.0,
            frames: Vec::new(),
            placed: 0,
            unsupported_count: 0,
            unsupported_node: None,
        };
        l.x0 = m.left.as_f64() * PT_PER_MM;
        l.x1 = (l.page_w - m.right.as_f64() * PT_PER_MM).max(l.x0 + MIN);
        l.cursor = l.m_top;
        l.pages.push(PageContent::default());
        l
    }

    fn content_bottom(&self) -> f64 {
        (self.page_h - self.m_bottom).max(self.m_top + MIN)
    }

    fn page(&mut self) -> &mut PageContent {
        self.pages.last_mut().expect("page exists")
    }

    fn error(&mut self, id: &str, code: &str, message: String) {
        self.diagnostics
            .push(Diagnostic::error(code, message).at_node(id));
    }

    fn warn(&mut self, id: &str, code: &str, message: String) {
        self.diagnostics
            .push(Diagnostic::warning(code, message).at_node(id));
    }

    fn resolve(&self, path: &str) -> Option<&'a Value> {
        resolve_path(path, &self.scopes, self.data)
    }

    /// Runs with the inline dynamic runs resolved (PR2, docs/FORMAT.md §Runs):
    /// the same field/expr binding rules a field node uses in this layouter.
    fn resolved_runs(
        &mut self,
        node_id: &str,
        runs: &[rpt_core::TextRun],
    ) -> Vec<rpt_core::TextRun> {
        let scopes = &self.scopes;
        let data = self.data;
        let rows = self.rows;
        let row_index = self.row_index;
        let engine = &self.totals;
        let exprs = &mut self.exprs;
        let required = self.required;
        let diagnostics = &mut self.diagnostics;
        let fields = &self.ir.fields;
        crate::render::resolve_runs(runs, None, |run| {
            let path_value = run
                .field_path
                .as_deref()
                .and_then(|path| resolve_path(path, scopes, data));
            let expr_value = run.expr.as_ref().map(|expr| {
                let input = crate::exprs::ExprInput {
                    scopes,
                    rows,
                    row_index,
                    page: None,
                    total_pages: None,
                    groups: &[],
                    row: None,
                };
                exprs.eval(&expr.source, engine, input)
            });
            crate::render::run_value(
                fields,
                run,
                node_id,
                path_value,
                expr_value,
                required,
                diagnostics,
            )
        })
    }

    // -- fragmentation ------------------------------------------------------

    fn new_page(&mut self) {
        // Close every open fragment at the page bottom (sliced: the bottom
        // border belongs to the last fragment only).
        let bottom = self.content_bottom();
        let frames = self.frames.clone();
        for frame in &frames {
            self.close_fragment_at(frame, bottom, false);
        }
        self.pages.push(PageContent::default());
        let index = self.pages.len() - 1;
        self.cursor = self.m_top;
        // Margins at the top of a new page are discarded (CSS fragmentation).
        self.pending = 0.0;
        for frame in &mut self.frames {
            frame.frag_page = index;
            // Continuation fragments start at the content top; padding-top and
            // the top border belong to the first fragment only (slice).
            frame.frag_top = Some(self.m_top);
            frame.first_fragment = false;
        }
    }

    fn close_fragment_at(&mut self, frame: &FrameState, bottom: f64, is_last: bool) {
        let Some(top) = frame.frag_top else {
            return;
        };
        let page = &mut self.pages[frame.frag_page];
        if let Some(bg) = frame.bg
            && bottom > top
        {
            page.background.push(Op::Rect {
                x: frame.box_x,
                y: top,
                w: frame.box_w,
                h: bottom - top,
                color: bg,
            });
        }
        if is_last && let Some(b) = frame.border_bottom {
            page.foreground.push(Op::Line {
                x1: frame.box_x,
                y1: bottom,
                x2: frame.box_x + frame.box_w,
                y2: bottom,
                width: b.width.max(0.1),
                color: b.color,
                dash: b.dash,
            });
        }
        if frame.first_fragment
            && let Some(b) = frame.border_top
        {
            page.foreground.push(Op::Line {
                x1: frame.box_x,
                y1: top,
                x2: frame.box_x + frame.box_w,
                y2: top,
                width: b.width.max(0.1),
                color: b.color,
                dash: b.dash,
            });
        }
    }

    /// Open a box for a block (container or paragraph). Boxes with padding or
    /// a top border consume the pending margin before their box; plain boxes
    /// collapse through (the margin run keeps flowing into their content).
    fn open_box(&mut self, style: &Style) {
        let avail = (self.x1 - self.x0).max(MIN);
        let ml = style.margin.left.max(0.0);
        let mr = style.margin.right.max(0.0);
        let pl = style.padding.left.max(0.0);
        let pr = style.padding.right.max(0.0);
        let content_w = match style.width {
            Some(w) => w.max(0.0).min((avail - ml - mr - pl - pr).max(MIN)),
            None => (avail - ml - mr - pl - pr).max(MIN),
        };
        let box_x = self.x0 + ml;
        let box_w = content_w + pl + pr;

        let stops_top = style.stops_top();
        let stops_bottom = style.stops_bottom();
        let frag_top = if stops_top {
            let gap = self.pending.max(style.margin.top);
            let box_top = self.cursor + gap;
            self.cursor = box_top + style.padding.top.max(0.0);
            self.pending = 0.0;
            Some(box_top)
        } else {
            self.pending = self.pending.max(style.margin.top);
            None
        };
        self.frames.push(FrameState {
            bg: style.bg,
            border_top: style.border_top,
            border_bottom: style.border_bottom,
            box_x,
            box_w,
            stops_top,
            stops_bottom,
            pad_top: style.padding.top.max(0.0),
            pad_bottom: style.padding.bottom.max(0.0),
            margin_top: style.margin.top,
            margin_bottom: style.margin.bottom,
            parent_x0: self.x0,
            parent_x1: self.x1,
            first_fragment: true,
            frag_page: self.pages.len() - 1,
            frag_top,
        });
        // Children flow inside the padded content area.
        self.x0 = box_x + pl;
        self.x1 = box_x + pl + content_w;
    }

    /// Close the most recently opened box.
    fn close_box(&mut self, empty: bool) {
        let mut state = self.frames.pop().expect("balanced open/close");
        self.x0 = state.parent_x0;
        self.x1 = state.parent_x1;
        if empty {
            if state.stops_top || state.stops_bottom {
                // An empty box still paints its padding (content height 0).
                let box_top = state
                    .frag_top
                    .unwrap_or_else(|| self.cursor + self.pending.max(state.margin_top));
                let bottom = if state.stops_top {
                    self.cursor + state.pad_bottom
                } else {
                    box_top + state.pad_top + state.pad_bottom
                };
                state.frag_top = Some(box_top);
                self.close_fragment_at(&state, bottom, true);
                self.cursor = bottom;
                self.pending = state.margin_bottom;
            } else {
                // Fully collapsing empty box: its margins merge into the run.
                self.pending = self.pending.max(state.margin_top).max(state.margin_bottom);
            }
            return;
        }
        if state.stops_bottom {
            // The children's trailing margin stays inside the box (CSS: it
            // cannot collapse through padding/border) and the box covers it.
            let bottom = self.cursor + self.pending.max(0.0) + state.pad_bottom;
            state.frag_top = Some(state.frag_top.unwrap_or(bottom));
            self.close_fragment_at(&state, bottom, true);
            self.cursor = bottom;
            self.pending = state.margin_bottom;
        } else {
            // The children's trailing margin collapses through the box.
            let bottom = self.cursor;
            self.close_fragment_at(&state, bottom, true);
            self.pending = self.pending.max(state.margin_bottom);
        }
    }

    // -- node walk (mirrors render.rs) --------------------------------------

    pub(crate) fn flow_document(&mut self, nodes: &[ResolvedNode], base: &Style) {
        self.flow_nodes(nodes, base);
    }

    /// The section start pages in document order (D020 / WP41).
    pub(crate) fn bookmarks(&self) -> &[(String, usize)] {
        &self.bookmarks
    }

    /// Hand the laid-out pages and collected diagnostics back to the caller.
    pub(crate) fn into_result(mut self) -> (Vec<PageContent>, Vec<Diagnostic>) {
        let variable_warnings = self.exprs.take_variable_diagnostics();
        self.diagnostics.extend(variable_warnings);
        (self.pages, self.diagnostics)
    }

    fn flow_nodes(&mut self, nodes: &[ResolvedNode], base: &Style) {
        let mut inline: Vec<(String, Style, String)> = Vec::new(); // (text, style, node id)
        for node in nodes {
            // Visibility guard (D014 / WP7, docs/FORMAT.md §Visibility): a
            // hidden node (and its subtree) contributes nothing to the flow —
            // the guard evaluates at the node's placement, row scopes active.
            if self.visibility_hidden(node) {
                continue;
            }
            if matches!(node, ResolvedNode::Field { .. }) {
                self.collect_field(node, base, &mut inline);
                continue;
            }
            self.flush_inline(&mut inline, base);
            self.flow_block(node, base);
        }
        self.flush_inline(&mut inline, base);
    }

    /// The effective paint style of one placement (PR5, docs/FORMAT.md
    /// §Conditional styles): the static `styleHints` overlaid by the first
    /// `styleWhen` rule whose condition is truthy.
    fn effective_style(&mut self, node: &ResolvedNode, base: &Style) -> Style {
        let input = crate::exprs::ExprInput {
            scopes: &self.scopes,
            rows: self.rows,
            row_index: self.row_index,
            page: None,
            total_pages: None,
            groups: &[],
            row: None,
        };
        let hints = crate::exprs::effective_style_hints(
            node,
            &mut self.exprs,
            &self.totals,
            input,
            &mut self.diagnostics,
        );
        parse_style(hints.as_ref(), base)
    }

    /// The visibility verdict of one flow node (D014 / WP7): the guard script
    /// evaluates truthy → hidden; an unresolved guard or a failed script
    /// hides as well (fail-safe) and warns. The degraded-case warning surface
    /// is the HTML pipeline's comment; the PDF carries the warning only.
    fn visibility_hidden(&mut self, node: &ResolvedNode) -> bool {
        let Some(visibility) = node_visibility(node) else {
            return false;
        };
        let id = node_id(node).to_string();
        let input = crate::exprs::ExprInput {
            scopes: &self.scopes,
            rows: self.rows,
            row_index: self.row_index,
            page: None,
            total_pages: None,
            groups: &[],
            row: None,
        };
        let outcome = crate::exprs::visibility_outcome(
            &id,
            Some(visibility),
            &mut self.exprs,
            &self.totals,
            input,
            &mut self.diagnostics,
        );
        !matches!(outcome, crate::exprs::GuardOutcome::Render)
    }

    fn flow_block(&mut self, node: &ResolvedNode, base: &Style) {
        let effective = self.effective_style(node, base);
        match node {
            ResolvedNode::Section { id, children, .. } => {
                // D020 / WP41: the section starts on the current page.
                self.bookmarks
                    .push((id.clone(), self.pages.len().saturating_sub(1)));
                let style = effective.clone();
                self.container(&style, children, base);
            }
            ResolvedNode::Text { id, text, runs, .. } => {
                let style = effective.clone();
                let mut box_style = style.clone();
                // `<p>` UA default margin (1em). Margins never come from the
                // style struct (§4 sink: placement lives on `frame`).
                let m = PARAGRAPH_MARGIN_EM * style.size;
                box_style.margin.top = m;
                box_style.margin.bottom = m;
                let (paragraphs, unsupported) = match runs {
                    // Rich runs (D014 / WP9 + PR2, docs/FORMAT.md §Runs):
                    // inline dynamic runs resolve here; the `"\n"` run starts
                    // a new paragraph carrying its spacing/indents.
                    Some(runs) => {
                        let resolved = self.resolved_runs(id, runs);
                        words_from_runs(&resolved, &style)
                    }
                    None => {
                        let transformed = apply_transform(text, style.transform);
                        (
                            vec![ParagraphWords {
                                words: self.build_words(id, &transformed, &style),
                                metrics: ParagraphMetrics::default(),
                            }],
                            0,
                        )
                    }
                };
                if unsupported > 0 {
                    self.unsupported_count += unsupported;
                    if self.unsupported_node.is_none() {
                        self.unsupported_node = Some(id.clone());
                    }
                }
                self.place_block(id, &box_style, paragraphs, style.align);
            }
            ResolvedNode::Image { id, asset_id, .. } => {
                // D014 / WP9 (docs/FORMAT.md §Images): the intrinsic size
                // (96-dpi px → pt) fits the content width; undecodable or
                // missing media warns and draws nothing.
                let style = effective.clone();
                self.place_image(id, asset_id.as_deref(), &style);
            }
            ResolvedNode::Table { id, table, .. } => {
                // D014 / WP9 (docs/FORMAT.md §Tables): the grid lays out rows
                // like blocks (rows break whole between pages).
                let style = effective.clone();
                self.place_table(id, table, &style);
            }
            ResolvedNode::Checkbox { id, path, expr, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Checkbox): a fixed-size square
                // control; the 2-segment check draws only on a true boolean.
                let style = effective.clone();
                self.place_checkbox(id, path.as_deref(), expr.as_deref(), &style);
            }
            ResolvedNode::Barcode {
                id,
                symbology,
                path,
                expr,
                ..
            } => {
                // D014 / WP10 (docs/FORMAT.md §Barcode): the natural-size
                // symbol (module grid × the pinned constants); the value
                // resolves like a field's (expr → engine, path → data) and
                // must be text — anything else warns and draws nothing.
                let style = effective.clone();
                self.place_barcode(id, *symbology, path.as_deref(), expr.as_deref(), &style);
            }
            ResolvedNode::Crosstab { id, def, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Crosstab): the aggregated
                // matrix lays out like a table (even column widths over the
                // content box, whole-row breaks, cell padding) — the same
                // render strings the HTML pipeline shows.
                self.place_crosstab(id, def);
            }
            ResolvedNode::Chart { id, def, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Chart): the points aggregate
                // over the row source; the pinned geometry draws the same
                // shapes the HTML SVG shows (content box, page-breaks whole).
                self.place_chart(id, def);
            }
            ResolvedNode::Gauge { id, def, .. } => {
                self.place_gauge(id, def);
            }
            ResolvedNode::Sparkline { id, def, .. } => {
                self.place_sparkline(id, def);
            }
            ResolvedNode::Map { id, def, .. } => {
                self.place_map(id, def);
            }
            ResolvedNode::Repeat {
                id,
                collection_path,
                alias,
                filter,
                children,
                ..
            } => {
                let style = effective.clone();
                if collection_path.is_empty() {
                    self.error(
                        id,
                        codes::REPEAT_COLLECTION,
                        format!("repeat \"{id}\" has no collectionPath"),
                    );
                    return;
                }
                match self.resolve(collection_path) {
                    Some(Value::Array(rows)) => {
                        let alias = if alias.is_empty() {
                            "item"
                        } else {
                            alias.as_str()
                        };
                        // The repeat's row filter (D014 / WP11, docs/FORMAT.md
                        // §Filters): the lowered record selection drops the
                        // rows where the script is not truthy — the selection
                        // runs before the walk; a failed script drops its row
                        // with an additive warning (fail-safe).
                        let kept: Vec<usize> = match filter.as_deref() {
                            Some(script) => crate::exprs::apply_repeat_filter(
                                self.data,
                                id,
                                script,
                                alias,
                                rows,
                                &mut self.diagnostics,
                            ),
                            None => (0..rows.len()).collect(),
                        };
                        let saved_rows = self.rows;
                        let saved_index = self.row_index;
                        for &index in &kept {
                            let row = &rows[index];
                            self.scopes.push((alias.to_string(), row));
                            self.rows = Some(rows.as_slice());
                            self.row_index = Some(index);
                            self.container(&style, children, base);
                            self.scopes.pop();
                        }
                        self.rows = saved_rows;
                        self.row_index = saved_index;
                    }
                    _ => {
                        self.error(
                            id,
                            codes::REPEAT_SOURCE,
                            format!(
                                "repeat \"{id}\" collection {collection_path:?} is missing or not an array in the data"
                            ),
                        );
                    }
                }
            }
            ResolvedNode::Conditional {
                id,
                condition,
                children,
                ..
            } => {
                let known = known_condition(condition.as_ref());
                let Some((path, operator, expected)) = known else {
                    self.error(
                        id,
                        match condition {
                            None => codes::CONDITION_UNBOUND,
                            Some(_) => codes::CONDITION_OPERATOR,
                        },
                        match condition {
                            None => format!("condition \"{id}\" is unbound (no conditions entry)"),
                            Some(c) => format!(
                                "condition \"{id}\" uses operator {:?} which this runtime cannot execute",
                                c.operator.as_str()
                            ),
                        },
                    );
                    return;
                };
                let field = self.resolve(path);
                let holds = match (operator, expected) {
                    (ConditionOperator::Truthy, _) => js_truthy(field),
                    (ConditionOperator::Falsy, _) => !js_truthy(field),
                    (ConditionOperator::Equals, Some(expected)) => {
                        field.is_some() && compare(field, expected)
                    }
                    (ConditionOperator::NotEquals, Some(expected)) => {
                        !(field.is_some() && compare(field, expected))
                    }
                    (ConditionOperator::Equals | ConditionOperator::NotEquals, None) => {
                        self.error(
                            id,
                            codes::CONDITION_OPERATOR,
                            format!("condition \"{id}\" compares without a scalar value"),
                        );
                        return;
                    }
                    (ConditionOperator::Other(_), _) => unreachable!("filtered by known_condition"),
                };
                if holds {
                    let style = effective.clone();
                    self.container(&style, children, base);
                }
            }
            ResolvedNode::Field { .. } => unreachable!("handled by flow_nodes"),
        }
    }

    fn collect_field(
        &mut self,
        node: &ResolvedNode,
        base: &Style,
        inline: &mut Vec<(String, Style, String)>,
    ) {
        let ResolvedNode::Field {
            id,
            path,
            expr,
            format,
            ..
        } = node
        else {
            unreachable!()
        };
        let style = self.effective_style(node, base);
        if self.totals.total_of_node(id).is_some() {
            // A total display node formats by its total's field path and
            // resolves against the completed bucket (report scope here; page/
            // group scopes are the positioned paginator's job).
            let format = self
                .totals
                .total_of_node(id)
                .and_then(|def| rpt_core::field_format_for(&self.ir.fields, &def.field_path))
                .cloned();
            match self.totals.display_value(id, &self.scopes, None) {
                Ok(value) => {
                    inline.push((
                        format_or_raw(format.as_ref(), &value),
                        style,
                        id.to_string(),
                    ));
                }
                Err(message) => {
                    self.diagnostics
                        .push(Diagnostic::error(codes::TOTAL_FAILED, message).at_node(id));
                }
            }
            return;
        }
        if let Some(source) = expr {
            // D014 / WP5: the data source is the lowered Rhai script. The flow
            // PDF carries no totals engine (WP4 scope): `total()` returns no
            // value here, everything else evaluates identically to the HTML
            // pipeline.
            let input = crate::exprs::ExprInput {
                scopes: &self.scopes,
                rows: self.rows,
                row_index: self.row_index,
                page: None,
                total_pages: None,
                groups: &[],
                row: None,
            };
            return match self.exprs.eval(source, &self.totals, input) {
                Ok(value) => {
                    if value.is_null() {
                        self.diagnostics
                            .push(crate::render::missing_expr_diagnostic(id));
                    }
                    inline.push((value_to_string(&value), style, id.to_string()));
                }
                Err(message) => {
                    self.error(
                        id,
                        codes::EXPR_FAILED,
                        format!("expression of field \"{id}\" failed: {message}"),
                    );
                }
            };
        }
        match path {
            Some(path) => {
                let value = self.resolve(path).filter(|value| !value.is_null());
                if value.is_none() {
                    self.diagnostics
                        .push(crate::render::missing_value_diagnostic(
                            id,
                            path,
                            self.required,
                        ));
                }
                // Flow body `{page}`/`{pages}` tokens stay literal: the margin
                // boxes are the supported page-token surface in flow documents
                // (docs/FORMAT.md). A declared field format applies (WP6).
                let text = value
                    .map(|value| format_or_raw(format.as_ref(), value))
                    .unwrap_or_default();
                inline.push((text, style, id.to_string()));
            }
            None => {
                self.error(
                    id,
                    codes::FIELD_UNBOUND,
                    format!("field \"{id}\" has no binding (no fieldPath, no expression)"),
                );
            }
        }
    }

    /// Adjacent `field` nodes are inline spans: they share one anonymous block,
    /// separated by a single space, like the HTML output. Each span keeps its
    /// own style for its words.
    fn flush_inline(&mut self, inline: &mut Vec<(String, Style, String)>, base: &Style) {
        if inline.is_empty() {
            return;
        }
        let mut words: Vec<Word> = Vec::new();
        let mut first_id = String::new();
        for (text, style, id) in std::mem::take(inline) {
            if first_id.is_empty() {
                first_id = id.clone();
            }
            let transformed = apply_transform(&text, style.transform);
            words.extend(self.build_words(&id, &transformed, &style));
        }
        self.place_block(
            &first_id,
            &Style::default(),
            vec![ParagraphWords {
                words,
                metrics: ParagraphMetrics::default(),
            }],
            base.align,
        );
    }

    /// Place a block of wrapped paragraphs (or an anonymous inline block).
    fn place_block(
        &mut self,
        node_id: &str,
        box_style: &Style,
        paragraphs: Vec<ParagraphWords>,
        align: Align,
    ) {
        if self.unsupported_count > 0 {
            let count = std::mem::take(&mut self.unsupported_count);
            let node = self
                .unsupported_node
                .take()
                .unwrap_or_else(|| node_id.to_string());
            self.warn(
                &node,
                codes::PDF_GLYPHS,
                format!(
                    "{count} character(s) have no WinAnsi encoding and were replaced with \"?\" in the PDF output"
                ),
            );
        }
        if paragraphs
            .iter()
            .all(|paragraph| paragraph.words.is_empty())
        {
            // No line boxes (CSS: empty block, height 0) — margins still flow.
            self.pending = self
                .pending
                .max(box_style.margin.top)
                .max(box_style.margin.bottom);
            return;
        }
        let placed_before = self.placed;
        self.open_box(box_style);
        self.layout_words(paragraphs, align);
        self.close_box(self.placed == placed_before);
    }

    fn container(&mut self, style: &Style, children: &[ResolvedNode], _base: &Style) {
        let child_base = style.clone();
        let placed_before = self.placed;
        self.open_box(style);
        self.flow_nodes(children, &child_base);
        self.close_box(self.placed == placed_before);
    }

    // -- text layout --------------------------------------------------------

    fn build_words(&mut self, node_id: &str, text: &str, style: &Style) -> Vec<Word> {
        let mut words = Vec::new();
        for part in split_words(text) {
            let enc = pdf::encode_winansi(part);
            if enc.unsupported > 0 {
                self.unsupported_count += enc.unsupported;
                if self.unsupported_node.is_none() {
                    self.unsupported_node = Some(node_id.to_string());
                }
            }
            let width =
                afm::string_width(style.face(), &enc.bytes, style.size, style.letter_spacing);
            words.push(Word::plain(enc.bytes, style.clone(), width));
        }
        words
    }

    fn layout_words(&mut self, paragraphs: Vec<ParagraphWords>, align: Align) {
        let content = (self.x1 - self.x0).max(MIN);
        for (line, advance, baseline_offset, x_offset, line_avail) in
            layout_paragraph_lines(paragraphs, content)
        {
            // The pending margin is consumed by the first placed content.
            if self.frames.last().map(|f| f.frag_top.is_none()) == Some(true) {
                self.cursor += self.pending;
                self.pending = 0.0;
                let page = self.pages.len() - 1;
                if let Some(frame) = self.frames.last_mut() {
                    frame.frag_top = Some(self.cursor);
                    frame.frag_page = page;
                }
            }
            // Page break before the line if it does not fit.
            if self.cursor + advance > self.content_bottom() && self.cursor > self.m_top {
                self.new_page();
            }

            let line_top = self.cursor;
            let baseline = line_top + baseline_offset;
            let mut line_width = 0.0;
            for (i, w) in line.iter().enumerate() {
                if i > 0 {
                    line_width += space_width(&w.style);
                }
                line_width += w.width;
            }
            let mut x = self.x0
                + x_offset
                + match align {
                    Align::Left => 0.0,
                    Align::Center => ((line_avail - line_width) / 2.0).max(0.0),
                    Align::Right => (line_avail - line_width).max(0.0),
                };
            for (i, word) in line.iter().enumerate() {
                if i > 0 {
                    x += space_width(&word.style);
                }
                let s = &word.style;
                self.page().foreground.push(Op::Text {
                    face: s.face(),
                    size: s.size,
                    x,
                    y: baseline,
                    bytes: word.bytes.clone(),
                    color: s.color,
                    letter_spacing: s.letter_spacing,
                });
                if s.underline {
                    self.decoration(x, baseline + 0.1 * s.size, word.width, s);
                }
                if s.strike {
                    self.decoration(x, baseline - 0.25 * s.size, word.width, s);
                }
                x += word.width;
            }
            self.cursor = line_top + advance;
            self.placed += 1;
        }
    }

    fn decoration(&mut self, x: f64, y: f64, width: f64, s: &Style) {
        self.page().foreground.push(Op::Line {
            x1: x,
            y1: y,
            x2: x + width,
            y2: y,
            width: (0.06 * s.size).max(0.3),
            color: s.color,
            dash: None,
        });
    }

    // -- images (D014 / WP9, docs/FORMAT.md §Images) -------------------------

    /// One image as a flow block: intrinsic size at 96 dpi, scaled down to the
    /// content width when wider; page-breaks whole. A placement without data
    /// or an undecodable encoding warns and draws nothing.
    fn place_image(&mut self, id: &str, asset_id: Option<&str>, _style: &Style) {
        let bytes = match asset_id {
            Some(asset) if asset.starts_with(rpt_core::v2::IMAGE_DATA_PATH_PREFIX) => {
                let path = &asset[rpt_core::v2::IMAGE_DATA_PATH_PREFIX.len()..];
                self.resolve(path).and_then(|value| {
                    let uri = crate::images::image_src_from_value(value)?;
                    crate::images::bytes_from_data_uri(&uri)
                })
            }
            _ => asset_id
                .and_then(|a| self.ir.assets.iter().find(|s| s.id == a))
                .and_then(|s| s.decoded()),
        };
        let Some(bytes) = bytes else {
            match asset_id {
                // No source at all: the optional image is absent.
                None => self.warn(
                    id,
                    codes::VALUE_MISSING,
                    format!("image \"{id}\" carries no image source; the empty value renders"),
                ),
                Some(asset) => {
                    let data_bound = asset.starts_with(rpt_core::v2::IMAGE_DATA_PATH_PREFIX);
                    self.error(
                        id,
                        if data_bound {
                            codes::IMAGE_DATA
                        } else {
                            codes::IMAGE_ASSET
                        },
                        format!("image \"{id}\" carries no resolvable image data"),
                    );
                }
            }
            return;
        };
        let Ok(image) = crate::images::decode(&bytes) else {
            self.error(
                id,
                codes::IMAGE_ENCODING,
                format!(
                    "image \"{id}\" could not be embedded in the PDF ({})",
                    crate::images::decode(&bytes)
                        .err()
                        .map(|e| e.0)
                        .unwrap_or_default()
                ),
            );
            return;
        };
        let (w_px, h_px) = image.dimensions();
        let avail = (self.x1 - self.x0).max(MIN);
        let intrinsic_w = w_px as f64 * PT_PER_PX96;
        let scale = if intrinsic_w > avail {
            avail / intrinsic_w.max(MIN)
        } else {
            1.0
        };
        let w = intrinsic_w * scale;
        let h = h_px as f64 * PT_PER_PX96 * scale;
        // Page break before the image if it does not fit.
        if self.cursor + h > self.content_bottom() && self.cursor > self.m_top {
            self.new_page();
        }
        // The first placed content consumes the pending margin run.
        if self.frames.last().map(|f| f.frag_top.is_none()) == Some(true) {
            self.cursor += self.pending;
            self.pending = 0.0;
            let page = self.pages.len() - 1;
            if let Some(frame) = self.frames.last_mut() {
                frame.frag_top = Some(self.cursor);
                frame.frag_page = page;
            }
        }
        let key = match asset_id {
            Some(asset) if asset.starts_with(rpt_core::v2::IMAGE_DATA_PATH_PREFIX) => {
                crate::images::data_uri_for_bytes(&bytes).unwrap_or_else(|| asset.to_string())
            }
            Some(asset) => asset.to_string(),
            None => unreachable!("decoded above implies a source"),
        };
        let (x, y) = (self.x0, self.cursor);
        self.page().foreground.push(Op::Image {
            x,
            y,
            w,
            h,
            image: key,
        });
        self.cursor += h;
        self.placed += 1;
    }

    // -- checkboxes (D014 / WP10, docs/FORMAT.md §Checkbox) ------------------

    /// The boolean verdict of a checkbox value: expr → engine, path → data,
    /// strictly boolean (every other outcome is a structured error — the
    /// truth state is never guessed; D018 / CE5).
    fn checkbox_value(&mut self, id: &str, path: Option<&str>, expr: Option<&str>) -> bool {
        if let Some(source) = expr {
            let input = crate::exprs::ExprInput {
                scopes: &self.scopes,
                rows: self.rows,
                row_index: self.row_index,
                page: None,
                total_pages: None,
                groups: &[],
                row: None,
            };
            return match self.exprs.eval(source, &self.totals, input) {
                Ok(value) => match checkbox_bool(&value) {
                    Some(b) => b,
                    None => {
                        self.error(
                            id,
                            codes::CHECKBOX_FAILED,
                            format!("checkbox \"{id}\" resolved to a non-boolean value"),
                        );
                        false
                    }
                },
                Err(message) => {
                    self.error(
                        id,
                        codes::EXPR_FAILED,
                        format!("expression of checkbox \"{id}\" failed: {message}"),
                    );
                    false
                }
            };
        }
        match path {
            Some(path) => match self.resolve(path).filter(|value| !value.is_null()) {
                Some(value) => match checkbox_bool(value) {
                    Some(b) => b,
                    None => {
                        self.error(
                            id,
                            codes::CHECKBOX_FAILED,
                            format!("checkbox \"{id}\" is bound to a non-boolean value"),
                        );
                        false
                    }
                },
                None => {
                    self.diagnostics
                        .push(crate::render::missing_value_diagnostic(
                            id,
                            path,
                            self.required,
                        ));
                    false
                }
            },
            None => {
                self.error(
                    id,
                    codes::CHECKBOX_FAILED,
                    format!("checkbox \"{id}\" has no binding (no fieldPath, no expression)"),
                );
                false
            }
        }
    }

    /// Place one checkbox block: page break first (like `place_image`), then
    /// the square border and — when the boolean is true — the 2-segment check
    /// path (never a glyph: base-14 fonts print no reliable checkmark).
    fn place_checkbox(&mut self, id: &str, path: Option<&str>, expr: Option<&str>, style: &Style) {
        let checked = self.checkbox_value(id, path, expr);
        let side = CHECKBOX_SIDE_PT;
        // Page break before the box if it does not fit.
        if self.cursor + side > self.content_bottom() && self.cursor > self.m_top {
            self.new_page();
        }
        // The first placed content consumes the pending margin run.
        if self.frames.last().map(|f| f.frag_top.is_none()) == Some(true) {
            self.cursor += self.pending;
            self.pending = 0.0;
            let page = self.pages.len() - 1;
            if let Some(frame) = self.frames.last_mut() {
                frame.frag_top = Some(self.cursor);
                frame.frag_page = page;
            }
        }
        let (x, y) = (self.x0, self.cursor);
        let page = self.page();
        draw_checkbox_ops(&mut page.foreground, x, y, side, checked, style.color);
        self.cursor += side;
        self.placed += 1;
    }

    // -- barcodes (D014 / WP10, docs/FORMAT.md §Barcode) ---------------------

    /// The barcode node's value → module matrix: expr → engine, path → data,
    /// strictly text (every other outcome warns and renders nothing — the
    /// symbol is never guessed).
    fn barcode_matrix(
        &mut self,
        id: &str,
        symbology: rpt_core::BarcodeSymbology,
        path: Option<&str>,
        expr: Option<&str>,
    ) -> Option<crate::barcode::BarcodeMatrix> {
        crate::render::barcode_value_matrix(
            id,
            symbology,
            path,
            expr,
            crate::render::BarcodeState {
                data: self.data,
                scopes: &self.scopes,
                rows: self.rows,
                row_index: self.row_index,
                page: None,
                total_pages: None,
                engine: &self.totals,
                exprs: &mut self.exprs,
                diagnostics: &mut self.diagnostics,
            },
        )
    }

    /// Place one barcode block: page break first (like `place_image`), then
    /// one rect per merged dark run — the natural size follows the pinned
    /// constants (module 0.5 mm, 12 mm bar height; the quiet zone is part of
    /// the box). The symbol is never a glyph or a font.
    fn place_barcode(
        &mut self,
        id: &str,
        symbology: rpt_core::BarcodeSymbology,
        path: Option<&str>,
        expr: Option<&str>,
        _style: &Style,
    ) {
        let Some(matrix) = self.barcode_matrix(id, symbology, path, expr) else {
            return;
        };
        let w = matrix.total_width() as f64 * crate::barcode::BARCODE_MODULE_MM * PT_PER_MM;
        let h = if matrix.rows.len() == 1 {
            crate::barcode::BARCODE_HEIGHT_MM * PT_PER_MM
        } else {
            matrix.total_height() as f64 * crate::barcode::BARCODE_MODULE_MM * PT_PER_MM
        };
        // Page break before the symbol if it does not fit.
        if self.cursor + h > self.content_bottom() && self.cursor > self.m_top {
            self.new_page();
        }
        // The first placed content consumes the pending margin run.
        if self.frames.last().map(|f| f.frag_top.is_none()) == Some(true) {
            self.cursor += self.pending;
            self.pending = 0.0;
            let page = self.pages.len() - 1;
            if let Some(frame) = self.frames.last_mut() {
                frame.frag_top = Some(self.cursor);
                frame.frag_page = page;
            }
        }
        let (x, y) = (self.x0, self.cursor);
        let page = self.page();
        for (rx, ry, rw, rh) in crate::barcode::barcode_rect_ops(&matrix, x, y, w, h) {
            page.foreground.push(Op::Rect {
                x: rx,
                y: ry,
                w: rw,
                h: rh,
                color: Rgb(0, 0, 0),
            });
        }
        self.cursor += h;
        self.placed += 1;
    }

    /// One crosstab as a flow block (D014 / WP10, docs/FORMAT.md §Crosstab):
    /// the matrix aggregates over the row source, then lays out through the
    /// table machine — even column widths over the content box, rows break
    /// whole between pages, cells carry the same strings the HTML shows.
    fn place_crosstab(&mut self, id: &str, def: &rpt_core::CrosstabDef) {
        let mut diagnostics = std::mem::take(&mut self.diagnostics);
        let matrix =
            crate::crosstab::crosstab_matrix(self.ir, self.data, def, id, &mut diagnostics);
        self.diagnostics = diagnostics;
        let render = crate::crosstab::crosstab_render(
            &matrix,
            rpt_core::field_format_for(&self.ir.fields, &def.measure_path),
        );
        let avail_mm = (self.x1 - self.x0) / PT_PER_MM;
        let table = crate::crosstab::crosstab_synth_table(&render, avail_mm, def.grid);
        let style = Style::default();
        self.place_table(id, &table, &style);
    }

    /// One chart as a flow block (D014 / WP10, docs/FORMAT.md §Chart): the
    /// pinned geometry over the content box at the pinned flow height;
    /// page-breaks whole like an image — the same shapes the HTML SVG shows.
    fn place_chart(&mut self, id: &str, def: &rpt_core::ChartDef) {
        let mut diagnostics = std::mem::take(&mut self.diagnostics);
        let points = crate::chart::chart_points(self.ir, self.data, def, id, &mut diagnostics);
        self.diagnostics = diagnostics;
        let w_mm = (self.x1 - self.x0) / PT_PER_MM;
        let h_mm = crate::chart::CHART_FLOW_HEIGHT_MM;
        let shapes = crate::chart::chart_shapes(&points, w_mm, h_mm);
        self.place_ops(crate::chart::chart_ops(&shapes), h_mm);
    }

    /// Places a vector-op block (gauge/sparkline/map, D018 / CE3) in the flow:
    /// whole-page break, pending margin run, then the translated ops.
    fn place_ops(&mut self, ops: Vec<Op>, h_mm: f64) {
        let h_pt = h_mm * PT_PER_MM;
        if self.cursor + h_pt > self.content_bottom() && self.cursor > self.m_top {
            self.new_page();
        }
        if self.frames.last().map(|f| f.frag_top.is_none()) == Some(true) {
            self.cursor += self.pending;
            self.pending = 0.0;
            let page = self.pages.len() - 1;
            if let Some(frame) = self.frames.last_mut() {
                frame.frag_top = Some(self.cursor);
                frame.frag_page = page;
            }
        }
        let (x, y) = (self.x0, self.cursor);
        let foreground = &mut self.page().foreground;
        for op in ops {
            foreground.push(translate_op(&op, x, y));
        }
        self.cursor += h_pt;
        self.placed += 1;
    }

    fn place_gauge(&mut self, id: &str, def: &rpt_core::v2::GaugeDef) {
        let value = self.resolve(&def.value_path).cloned();
        let value = crate::gauge::gauge_value(def, value.as_ref());
        if value.is_none() {
            self.warn(
                id,
                codes::GAUGE_FAILED,
                "gauge has no numeric value; the scale renders without a needle".to_string(),
            );
        }
        let w_mm = (self.x1 - self.x0) / PT_PER_MM;
        let h_mm = crate::gauge::GAUGE_FLOW_HEIGHT_MM;
        self.place_ops(crate::gauge::gauge_ops(def, value, w_mm, h_mm), h_mm);
    }

    fn place_sparkline(&mut self, id: &str, def: &rpt_core::v2::SparklineDef) {
        let chart = crate::sparkline::chart_def_for(def);
        let mut diagnostics = std::mem::take(&mut self.diagnostics);
        let points = crate::chart::chart_points(self.ir, self.data, &chart, id, &mut diagnostics);
        self.diagnostics = diagnostics;
        let w_mm = (self.x1 - self.x0) / PT_PER_MM;
        let h_mm = crate::sparkline::SPARKLINE_FLOW_HEIGHT_MM;
        self.place_ops(
            crate::sparkline::sparkline_ops(def, &points, w_mm, h_mm),
            h_mm,
        );
    }

    fn place_map(&mut self, id: &str, def: &rpt_core::v2::MapDef) {
        let mut diagnostics = std::mem::take(&mut self.diagnostics);
        let regions = crate::map::map_regions(self.ir, self.data, def, id, &mut diagnostics);
        self.diagnostics = diagnostics;
        let w_mm = (self.x1 - self.x0) / PT_PER_MM;
        let h_mm = crate::map::MAP_FLOW_HEIGHT_MM;
        self.place_ops(crate::map::map_ops(def, &regions, w_mm, h_mm), h_mm);
    }

    // -- tables (D014 / WP9, docs/FORMAT.md §Tables) -------------------------

    /// Lay out cell content in a detached layouter over one huge page: the
    /// returned ops are relative to the cell's content-box origin, the height
    /// is the content bottom (trailing margin included, like a `td` BFC).
    fn sublayout(
        &mut self,
        children: &[ResolvedNode],
        base: &Style,
        width: f64,
    ) -> (Vec<Op>, Vec<Op>, f64, Vec<Diagnostic>) {
        let mut sub = Layouter::new(self.ir, self.data, &[], self.required);
        sub.x0 = 0.0;
        sub.x1 = width.max(MIN);
        sub.cursor = 0.0;
        sub.m_top = 0.0;
        sub.m_bottom = 0.0;
        sub.page_h = f64::MAX / 4.0;
        sub.pending = 0.0;
        sub.flow_nodes(children, base);
        let height = (sub.cursor + sub.pending.max(0.0)).max(MIN);
        let (pages, diagnostics) = sub.into_result();
        let page = &pages[0];
        (
            page.background.clone(),
            page.foreground.clone(),
            height,
            diagnostics,
        )
    }

    /// One table as a flow block (docs/FORMAT.md §Tables): columns scale down
    /// to the content width when wider; rows measure from their cells (the
    /// tallest content wins, a rowSpan deficit grows the last spanned row) and
    /// break **whole** between pages; a row taller than the page body warns
    /// and is clipped by the page box.
    fn place_table(
        &mut self,
        node_id: &str,
        table: &rpt_export_core::resolve::ResolvedTable,
        style: &Style,
    ) {
        if table.columns.is_empty() || table.rows.is_empty() {
            return;
        }
        let avail = (self.x1 - self.x0).max(MIN);
        let sum: f64 = table
            .columns
            .iter()
            .map(|c| c.as_f64() * PT_PER_MM)
            .sum::<f64>()
            .max(MIN);
        let scale = if sum > avail { avail / sum } else { 1.0 };
        let col_w: Vec<f64> = table
            .columns
            .iter()
            .map(|c| (c.as_f64() * PT_PER_MM * scale).max(MIN))
            .collect();
        let columns = col_w.len();

        // Grid placement + per-cell measurement.
        struct MeasuredCell {
            col: usize,
            cs: usize,
            rs: usize,
            row: usize,
            x_pad: f64,
            y_pad: f64,
            h: f64,
            bg: Option<Rgb>,
            borders: [Option<Border>; 4],
            bg_ops: Vec<Op>,
            fg_ops: Vec<Op>,
        }
        let mut occupied: std::collections::HashSet<(usize, usize)> =
            std::collections::HashSet::new();
        let mut cells: Vec<MeasuredCell> = Vec::new();
        let mut row_overflow = false;
        for (r, row) in table.rows.iter().enumerate() {
            let mut c = 0usize;
            for cell in &row.cells {
                let cs = (cell.col_span.unwrap_or(1) as usize).max(1);
                let rs = (cell.row_span.unwrap_or(1) as usize).max(1);
                while occupied.contains(&(r, c)) {
                    c += 1;
                }
                if c + cs > columns {
                    // validate() keeps spans in bounds; a defensive clamp keeps
                    // a producer lie from painting outside the grid.
                    break;
                }
                for dr in 0..rs {
                    for dc in 0..cs {
                        occupied.insert((r + dr, c + dc));
                    }
                }
                let cell_style = parse_style(cell.style_hints.as_ref(), &Style::default());
                let (bg, borders) = parse_box_paint(cell.style_hints.as_ref());
                let pad = Edges {
                    top: cell_style.padding.top,
                    right: cell_style.padding.right,
                    bottom: cell_style.padding.bottom,
                    left: cell_style.padding.left,
                };
                let content_w =
                    (col_w[c..c + cs].iter().sum::<f64>() - pad.left - pad.right).max(MIN);
                let (bg_ops, fg_ops, content_h, diagnostics) =
                    self.sublayout(&cell.children, &cell_style, content_w);
                for warning in diagnostics {
                    self.diagnostics.push(warning);
                }
                // UA `td { padding: 1px }` when the cell declares none.
                let d = DEFAULT_CELL_PADDING;
                cells.push(MeasuredCell {
                    col: c,
                    cs,
                    rs,
                    row: r,
                    x_pad: if pad.left > 0.0 { pad.left } else { d },
                    y_pad: if pad.top > 0.0 { pad.top } else { d },
                    h: content_h
                        + (if pad.top > 0.0 { pad.top } else { d })
                        + (if pad.bottom > 0.0 { pad.bottom } else { d }),
                    bg,
                    borders,
                    bg_ops,
                    fg_ops,
                });
                c += cs;
            }
        }

        // Row heights: non-spanning cells first, then rowSpan deficits grow
        // the last spanned row.
        let mut row_h = vec![0.0_f64; table.rows.len()];
        for cell in &cells {
            if cell.rs == 1 {
                row_h[cell.row] = row_h[cell.row].max(cell.h);
            }
        }
        for cell in &cells {
            if cell.rs > 1 {
                let span: f64 = row_h[cell.row..(cell.row + cell.rs).min(row_h.len())]
                    .iter()
                    .sum();
                if cell.h > span {
                    let last = (cell.row + cell.rs - 1).min(row_h.len() - 1);
                    row_h[last] += cell.h - span;
                }
            }
        }

        // The table block box (background/borders/padding fragment like any
        // container); rows place inside.
        let placed_before = self.placed;
        let mut box_style = style.clone();
        box_style.margin.top = 0.0;
        box_style.margin.bottom = 0.0;
        self.open_box(&box_style);
        let mut overflow_warned = false;
        let mut span_broken = false;
        for (r, rh) in row_h.iter().enumerate() {
            let rh = *rh;
            if self.cursor + rh > self.content_bottom() && self.cursor > self.m_top {
                // Row spans crossing this break lose their continuation
                // (painted on the first fragment only — the note).
                if cells
                    .iter()
                    .any(|c| c.rs > 1 && c.row <= r && r < c.row + c.rs - 1)
                    && !span_broken
                {
                    span_broken = true;
                    self.warn(
                        node_id,
                        codes::TABLE_OVERFLOW,
                        format!("table \"{node_id}\": a row span crosses the page break; the spanned cell paints on the first fragment only"),
                    );
                }
                self.new_page();
            }
            if rh > self.content_bottom() - self.m_top && !overflow_warned {
                overflow_warned = true;
                row_overflow = true;
            }
            let row_top = self.cursor;
            let table_x = self.x0;
            let mut col_offset = 0.0_f64;
            let next_offset: Vec<f64> = Vec::new();
            let mut col_x: Vec<f64> = Vec::with_capacity(columns);
            for w in &col_w {
                col_x.push(col_offset);
                col_offset += *w;
            }
            for cell in cells.iter().filter(|c| c.row == r) {
                let cell_x = table_x + col_x[cell.col];
                let cell_w = col_w[cell.col..(cell.col + cell.cs).min(columns)]
                    .iter()
                    .sum::<f64>();
                let cell_h: f64 = row_h[cell.row..(cell.row + cell.rs).min(row_h.len())]
                    .iter()
                    .sum();
                // Cell background + box borders.
                if let Some(color) = cell.bg {
                    self.page().background.push(Op::Rect {
                        x: cell_x,
                        y: row_top,
                        w: cell_w,
                        h: cell_h,
                        color,
                    });
                }
                for (side, (x1, y1, x2, y2)) in [
                    (0, (cell_x, row_top, cell_x + cell_w, row_top)),
                    (
                        1,
                        (cell_x + cell_w, row_top, cell_x + cell_w, row_top + cell_h),
                    ),
                    (
                        2,
                        (cell_x, row_top + cell_h, cell_x + cell_w, row_top + cell_h),
                    ),
                    (3, (cell_x, row_top, cell_x, row_top + cell_h)),
                ] {
                    if let Some(b) = &cell.borders[side] {
                        self.page().foreground.push(Op::Line {
                            x1,
                            y1,
                            x2,
                            y2,
                            width: b.width.max(0.1),
                            color: b.color,
                            dash: b.dash,
                        });
                    }
                }
                // Content ops translate into the cell (only the first
                // fragment of a row span carries content).
                if cell.row == r {
                    for op in &cell.bg_ops {
                        self.page().background.push(translate_op(
                            op,
                            cell_x + cell.x_pad,
                            row_top + cell.y_pad,
                        ));
                    }
                    for op in &cell.fg_ops {
                        self.page().foreground.push(translate_op(
                            op,
                            cell_x + cell.x_pad,
                            row_top + cell.y_pad,
                        ));
                    }
                }
            }
            let _ = next_offset;
            self.cursor = row_top + rh;
            self.placed += 1;
        }
        if row_overflow {
            self.warn(
                node_id,
                codes::TABLE_OVERFLOW,
                format!("table \"{node_id}\": a row is taller than the page body; its content is clipped"),
            );
        }
        self.close_box(self.placed == placed_before);
    }
}

/// Translate a sub-layout op into its cell position (the ops' coordinates are
/// relative to the cell content-box origin).
fn translate_op(op: &Op, dx: f64, dy: f64) -> Op {
    let mut op = op.clone();
    match &mut op {
        Op::Rect { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
        Op::Line { x1, y1, x2, y2, .. } => {
            *x1 += dx;
            *y1 += dy;
            *x2 += dx;
            *y2 += dy;
        }
        Op::Text { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
        Op::TextRotated { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
        Op::Path(path) => {
            for segment in &mut path.segments {
                match segment {
                    pdf::PathSeg::Move { x, y } | pdf::PathSeg::Line { x, y } => {
                        *x += dx;
                        *y += dy;
                    }
                    pdf::PathSeg::Curve {
                        c1x,
                        c1y,
                        c2x,
                        c2y,
                        x,
                        y,
                    } => {
                        *c1x += dx;
                        *c1y += dy;
                        *c2x += dx;
                        *c2y += dy;
                        *x += dx;
                        *y += dy;
                    }
                }
            }
        }
        Op::Image { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
        Op::Polygon { points, .. } => {
            for (x, y) in points {
                *x += dx;
                *y += dy;
            }
        }
    }
    op
}

/// UA `td { padding: 1px }` — 1 CSS px at 96 dpi in points.
const DEFAULT_CELL_PADDING: f64 = 0.75;

// ---------------------------------------------------------------------------
// Positioned backend (docs/FORMAT.md §Positioned layout): the paginator's
// placements become absolute PDF ops. Containers paint their box (background +
// per-side borders from styleHints), leaves paint wrapped text clipped to the
// frame.
// ---------------------------------------------------------------------------

/// One border side of a positioned box.
type Sides = [Option<Border>; 4];

/// A placement box in page points: the top-left origin and the extents every
/// positioned drawing primitive takes.
#[derive(Clone, Copy)]
struct BoxPt {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// The page a positioned primitive draws into, and the box it fills.
struct Placement<'a> {
    page: &'a mut PageContent,
    box_: BoxPt,
}

/// The print state and evaluation registries of one positioned table
/// placement: what its cells resolve against while they measure and paint.
struct PaintState<'a, 'b> {
    display_page: usize,
    total_pages: usize,
    scopes: &'b [Scope<'a>],
    rows: Option<&'a [Value]>,
    row_index: Option<usize>,
    data: &'a Value,
    fields: &'b [rpt_core::Field],
    engine: &'b crate::totals::TotalEngine<'a>,
    exprs: &'b mut crate::exprs::ExprsEngine,
    required: &'b std::collections::HashSet<String>,
    diagnostics: &'b mut Vec<Diagnostic>,
}

/// The resolved paint of one positioned box: background, per-side borders and
/// the PR3 tokens (drop shadow, corner radius).
struct BoxPaint<'a> {
    bg: Option<Rgb>,
    sides: &'a Sides,
    shadow: bool,
    radius_mm: f64,
}

fn parse_box_paint(style: Option<&NodeStyle>) -> (Option<Rgb>, Sides) {
    let mut bg = None;
    let mut sides: Sides = [None, None, None, None];
    let Some(st) = style else {
        return (bg, sides);
    };
    if let Some(background) = &st.background {
        bg = parse_color(background);
    }
    if let Some(side) = &st.border_top {
        sides[0] = border_from_side(side, Rgb(0, 0, 0));
    }
    if let Some(side) = &st.border_right {
        sides[1] = border_from_side(side, Rgb(0, 0, 0));
    }
    if let Some(side) = &st.border_bottom {
        sides[2] = border_from_side(side, Rgb(0, 0, 0));
    }
    if let Some(side) = &st.border_left {
        sides[3] = border_from_side(side, Rgb(0, 0, 0));
    }
    (bg, sides)
}

/// Draw one positioned image (D014 / WP9, docs/FORMAT.md §Images): the media
/// contain-fits its frame (centered, never clipped); a placement without data
/// or an undecodable encoding warns and draws nothing.
fn draw_positioned_image(
    place: Placement<'_>,
    id: &str,
    asset_id: Option<&str>,
    ir: &ProjectIr,
    data: &Value,
    scopes: &[crate::eval::Scope<'_>],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Placement { page, box_ } = place;
    let bytes = match asset_id {
        Some(asset) if asset.starts_with(rpt_core::v2::IMAGE_DATA_PATH_PREFIX) => {
            let path = &asset[rpt_core::v2::IMAGE_DATA_PATH_PREFIX.len()..];
            crate::eval::resolve_path(path, scopes, data).and_then(|value| {
                let uri = crate::images::image_src_from_value(value)?;
                crate::images::bytes_from_data_uri(&uri)
            })
        }
        _ => asset_id
            .and_then(|a| ir.assets.iter().find(|s| s.id == a))
            .and_then(|s| s.decoded()),
    };
    let Some(bytes) = bytes else {
        match asset_id {
            // No source at all: the optional image is absent.
            None => diagnostics.push(
                Diagnostic::warning(
                    codes::VALUE_MISSING,
                    format!("image \"{id}\" carries no image source; the empty value renders"),
                )
                .at_node(id),
            ),
            Some(asset) => {
                let data_bound = asset.starts_with(rpt_core::v2::IMAGE_DATA_PATH_PREFIX);
                diagnostics.push(
                    Diagnostic::error(
                        if data_bound {
                            codes::IMAGE_DATA
                        } else {
                            codes::IMAGE_ASSET
                        },
                        format!("image \"{id}\" carries no resolvable image data"),
                    )
                    .at_node(id),
                );
            }
        }
        return;
    };
    let Ok(image) = crate::images::decode(&bytes) else {
        diagnostics.push(
            Diagnostic::error(
                codes::IMAGE_ENCODING,
                format!(
                    "image \"{id}\" could not be embedded in the PDF ({})",
                    crate::images::decode(&bytes)
                        .err()
                        .map(|e| e.0)
                        .unwrap_or_default()
                ),
            )
            .at_node(id),
        );
        return;
    };
    let (w_px, h_px) = image.dimensions();
    let intrinsic_w = w_px as f64 * PT_PER_PX96;
    let intrinsic_h = h_px as f64 * PT_PER_PX96;
    let scale = (box_.w / intrinsic_w.max(MIN)).min(box_.h / intrinsic_h.max(MIN));
    let w = intrinsic_w * scale;
    let h = intrinsic_h * scale;
    let key = match asset_id {
        Some(asset) if asset.starts_with(rpt_core::v2::IMAGE_DATA_PATH_PREFIX) => {
            crate::images::data_uri_for_bytes(&bytes).unwrap_or_else(|| asset.to_string())
        }
        Some(asset) => asset.to_string(),
        None => unreachable!("decoded above implies a source"),
    };
    page.foreground.push(Op::Image {
        x: box_.x + (box_.w - w) / 2.0,
        y: box_.y + (box_.h - h) / 2.0,
        w,
        h,
        image: key,
    });
}

/// One measured positioned-table cell: its grid slot, padding, wrapped lines
/// and paint data.
struct PositionedCell {
    col: usize,
    cs: usize,
    rs: usize,
    row: usize,
    x_pad: f64,
    y_pad: f64,
    h: f64,
    bg: Option<Rgb>,
    borders: [Option<Border>; 4],
    /// PR3 paint tokens: the drop shadow and the corner radius (mm).
    shadow: bool,
    radius: f64,
    align: Align,
    lines: Vec<Vec<Word>>,
    baseline_offsets: Vec<f64>,
    advances: Vec<f64>,
    /// Per-line left offset (paragraph left indent + first-line shift) and
    /// available width (paragraph width minus indents), pt.
    line_offsets: Vec<f64>,
    line_avails: Vec<f64>,
}

/// Draw one positioned table (D014 / WP9, docs/FORMAT.md §Tables): the grid
/// lays out inside the frame (columns scale down to the frame width when
/// wider); rows measure from their leaf cells and clip at the frame bottom
/// (an overflow warns, a row span past the clip keeps its first fragment
/// only). Cell leaves evaluate like positioned leaves (total/expr/format/
/// path); containers inside a cell warn and skip.
fn draw_positioned_table(
    place: Placement<'_>,
    id: &str,
    table: &rpt_export_core::resolve::ResolvedTable,
    state: &mut PaintState<'_, '_>,
) {
    let Placement { page, box_ } = place;
    if table.columns.is_empty() || table.rows.is_empty() {
        return;
    }
    let sum: f64 = table
        .columns
        .iter()
        .map(|c| c.as_f64() * PT_PER_MM)
        .sum::<f64>()
        .max(MIN);
    let scale = if sum > box_.w { box_.w / sum } else { 1.0 };
    let col_w: Vec<f64> = table
        .columns
        .iter()
        .map(|c| (c.as_f64() * PT_PER_MM * scale).max(MIN))
        .collect();
    let columns = col_w.len();
    let total = table.rows.len();

    // Resolve inline dynamic runs once per text leaf before the cell walk
    // (PR2, docs/FORMAT.md §Runs): the placement's row scopes and page cursor
    // feed the same field/expr binding rules a positioned field uses.
    let mut resolved_runs: std::collections::HashMap<String, Vec<rpt_core::TextRun>> =
        std::collections::HashMap::new();
    for row in &table.rows {
        for cell in &row.cells {
            for child in &cell.children {
                if let ResolvedNode::Text {
                    id,
                    runs: Some(runs),
                    ..
                } = child
                {
                    let resolved = crate::render::resolve_runs(
                        runs,
                        Some((state.display_page.saturating_sub(1), state.total_pages)),
                        |run| {
                            let path_value = run
                                .field_path
                                .as_deref()
                                .and_then(|path| resolve_path(path, state.scopes, state.data));
                            let expr_value = run.expr.as_ref().map(|expr| {
                                let input = crate::exprs::ExprInput {
                                    scopes: state.scopes,
                                    rows: state.rows,
                                    row_index: state.row_index,
                                    page: Some(state.display_page),
                                    total_pages: Some(state.total_pages),
                                    groups: &[],
                                    row: None,
                                };
                                state.exprs.eval(&expr.source, state.engine, input)
                            });
                            crate::render::run_value(
                                state.fields,
                                run,
                                id.as_str(),
                                path_value,
                                expr_value,
                                state.required,
                                state.diagnostics,
                            )
                        },
                    );
                    resolved_runs.insert(id.to_string(), resolved);
                }
            }
        }
    }

    // The leaf value of a cell child (the positioned leaf semantics).
    let mut cell_value = |child: &ResolvedNode,
                          diagnostics: &mut Vec<Diagnostic>|
     -> Option<String> {
        let child_id = node_id(child).to_string();
        match child {
            ResolvedNode::Text { text, runs, .. } => {
                if runs.is_some() {
                    None
                } else {
                    Some(text.clone())
                }
            }
            ResolvedNode::Field { path, expr, .. } => {
                if state.engine.total_of_node(&child_id).is_some() {
                    let format = state
                        .engine
                        .total_of_node(&child_id)
                        .and_then(|def| rpt_core::field_format_for(state.fields, &def.field_path))
                        .cloned();
                    return match state.engine.display_value(&child_id, state.scopes, None) {
                        Ok(value) => Some(format_or_raw(format.as_ref(), &value)),
                        Err(message) => {
                            diagnostics.push(
                                Diagnostic::error(codes::TOTAL_FAILED, message)
                                    .at_node(child_id.clone()),
                            );
                            None
                        }
                    };
                }
                if let Some(source) = expr {
                    let input = crate::exprs::ExprInput {
                        scopes: state.scopes,
                        rows: None,
                        row_index: None,
                        page: Some(state.display_page),
                        total_pages: Some(state.total_pages),
                        groups: &[],
                        row: None,
                    };
                    return match state.exprs.eval(source, state.engine, input) {
                        Ok(v) => {
                            if v.is_null() {
                                diagnostics.push(crate::render::missing_expr_diagnostic(&child_id));
                            }
                            Some(value_to_string(&v))
                        }
                        Err(message) => {
                            diagnostics.push(
                                Diagnostic::error(
                                    codes::EXPR_FAILED,
                                    format!("expression of field \"{child_id}\" failed: {message}"),
                                )
                                .at_node(child_id.clone()),
                            );
                            None
                        }
                    };
                }
                match path {
                    Some(path) => {
                        let value = resolve_path(path.as_str(), state.scopes, state.data)
                            .filter(|v| !v.is_null());
                        if value.is_none() {
                            diagnostics.push(crate::render::missing_value_diagnostic(
                                &child_id,
                                path,
                                state.required,
                            ));
                        }
                        value.map(|v| format_or_raw(child_format(state.fields, path).as_ref(), v))
                    }
                    None => {
                        diagnostics.push(
                            Diagnostic::error(
                                codes::FIELD_UNBOUND,
                                format!(
                                    "field \"{child_id}\" has no binding (no fieldPath, no expression)"
                                ),
                            )
                            .at_node(child_id.clone()),
                        );
                        None
                    }
                }
            }
            other => {
                diagnostics.push(
                    Diagnostic::error(
                        codes::TABLE_CELL,
                        format!(
                            "a {} inside a positioned table cell is not supported (cells carry leaf content)",
                            match other {
                                ResolvedNode::Section { .. } => "section",
                                ResolvedNode::Repeat { .. } => "repeat",
                                ResolvedNode::Conditional { .. } => "conditional",
                                _ => "nested construct",
                            }
                        ),
                    )
                    .at_node(node_id(other)),
                );
                None
            }
        }
    };

    // Measure the cells.
    let mut occupied: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    let mut cells: Vec<PositionedCell> = Vec::new();
    for (r, row) in table.rows.iter().enumerate() {
        let mut c = 0usize;
        for cell in &row.cells {
            let cs = (cell.col_span.unwrap_or(1) as usize).max(1);
            let rs = (cell.row_span.unwrap_or(1) as usize).max(1);
            while occupied.contains(&(r, c)) {
                c += 1;
            }
            if c + cs > columns {
                break;
            }
            for dr in 0..rs {
                for dc in 0..cs {
                    occupied.insert((r + dr, c + dc));
                }
            }
            let cell_style = parse_style(cell.style_hints.as_ref(), &Style::default());
            let (bg, borders) = parse_box_paint(cell.style_hints.as_ref());
            let (shadow, radius) = box_tokens(cell.style_hints.as_ref());
            let pad = Edges {
                top: cell_style.padding.top,
                right: cell_style.padding.right,
                bottom: cell_style.padding.bottom,
                left: cell_style.padding.left,
            };
            let d = DEFAULT_CELL_PADDING;
            let x_pad = if pad.left > 0.0 { pad.left } else { d };
            let y_pad = if pad.top > 0.0 { pad.top } else { d };
            let content_w = (col_w[c..c + cs].iter().sum::<f64>()
                - x_pad
                - (if pad.right > 0.0 { pad.right } else { d }))
            .max(MIN);
            // Wrapped paragraphs of the leaf content (PR2, docs/FORMAT.md
            // §Runs): each text leaf contributes its paragraphs; a plain text
            // or field value continues the current paragraph (cell leaves are
            // inline-adjacent) unless it follows an attributed paragraph.
            let mut paragraphs: Vec<ParagraphWords> = Vec::new();
            let mut unsupported = 0usize;
            for child in &cell.children {
                let mut child_paragraphs: Vec<ParagraphWords> = Vec::new();
                match child {
                    ResolvedNode::Text { text, runs, .. } => {
                        if let Some(runs) = runs {
                            let runs = resolved_runs
                                .get(node_id(child))
                                .map(Vec::as_slice)
                                .unwrap_or(runs);
                            let (run_paragraphs, count) = words_from_runs(runs, &cell_style);
                            unsupported += count;
                            child_paragraphs = run_paragraphs;
                        } else {
                            let mut w = Vec::new();
                            for part in split_words(text) {
                                let enc = pdf::encode_winansi(part);
                                unsupported += enc.unsupported;
                                let width = afm::string_width(
                                    cell_style.face(),
                                    &enc.bytes,
                                    cell_style.size,
                                    cell_style.letter_spacing,
                                );
                                w.push(Word::plain(enc.bytes, cell_style.clone(), width));
                            }
                            child_paragraphs.push(ParagraphWords {
                                words: w,
                                metrics: ParagraphMetrics::default(),
                            });
                        }
                    }
                    ResolvedNode::Field { .. } => {
                        if let Some(value) = cell_value(child, state.diagnostics) {
                            let mut w = Vec::new();
                            for part in split_words(&value) {
                                let enc = pdf::encode_winansi(part);
                                unsupported += enc.unsupported;
                                let width = afm::string_width(
                                    cell_style.face(),
                                    &enc.bytes,
                                    cell_style.size,
                                    cell_style.letter_spacing,
                                );
                                w.push(Word::plain(enc.bytes, cell_style.clone(), width));
                            }
                            child_paragraphs.push(ParagraphWords {
                                words: w,
                                metrics: ParagraphMetrics::default(),
                            });
                        }
                    }
                    ResolvedNode::Image { .. } => {
                        // Images inside positioned cells are an unsupported
                        // construct (cells carry text/field leaves).
                        state.diagnostics.push(
                            Diagnostic::error(
                                codes::TABLE_CELL,
                                "an image inside a positioned table cell is not supported (cells carry text/field leaves)",
                            )
                            .at_node(node_id(child)),
                        );
                    }
                    other => {
                        let _ = cell_value(other, state.diagnostics);
                    }
                }
                merge_paragraphs(&mut paragraphs, child_paragraphs);
            }
            if unsupported > 0 {
                state.diagnostics.push(
                    Diagnostic::warning(
                        codes::PDF_GLYPHS,
                        format!(
                            "{count} character(s) have no WinAnsi encoding and were replaced with \"?\" in the PDF output",
                            count = unsupported
                        ),
                    )
                    .at_node(id),
                );
            }
            let laid = layout_paragraph_lines(paragraphs, content_w);
            let mut lines: Vec<Vec<Word>> = Vec::with_capacity(laid.len());
            let mut advances: Vec<f64> = Vec::with_capacity(laid.len());
            let mut baseline_offsets: Vec<f64> = Vec::with_capacity(laid.len());
            let mut line_offsets: Vec<f64> = Vec::with_capacity(laid.len());
            let mut line_avails: Vec<f64> = Vec::with_capacity(laid.len());
            for (line, advance, baseline_offset, offset, avail) in laid {
                lines.push(line);
                advances.push(advance);
                baseline_offsets.push(baseline_offset);
                line_offsets.push(offset);
                line_avails.push(avail);
            }
            let content_h: f64 = advances.iter().sum();
            cells.push(PositionedCell {
                col: c,
                cs,
                rs,
                row: r,
                x_pad,
                y_pad,
                h: content_h + y_pad + (if pad.bottom > 0.0 { pad.bottom } else { d }),
                bg,
                borders,
                shadow,
                radius,
                align: cell_style.align,
                lines,
                baseline_offsets,
                advances,
                line_offsets,
                line_avails,
            });
            c += cs;
        }
    }

    // Row heights (rowSpan deficits grow the last spanned row).
    let mut row_h = vec![0.0_f64; total];
    for cell in &cells {
        if cell.rs == 1 {
            row_h[cell.row] = row_h[cell.row].max(cell.h);
        }
    }
    for cell in &cells {
        if cell.rs > 1 {
            let span: f64 = row_h[cell.row..(cell.row + cell.rs).min(total)]
                .iter()
                .sum();
            if cell.h > span {
                let last = (cell.row + cell.rs - 1).min(total - 1);
                row_h[last] += cell.h - span;
            }
        }
    }

    // Paint rows until the frame bottom clips (an overflow warns once).
    let page_ref = &mut *page;
    let mut y = box_.y;
    let bottom = box_.y + box_.h;
    let mut clipped = false;
    let mut col_x: Vec<f64> = Vec::with_capacity(columns);
    let mut offset = 0.0;
    for w in &col_w {
        col_x.push(offset);
        offset += *w;
    }
    for (r, rh) in row_h.iter().enumerate() {
        let rh = *rh;
        if y + rh > bottom && y > box_.y {
            clipped = true;
            break;
        }
        for cell in cells.iter().filter(|c| c.row == r) {
            let cell_x = box_.x + col_x[cell.col];
            let cell_w = col_w[cell.col..(cell.col + cell.cs).min(columns)]
                .iter()
                .sum::<f64>();
            let cell_h: f64 = row_h[cell.row..(cell.row + cell.rs).min(total)]
                .iter()
                .sum();
            paint_positioned_box(
                page_ref,
                BoxPt {
                    x: cell_x,
                    y,
                    w: cell_w,
                    h: cell_h,
                },
                BoxPaint {
                    bg: cell.bg,
                    sides: &cell.borders,
                    shadow: cell.shadow,
                    radius_mm: cell.radius,
                },
            );
            // Text lines (first fragment of a row span only).
            if cell.row == r {
                let mut ly = y + cell.y_pad;
                for (i, line) in cell.lines.iter().enumerate() {
                    if ly + cell.advances[i] > bottom {
                        clipped = true;
                        break;
                    }
                    let baseline = ly + cell.baseline_offsets[i];
                    let line_width: f64 = line
                        .iter()
                        .enumerate()
                        .map(|(wi, w)| {
                            let space = if wi > 0 { space_width(&w.style) } else { 0.0 };
                            space + w.width
                        })
                        .sum();
                    let mut x = cell_x
                        + cell.x_pad
                        + cell.line_offsets[i]
                        + match cell.align {
                            Align::Left => 0.0,
                            Align::Center => ((cell.line_avails[i] - line_width) / 2.0).max(0.0),
                            Align::Right => (cell.line_avails[i] - line_width).max(0.0),
                        };
                    for (wi, word) in line.iter().enumerate() {
                        if wi > 0 {
                            x += space_width(&word.style);
                        }
                        let s = &word.style;
                        page_ref.foreground.push(Op::Text {
                            face: s.face(),
                            size: s.size,
                            x,
                            y: baseline,
                            bytes: word.bytes.clone(),
                            color: s.color,
                            letter_spacing: s.letter_spacing,
                        });
                        if s.underline {
                            page_ref.foreground.push(Op::Line {
                                x1: x,
                                y1: baseline + 0.1 * s.size,
                                x2: x + word.width,
                                y2: baseline + 0.1 * s.size,
                                width: (0.06 * s.size).max(0.3),
                                color: s.color,
                                dash: None,
                            });
                        }
                        if s.strike {
                            page_ref.foreground.push(Op::Line {
                                x1: x,
                                y1: baseline - 0.25 * s.size,
                                x2: x + word.width,
                                y2: baseline - 0.25 * s.size,
                                width: (0.06 * s.size).max(0.3),
                                color: s.color,
                                dash: None,
                            });
                        }
                        x += word.width;
                    }
                    ly += cell.advances[i];
                }
            }
        }
        y += rh;
    }
    if clipped {
        state.diagnostics.push(
            Diagnostic::warning(
                codes::LAYOUT_OVERFLOW,
                format!(
                    "table \"{id}\" does not fit its frame height in the PDF output; the overflow is clipped"
                ),
            )
            .at_node(id),
        );
    }
}

/// The declared display format of a field path (same resolution rules as
/// `rpt_core::field_format_for`, kept local to avoid an import churn).
fn child_format(fields: &[rpt_core::Field], path: &str) -> Option<rpt_core::FieldFormat> {
    rpt_core::field_format_for(fields, path).cloned()
}

// ---------------------------------------------------------------------------
// Positioned text: Crystal-compatible whitespace, tabs and trailing spaces
// ---------------------------------------------------------------------------
//
// Crystal text objects do not collapse whitespace: a `\t` advances to the
// next tab stop (default 0.25 in = 18 pt) and leading/trailing spaces count
// for wrapping and alignment. The flow/table/HTML word model stays the
// collapsible whitespace model; positioned text (the layout-parity target and
// the PDF painter) uses the token model below.

/// Crystal's default tab stop: 0.25 inch in PDF points.
const TAB_STOP_PT: f64 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PosTokenKind {
    Text,
    Space,
    Tab,
    Break,
}

#[derive(Debug, Clone)]
struct PosToken {
    kind: PosTokenKind,
    bytes: Vec<u8>,
    style: Style,
    width: f64,
}

#[derive(Debug, Clone)]
struct PosParagraph {
    tokens: Vec<PosToken>,
    metrics: ParagraphMetrics,
}

#[derive(Debug, Clone)]
struct PosPiece {
    bytes: Vec<u8>,
    style: Style,
    /// X offset of the piece within its line (points, paragraph-relative).
    x: f64,
    width: f64,
}

#[derive(Debug, Clone)]
struct PosLine {
    pieces: Vec<PosPiece>,
    /// Full line advance including tabs and trailing spaces.
    width: f64,
    advance: f64,
    baseline_offset: f64,
    x_offset: f64,
    line_avail: f64,
}

fn tokenize_positioned(
    text: &str,
    style: &Style,
    out: &mut Vec<PosToken>,
    unsupported: &mut usize,
) {
    let transformed = apply_transform(text, style.transform);
    let mut word = String::new();
    fn flush_word(
        word: &mut String,
        out: &mut Vec<PosToken>,
        style: &Style,
        unsupported: &mut usize,
    ) {
        if word.is_empty() {
            return;
        }
        let enc = pdf::encode_winansi(word);
        *unsupported += enc.unsupported;
        let width = afm::string_width(style.face(), &enc.bytes, style.size, style.letter_spacing);
        out.push(PosToken {
            kind: PosTokenKind::Text,
            bytes: enc.bytes,
            style: style.clone(),
            width,
        });
        word.clear();
    }
    for ch in transformed.chars() {
        match ch {
            '\t' => {
                flush_word(&mut word, out, style, unsupported);
                out.push(PosToken {
                    kind: PosTokenKind::Tab,
                    bytes: Vec::new(),
                    style: style.clone(),
                    width: 0.0,
                });
            }
            ' ' => {
                flush_word(&mut word, out, style, unsupported);
                let enc = pdf::encode_winansi(" ");
                let width =
                    afm::string_width(style.face(), &enc.bytes, style.size, style.letter_spacing);
                out.push(PosToken {
                    kind: PosTokenKind::Space,
                    bytes: enc.bytes,
                    style: style.clone(),
                    width,
                });
            }
            '\n' | '\r' => {
                flush_word(&mut word, out, style, unsupported);
                out.push(PosToken {
                    kind: PosTokenKind::Break,
                    bytes: Vec::new(),
                    style: style.clone(),
                    width: 0.0,
                });
            }
            other => word.push(other),
        }
    }
    flush_word(&mut word, out, style, unsupported);
}

/// Positioned leaf paragraphs: runs when present, otherwise the plain value.
/// Whitespace, tabs and trailing spaces are preserved as tokens.
fn leaf_paragraphs(
    text: Option<&str>,
    runs: Option<&[rpt_core::TextRun]>,
    style: &Style,
) -> (Vec<PosParagraph>, usize) {
    let mut paragraphs: Vec<PosParagraph> = Vec::new();
    let mut tokens: Vec<PosToken> = Vec::new();
    let mut metrics = ParagraphMetrics::default();
    let mut unsupported = 0usize;

    fn flush_paragraph(
        tokens: &mut Vec<PosToken>,
        metrics: &mut ParagraphMetrics,
        paragraphs: &mut Vec<PosParagraph>,
    ) {
        let has_content = tokens.iter().any(|token| token.kind != PosTokenKind::Break);
        if has_content {
            paragraphs.push(PosParagraph {
                tokens: std::mem::take(tokens),
                metrics: *metrics,
            });
        } else {
            tokens.clear();
        }
        *metrics = ParagraphMetrics::default();
    }

    if let Some(runs) = runs {
        for run in runs {
            if run.is_break() {
                flush_paragraph(&mut tokens, &mut metrics, &mut paragraphs);
                continue;
            }
            if tokens.is_empty() && metrics.is_default() {
                metrics = ParagraphMetrics::from_style(run.paragraph.as_ref());
            }
            let mut run_style = merge_run_style(style, run.style.as_ref());
            if let Some(multiple) = metrics.line_height {
                run_style.line_height = multiple;
            }
            if metrics.line_height_abs.is_some() {
                run_style.line_height_abs = metrics.line_height_abs;
            }
            if run.text.is_empty() {
                continue;
            }
            tokenize_positioned(&run.text, &run_style, &mut tokens, &mut unsupported);
            if tokens.iter().any(|token| token.kind == PosTokenKind::Break) {
                let mut current: Vec<PosToken> = Vec::new();
                for token in std::mem::take(&mut tokens) {
                    if token.kind == PosTokenKind::Break {
                        if !current.is_empty() {
                            paragraphs.push(PosParagraph {
                                tokens: std::mem::take(&mut current),
                                metrics,
                            });
                        }
                        metrics = ParagraphMetrics::default();
                    } else {
                        current.push(token);
                    }
                }
                tokens = current;
            }
        }
        flush_paragraph(&mut tokens, &mut metrics, &mut paragraphs);
    } else if let Some(text) = text {
        tokenize_positioned(text, style, &mut tokens, &mut unsupported);
        let mut current: Vec<PosToken> = Vec::new();
        for token in tokens {
            if token.kind == PosTokenKind::Break {
                if !current.is_empty() {
                    paragraphs.push(PosParagraph {
                        tokens: std::mem::take(&mut current),
                        metrics,
                    });
                }
            } else {
                current.push(token);
            }
        }
        if !current.is_empty() {
            paragraphs.push(PosParagraph {
                tokens: current,
                metrics,
            });
        }
    }
    (paragraphs, unsupported)
}

/// Lays positioned paragraphs out into lines: explicit spaces/tabs count for
/// the line width and alignment; wrapping happens before a text token that
/// would overflow the line box.
fn layout_positioned_lines(paragraphs: Vec<PosParagraph>, content_w: f64) -> Vec<PosLine> {
    let mut out: Vec<PosLine> = Vec::new();
    for paragraph in paragraphs {
        let metrics = paragraph.metrics;
        let avail = (content_w - metrics.indent_left - metrics.indent_right).max(MIN);
        let mut pieces: Vec<PosPiece> = Vec::new();
        let mut line_width = 0.0_f64;
        let mut x = 0.0_f64;
        let mut first_line = true;

        let line_avail_for = |first: bool| -> (f64, f64) {
            let shift = if first { metrics.indent_first } else { 0.0 };
            ((avail - shift).max(MIN), metrics.indent_left + shift)
        };

        for token in paragraph.tokens {
            match token.kind {
                PosTokenKind::Break => {
                    if !pieces.is_empty() {
                        let mut advance = 0.0_f64;
                        let mut baseline_offset = 0.0_f64;
                        for piece in &pieces {
                            advance = advance.max(piece.style.line_h());
                            baseline_offset = baseline_offset
                                .max(piece.style.half_leading() + piece.style.ascent());
                        }
                        let (line_avail, x_offset) = line_avail_for(first_line);
                        out.push(PosLine {
                            pieces: std::mem::take(&mut pieces),
                            width: line_width,
                            advance: advance.max(MIN),
                            baseline_offset,
                            x_offset,
                            line_avail,
                        });
                        first_line = false;
                    }
                    line_width = 0.0;
                    x = 0.0;
                }
                PosTokenKind::Tab => {
                    let next_stop = ((x / TAB_STOP_PT).floor() + 1.0) * TAB_STOP_PT;
                    let advance = next_stop - x;
                    line_width += advance;
                    x = next_stop;
                }
                PosTokenKind::Space => {
                    line_width += token.width;
                    x += token.width;
                }
                PosTokenKind::Text => {
                    let (line_avail, _) = line_avail_for(first_line);
                    if !pieces.is_empty() && x + token.width > line_avail {
                        let mut advance = 0.0_f64;
                        let mut baseline_offset = 0.0_f64;
                        for piece in &pieces {
                            advance = advance.max(piece.style.line_h());
                            baseline_offset = baseline_offset
                                .max(piece.style.half_leading() + piece.style.ascent());
                        }
                        let (line_avail, x_offset) = line_avail_for(first_line);
                        out.push(PosLine {
                            pieces: std::mem::take(&mut pieces),
                            width: line_width,
                            advance: advance.max(MIN),
                            baseline_offset,
                            x_offset,
                            line_avail,
                        });
                        first_line = false;
                        line_width = 0.0;
                        x = 0.0;
                    }
                    pieces.push(PosPiece {
                        bytes: token.bytes,
                        style: token.style,
                        x,
                        width: token.width,
                    });
                    line_width += token.width;
                    x += token.width;
                }
            }
        }
        if !pieces.is_empty() {
            let mut advance = 0.0_f64;
            let mut baseline_offset = 0.0_f64;
            for piece in &pieces {
                advance = advance.max(piece.style.line_h());
                baseline_offset =
                    baseline_offset.max(piece.style.half_leading() + piece.style.ascent());
            }
            let (line_avail, x_offset) = line_avail_for(first_line);
            out.push(PosLine {
                pieces,
                width: line_width,
                advance: advance.max(MIN),
                baseline_offset,
                x_offset,
                line_avail,
            });
        }
    }
    out
}

/// The measured content height of a positioned text/field leaf in millimetres
/// (PR3 grow-to-fit, docs/FORMAT.md §Layout behavior tokens): the exact wrap
/// and paragraph metrics the PDF painter uses, so HTML and PDF grow the frame
/// by the same amount.
pub(crate) fn measure_leaf_height_mm(
    text: Option<&str>,
    runs: Option<&[rpt_core::TextRun]>,
    style: Option<&NodeStyle>,
    width_mm: f64,
) -> f64 {
    let style = parse_style(style, &Style::default());
    let (paragraphs, _) = leaf_paragraphs(text, runs, &style);
    let width_pt = (width_mm * PT_PER_MM).max(MIN);
    let lines = layout_positioned_lines(paragraphs, width_pt);
    let total: f64 = lines.iter().map(|line| line.advance).sum();
    total / PT_PER_MM
}

/// One rounded corner as a cubic approximation (kappa of the quarter ellipse).
const CORNER_KAPPA: f64 = 0.552_284_749_830_793_6;

/// Clamp the corner radii to the box half-extents.
fn clamp_radii(w: f64, h: f64, rx: f64, ry: f64) -> (f64, f64) {
    (
        rx.max(0.0).min((w / 2.0).max(0.0)),
        ry.max(0.0).min((h / 2.0).max(0.0)),
    )
}

/// One quarter-ellipse corner: the start point, two control points and the end
/// point (top-based page coordinates).
fn corner_curve(
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    quadrant: usize,
) -> (f64, f64, f64, f64, f64, f64, f64, f64) {
    let k = CORNER_KAPPA;
    match quadrant {
        // top-left: (x, y+ry) → (x+rx, y), center (x+rx, y+ry)
        0 => (
            cx - rx,
            cy,
            cx - rx,
            cy - k * ry,
            cx - k * rx,
            cy - ry,
            cx,
            cy - ry,
        ),
        // top-right: (x+w-rx, y) → (x+w, y+ry), center (x+w-rx, y+ry)
        1 => (
            cx,
            cy - ry,
            cx + k * rx,
            cy - ry,
            cx + rx,
            cy - k * ry,
            cx + rx,
            cy,
        ),
        // bottom-right: (x+w, y+h-ry) → (x+w-rx, y+h), center (x+w-rx, y+h-ry)
        2 => (
            cx + rx,
            cy,
            cx + rx,
            cy + k * ry,
            cx + k * rx,
            cy + ry,
            cx,
            cy + ry,
        ),
        // bottom-left: (x+rx, y+h) → (x, y+h-ry), center (x+rx, y+h-ry)
        _ => (
            cx,
            cy + ry,
            cx - k * rx,
            cy + ry,
            cx - rx,
            cy + k * ry,
            cx - rx,
            cy,
        ),
    }
}

/// The full clockwise rounded-rectangle path (fill). `rx`/`ry` already
/// clamped by the caller.
fn rounded_rect_segments(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> Vec<pdf::PathSeg> {
    let mut segments = Vec::with_capacity(10);
    segments.push(pdf::PathSeg::Move { x: x + rx, y });
    segments.push(pdf::PathSeg::Line { x: x + w - rx, y });
    let (_, _, c1x, c1y, c2x, c2y, ex, ey) = corner_curve(x + w - rx, y + ry, rx, ry, 1);
    segments.push(pdf::PathSeg::Curve {
        c1x,
        c1y,
        c2x,
        c2y,
        x: ex,
        y: ey,
    });
    segments.push(pdf::PathSeg::Line {
        x: x + w,
        y: y + h - ry,
    });
    let (_, _, c1x, c1y, c2x, c2y, ex, ey) = corner_curve(x + w - rx, y + h - ry, rx, ry, 2);
    segments.push(pdf::PathSeg::Curve {
        c1x,
        c1y,
        c2x,
        c2y,
        x: ex,
        y: ey,
    });
    segments.push(pdf::PathSeg::Line {
        x: x + rx,
        y: y + h,
    });
    let (_, _, c1x, c1y, c2x, c2y, ex, ey) = corner_curve(x + rx, y + h - ry, rx, ry, 3);
    segments.push(pdf::PathSeg::Curve {
        c1x,
        c1y,
        c2x,
        c2y,
        x: ex,
        y: ey,
    });
    segments.push(pdf::PathSeg::Line { x, y: y + ry });
    let (_, _, c1x, c1y, c2x, c2y, ex, ey) = corner_curve(x + rx, y + ry, rx, ry, 0);
    segments.push(pdf::PathSeg::Curve {
        c1x,
        c1y,
        c2x,
        c2y,
        x: ex,
        y: ey,
    });
    segments
}

/// One side of a rounded rectangle (0 top, 1 right, 2 bottom, 3 left): the
/// straight segment plus both adjacent quarter arcs. With all four sides
/// present the corner arcs are painted twice (uniform borders render
/// identically; per-side colors paint the later side over the shared corner).
fn rounded_side_segments(
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rx: f64,
    ry: f64,
    side: usize,
) -> Vec<pdf::PathSeg> {
    let mut segments = Vec::new();
    let curve = |quadrant: usize, segments: &mut Vec<pdf::PathSeg>| {
        let (_, _, c1x, c1y, c2x, c2y, ex, ey) = corner_curve(x + rx, y + ry, rx, ry, quadrant);
        segments.push(pdf::PathSeg::Curve {
            c1x,
            c1y,
            c2x,
            c2y,
            x: ex,
            y: ey,
        });
    };
    match side {
        0 => {
            // left arc → top edge → right arc
            segments.push(pdf::PathSeg::Move { x, y: y + ry });
            curve(0, &mut segments);
            segments.push(pdf::PathSeg::Line { x: x + w - rx, y });
            let (_, _, c1x, c1y, c2x, c2y, ex, ey) = corner_curve(x + w - rx, y + ry, rx, ry, 1);
            segments.push(pdf::PathSeg::Curve {
                c1x,
                c1y,
                c2x,
                c2y,
                x: ex,
                y: ey,
            });
        }
        1 => {
            segments.push(pdf::PathSeg::Move { x: x + w - rx, y });
            let (_, _, c1x, c1y, c2x, c2y, ex, ey) = corner_curve(x + w - rx, y + ry, rx, ry, 1);
            segments.push(pdf::PathSeg::Curve {
                c1x,
                c1y,
                c2x,
                c2y,
                x: ex,
                y: ey,
            });
            segments.push(pdf::PathSeg::Line {
                x: x + w,
                y: y + h - ry,
            });
            let (_, _, c1x, c1y, c2x, c2y, ex, ey) =
                corner_curve(x + w - rx, y + h - ry, rx, ry, 2);
            segments.push(pdf::PathSeg::Curve {
                c1x,
                c1y,
                c2x,
                c2y,
                x: ex,
                y: ey,
            });
        }
        2 => {
            segments.push(pdf::PathSeg::Move {
                x: x + w,
                y: y + h - ry,
            });
            let (_, _, c1x, c1y, c2x, c2y, ex, ey) =
                corner_curve(x + w - rx, y + h - ry, rx, ry, 2);
            segments.push(pdf::PathSeg::Curve {
                c1x,
                c1y,
                c2x,
                c2y,
                x: ex,
                y: ey,
            });
            segments.push(pdf::PathSeg::Line {
                x: x + rx,
                y: y + h,
            });
            let (_, _, c1x, c1y, c2x, c2y, ex, ey) = corner_curve(x + rx, y + h - ry, rx, ry, 3);
            segments.push(pdf::PathSeg::Curve {
                c1x,
                c1y,
                c2x,
                c2y,
                x: ex,
                y: ey,
            });
        }
        _ => {
            segments.push(pdf::PathSeg::Move {
                x: x + rx,
                y: y + h,
            });
            let (_, _, c1x, c1y, c2x, c2y, ex, ey) = corner_curve(x + rx, y + h - ry, rx, ry, 3);
            segments.push(pdf::PathSeg::Curve {
                c1x,
                c1y,
                c2x,
                c2y,
                x: ex,
                y: ey,
            });
            segments.push(pdf::PathSeg::Line { x, y: y + ry });
            curve(0, &mut segments);
        }
    }
    segments
}

/// The PR3 paint tokens of a style: drop shadow and corner radius (mm).
fn box_tokens(style: Option<&NodeStyle>) -> (bool, f64) {
    match style {
        Some(style) => (style.drop_shadow(), style.corner_radius_mm()),
        None => (false, 0.0),
    }
}

/// Paint one positioned box (PR3): the drop shadow behind, then the background
/// fill and the per-side borders. A corner radius turns the rect into a rounded
/// path in both the fill and the borders.
fn paint_positioned_box(page: &mut PageContent, box_: BoxPt, paint: BoxPaint<'_>) {
    let BoxPaint {
        bg,
        sides,
        shadow,
        radius_mm,
    } = paint;
    let (rx, ry) = clamp_radii(box_.w, box_.h, radius_mm * PT_PER_MM, radius_mm * PT_PER_MM);
    if shadow {
        let offset = rpt_export_core::css::SHADOW_OFFSET_MM * PT_PER_MM;
        page.background.push(Op::Path(pdf::Path {
            segments: rounded_rect_segments(
                box_.x + offset,
                box_.y + offset,
                box_.w,
                box_.h,
                rx,
                ry,
            ),
            fill: Some(Rgb(0, 0, 0)),
            fill_alpha: Some(rpt_export_core::css::SHADOW_ALPHA),
            stroke: None,
        }));
    }
    if let Some(bg) = bg {
        if rx > 0.0 || ry > 0.0 {
            page.background.push(Op::Path(pdf::Path {
                segments: rounded_rect_segments(box_.x, box_.y, box_.w, box_.h, rx, ry),
                fill: Some(bg),
                fill_alpha: None,
                stroke: None,
            }));
        } else {
            page.background.push(Op::Rect {
                x: box_.x,
                y: box_.y,
                w: box_.w,
                h: box_.h,
                color: bg,
            });
        }
    }
    if rx > 0.0 || ry > 0.0 {
        for (side, border) in sides.iter().enumerate() {
            if let Some(border) = border {
                page.foreground.push(Op::Path(pdf::Path {
                    segments: rounded_side_segments(box_.x, box_.y, box_.w, box_.h, rx, ry, side),
                    fill: None,
                    fill_alpha: None,
                    stroke: Some(pdf::PathStroke {
                        width: border.width.max(0.1),
                        color: border.color,
                        dash: border.dash,
                    }),
                }));
            }
        }
    } else {
        let lines = [
            (sides[0], box_.x, box_.y, box_.x + box_.w, box_.y),
            (
                sides[1],
                box_.x + box_.w,
                box_.y,
                box_.x + box_.w,
                box_.y + box_.h,
            ),
            (
                sides[2],
                box_.x,
                box_.y + box_.h,
                box_.x + box_.w,
                box_.y + box_.h,
            ),
            (sides[3], box_.x, box_.y, box_.x, box_.y + box_.h),
        ];
        for (border, x1, y1, x2, y2) in lines {
            if let Some(b) = border {
                page.foreground.push(Op::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    width: b.width.max(0.1),
                    color: b.color,
                    dash: b.dash,
                });
            }
        }
    }
}

/// Map a content-space point of a rotated positioned leaf onto the page
/// (PR3): 90/270 lay the words out in the swapped box, 180 rotates in place.
fn rotated_point(
    rotation: u16,
    box_x: f64,
    box_y: f64,
    box_w: f64,
    box_h: f64,
    cx: f64,
    cy: f64,
) -> (f64, f64) {
    match rotation % 360 {
        90 => (box_x + cy, box_y + box_h - cx),
        180 => (box_x + box_w - cx, box_y + box_h - cy),
        270 => (box_x + box_w - cy, box_y + cx),
        _ => (box_x + cx, box_y + cy),
    }
}

/// Draw one positioned placement into its page. Reports an overflow warning
/// when leaf text does not fit its frame (clip, never silently drop). Rich
/// runs (D014 / WP9, docs/FORMAT.md §Runs) wrap across run boundaries with
/// their merged styles.
fn draw_positioned_item(
    place: Placement<'_>,
    node: &ResolvedNode,
    hints: Option<&NodeStyle>,
    value: Option<&str>,
    runs: Option<&[rpt_core::TextRun]>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Placement { page, box_ } = place;
    let id = node_id(node).to_string();
    let container = matches!(
        node,
        ResolvedNode::Section { .. }
            | ResolvedNode::Repeat { .. }
            | ResolvedNode::Conditional { .. }
    );
    let (bg, sides) = parse_box_paint(hints);
    let (shadow, radius_mm) = box_tokens(hints);
    // PR3: every positioned box paints its background, shadow and borders —
    // containers and leaves alike (a field's own fill/border is real geometry).
    paint_positioned_box(
        &mut *page,
        box_,
        BoxPaint {
            bg,
            sides: &sides,
            shadow,
            radius_mm,
        },
    );
    if container {
        return;
    }
    // Leaf: wrapped text inside the frame (field value or literal text), or
    // rich runs with per-run styles and paragraph metrics (D014 / WP9 + PR2,
    // docs/FORMAT.md §Runs).
    let style = parse_style(hints, &Style::default());
    let (paragraphs, unsupported) = leaf_paragraphs(value, runs, &style);
    if unsupported > 0 {
        diagnostics.push(
            Diagnostic::warning(
                codes::PDF_GLYPHS,
                format!(
                    "{count} character(s) have no WinAnsi encoding and were replaced with \"?\" in the PDF output",
                    count = unsupported
                ),
            )
            .at_node(id.clone()),
        );
    }
    // PR3 (docs/FORMAT.md §Layout behavior tokens): 90/270 lay the words out
    // in the swapped content box and the point mapping rotates it back onto
    // the frame; 180 rotates in place.
    let rotation = hints.map(NodeStyle::text_rotation_deg).unwrap_or(0);
    let (content_w, content_h) = if matches!(rotation, 90 | 270) {
        (box_.h, box_.w)
    } else {
        (box_.w, box_.h)
    };
    let lines = layout_positioned_lines(paragraphs, content_w);
    // `vAlign` positions the text block inside the frame (top by default).
    let total: f64 = lines.iter().map(|line| line.advance).sum();
    let start_y = match style.v_align {
        VAlign::Top => 0.0,
        VAlign::Middle => ((content_h - total) / 2.0).max(0.0),
        VAlign::Bottom => (content_h - total).max(0.0),
    };
    let mut y = start_y;
    let mut clipped = false;
    for line in lines.iter() {
        if y + line.advance > content_h && y > start_y {
            clipped = true;
            break;
        }
        let align_offset = match style.align {
            Align::Left => 0.0,
            Align::Center => (line.line_avail - line.width) / 2.0,
            Align::Right => line.line_avail - line.width,
        };
        let baseline = y + line.baseline_offset;
        for piece in line.pieces.iter() {
            let x = line.x_offset + align_offset + piece.x;
            let s = &piece.style;
            let (px, py) = rotated_point(rotation, box_.x, box_.y, box_.w, box_.h, x, baseline);
            if rotation == 0 {
                page.foreground.push(Op::Text {
                    face: s.face(),
                    size: s.size,
                    x: px,
                    y: py,
                    bytes: piece.bytes.clone(),
                    color: s.color,
                    letter_spacing: s.letter_spacing,
                });
            } else {
                page.foreground.push(Op::TextRotated {
                    face: s.face(),
                    size: s.size,
                    x: px,
                    y: py,
                    bytes: piece.bytes.clone(),
                    color: s.color,
                    letter_spacing: s.letter_spacing,
                    rotation,
                });
            }
            for (draw, offset) in [(s.underline, 0.1 * s.size), (s.strike, -0.25 * s.size)] {
                if !draw {
                    continue;
                }
                let (x1, y1) = rotated_point(
                    rotation,
                    box_.x,
                    box_.y,
                    box_.w,
                    box_.h,
                    x,
                    baseline + offset,
                );
                let (x2, y2) = rotated_point(
                    rotation,
                    box_.x,
                    box_.y,
                    box_.w,
                    box_.h,
                    x + piece.width,
                    baseline + offset,
                );
                page.foreground.push(Op::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    width: (0.06 * s.size).max(0.3),
                    color: s.color,
                    dash: None,
                });
            }
        }
        y += line.advance;
    }
    if clipped {
        diagnostics.push(
            Diagnostic::warning(
                codes::LAYOUT_OVERFLOW,
                format!(
                    "text \"{id}\" does not fit its frame height in the PDF output; the overflow is clipped",
                    id = node_id(node)
                ),
            )
            .at_node(id),
        );
    }
}

/// One positioned page: `(width_pt, height_pt, content)`.
type PositionedPage = (f64, f64, PageContent);

/// Positioned render output: pages, diagnostics and `(node id, page)` bookmarks.
type PositionedRender = (Vec<PositionedPage>, Vec<Diagnostic>, Vec<(String, usize)>);

/// Positioned document → absolute PDF pages (mm placements × PT_PER_MM).
pub(crate) fn positioned_pages(
    ir: &ProjectIr,
    data: &Value,
    variables: &[rpt_core::v2::VariableDef],
    special: &std::collections::HashMap<String, rpt_core::v2::Node>,
    required: &std::collections::HashSet<String>,
    style_when: &std::collections::HashMap<String, Vec<rpt_core::v2::StyleWhenRule>>,
) -> Result<PositionedRender, RenderError> {
    // One expression engine per positioned render: the paginator evaluated
    // the visibility guards on it (placement time), the PDF backend keeps
    // evaluating the value scripts on the same cursor (D014 / WP7).
    let (doc, engine, mut exprs) =
        crate::positioned::paginate(ir, data, variables, special, style_when);
    let mut diagnostics = doc.diagnostics;
    let m = &ir.page_setup.margins;
    let m_left = m.left.as_f64() * PT_PER_MM;
    let m_top = m.top.as_f64() * PT_PER_MM;
    let (page_w, page_h) = super::page_size_pt(ir);
    let mut pages: Vec<PageContent> = vec![PageContent::default(); doc.page_count];
    // Paint order mirrors sibling semantics: page header stamps, footer stamps,
    // then the body (body on top for overlaps).
    for phase in 0..3 {
        let items: &[crate::positioned::Placed] = match phase {
            0 => &doc.header,
            1 => &doc.footer,
            _ => &doc.body,
        };
        for item in items {
            let Some(frame) = node_frame_of(item) else {
                continue;
            };
            let box_x = m_left + item.x * PT_PER_MM;
            let box_y = m_top + item.y * PT_PER_MM;
            let box_w = (frame.width.as_f64() * PT_PER_MM).max(MIN);
            // PR3 grow-to-fit: the paginator's effective height wins.
            let box_h = item.height.unwrap_or_else(|| frame.height.as_f64()) * PT_PER_MM;
            let node_id_str = node_id(&item.node).to_string();
            // Conditional styles (PR5, docs/FORMAT.md §Conditional styles):
            // evaluate the node's `styleWhen` rules at this placement; the
            // effective style paints the box, text and checkbox below.
            let effective_style = {
                let input = crate::exprs::ExprInput {
                    scopes: &item.scopes,
                    rows: item.rows,
                    row_index: item.row_index,
                    page: Some(item.display_page),
                    total_pages: Some(doc.page_count),
                    groups: &[],
                    row: None,
                };
                crate::exprs::effective_style_hints(
                    &item.node,
                    &mut exprs,
                    &engine,
                    input,
                    &mut diagnostics,
                )
            };
            // Rich runs of a text leaf (D014 / WP9 + PR2, docs/FORMAT.md
            // §Runs): runs carry the styles; inline dynamic runs resolve with
            // the placement's row scopes and print state; `text` stays empty
            // in that shape.
            let runs: Option<Vec<rpt_core::TextRun>> = match &item.node {
                ResolvedNode::Text {
                    runs: Some(runs), ..
                } => Some(crate::render::resolve_runs(
                    runs,
                    Some((item.display_page.saturating_sub(1), doc.page_count)),
                    |run| {
                        let path_value = run
                            .field_path
                            .as_deref()
                            .and_then(|path| resolve_path(path, &item.scopes, data));
                        let expr_value = run.expr.as_ref().map(|expr| {
                            let input = crate::exprs::ExprInput {
                                scopes: &item.scopes,
                                rows: item.rows,
                                row_index: item.row_index,
                                page: Some(item.display_page),
                                total_pages: Some(doc.page_count),
                                groups: &[],
                                row: None,
                            };
                            exprs.eval(&expr.source, &engine, input)
                        });
                        crate::render::run_value(
                            &ir.fields,
                            run,
                            &node_id_str,
                            path_value,
                            expr_value,
                            required,
                            &mut diagnostics,
                        )
                    },
                )),
                _ => None,
            };
            let value: Option<String> = match &item.node {
                ResolvedNode::Text { text, runs, .. } => {
                    if runs.is_some() {
                        None
                    } else {
                        // Body page tokens resolve against the paginator's cursor.
                        Some(substitute_page_tokens(
                            text,
                            item.display_page.saturating_sub(1),
                            doc.page_count,
                        ))
                    }
                }
                ResolvedNode::Field { path, expr, .. }
                    if engine.total_of_node(&node_id_str).is_some() =>
                {
                    // The total's format rides on its field path (WP6).
                    let format = engine
                        .total_of_node(&node_id_str)
                        .and_then(|def| rpt_core::field_format_for(&ir.fields, &def.field_path))
                        .cloned();
                    match engine.display_value(
                        &node_id_str,
                        &item.scopes,
                        Some(item.display_page.saturating_sub(1)),
                    ) {
                        Ok(value) => Some(substitute_page_tokens(
                            &format_or_raw(format.as_ref(), &value),
                            item.display_page.saturating_sub(1),
                            doc.page_count,
                        )),
                        Err(message) => {
                            diagnostics.push(
                                Diagnostic::error(codes::TOTAL_FAILED, message)
                                    .at_node(node_id_str.clone()),
                            );
                            None
                        }
                    }
                }
                ResolvedNode::Field { path, expr, .. } if expr.is_some() => {
                    // D014 / WP5: the data source is the lowered Rhai script —
                    // evaluate on the engine with the page's print state.
                    // Script results render raw: no field format, literal
                    // `{page}` tokens (the print state is the page surface for
                    // scripts).
                    let input = crate::exprs::ExprInput {
                        scopes: &item.scopes,
                        rows: item.rows,
                        row_index: item.row_index,
                        page: Some(item.display_page),
                        total_pages: Some(doc.page_count),
                        groups: &[],
                        row: None,
                    };
                    match exprs.eval(expr.as_deref().expect("guarded above"), &engine, input) {
                        Ok(v) => {
                            if v.is_null() {
                                diagnostics
                                    .push(crate::render::missing_expr_diagnostic(&node_id_str));
                            }
                            Some(value_to_string(&v))
                        }
                        Err(message) => {
                            diagnostics.push(
                                Diagnostic::error(
                                    codes::EXPR_FAILED,
                                    format!(
                                        "expression of field \"{node_id_str}\" failed: {message}"
                                    ),
                                )
                                .at_node(node_id_str.clone()),
                            );
                            None
                        }
                    }
                }
                ResolvedNode::Field { path, format, .. } => match path {
                    Some(path) => {
                        let value = resolve_path(path.as_str(), &item.scopes, data)
                            .filter(|v| !v.is_null());
                        if value.is_none() {
                            diagnostics.push(crate::render::missing_value_diagnostic(
                                &node_id_str,
                                path,
                                required,
                            ));
                        }
                        value.map(|v| {
                            substitute_page_tokens(
                                &format_or_raw(format.as_ref(), v),
                                item.display_page.saturating_sub(1),
                                doc.page_count,
                            )
                        })
                    }
                    None => {
                        diagnostics.push(
                            Diagnostic::error(
                                codes::FIELD_UNBOUND,
                                format!(
                                    "field \"{id}\" has no binding (no fieldPath, no expression)",
                                    id = node_id(&item.node)
                                ),
                            )
                            .at_node(node_id_str.clone()),
                        );
                        None
                    }
                },
                _ => None,
            };
            match &item.node {
                ResolvedNode::Image { id, asset_id, .. } => {
                    // D014 / WP9 (docs/FORMAT.md §Images): contain-fit into the
                    // frame; a placement without data (or an undecodable
                    // encoding) warns and draws nothing.
                    draw_positioned_image(
                        Placement {
                            page: &mut pages[item.page],
                            box_: BoxPt {
                                x: box_x,
                                y: box_y,
                                w: box_w,
                                h: box_h,
                            },
                        },
                        id,
                        asset_id.as_deref(),
                        ir,
                        data,
                        &item.scopes,
                        &mut diagnostics,
                    );
                }
                ResolvedNode::Table { id, table, .. } => {
                    // D014 / WP9 (docs/FORMAT.md §Tables): the grid lays out
                    // inside the frame; rows clip at the frame bottom.
                    draw_positioned_table(
                        Placement {
                            page: &mut pages[item.page],
                            box_: BoxPt {
                                x: box_x,
                                y: box_y,
                                w: box_w,
                                h: box_h,
                            },
                        },
                        id,
                        table,
                        &mut PaintState {
                            display_page: item.display_page,
                            total_pages: doc.page_count,
                            scopes: &item.scopes,
                            rows: item.rows,
                            row_index: item.row_index,
                            data,
                            fields: &ir.fields,
                            engine: &engine,
                            exprs: &mut exprs,
                            required,
                            diagnostics: &mut diagnostics,
                        },
                    );
                }
                ResolvedNode::Checkbox { path, expr, .. } => {
                    // D014 / WP10 (docs/FORMAT.md §Checkbox): the square
                    // centers in the frame box; the check draws only on a true
                    // boolean (evaluated like a field at the item's scope).
                    let checked = match (expr, path) {
                        (Some(source), _) => {
                            let input = crate::exprs::ExprInput {
                                scopes: &item.scopes,
                                rows: item.rows,
                                row_index: item.row_index,
                                page: Some(item.display_page),
                                total_pages: Some(doc.page_count),
                                groups: &[],
                                row: None,
                            };
                            match exprs.eval(source, &engine, input) {
                                Ok(value) => match checkbox_bool(&value) {
                                    Some(b) => b,
                                    None => {
                                        diagnostics.push(
                                            Diagnostic::error(
                                                codes::CHECKBOX_FAILED,
                                                format!(
                                                    "checkbox \"{node_id_str}\" resolved to a non-boolean value"
                                                ),
                                            )
                                            .at_node(node_id_str.clone()),
                                        );
                                        false
                                    }
                                },
                                Err(message) => {
                                    diagnostics.push(
                                        Diagnostic::error(
                                            codes::EXPR_FAILED,
                                            format!(
                                                "expression of checkbox \"{node_id_str}\" failed: {message}"
                                            ),
                                        )
                                        .at_node(node_id_str.clone()),
                                    );
                                    false
                                }
                            }
                        }
                        (None, Some(path)) => {
                            match resolve_path(path.as_str(), &item.scopes, data) {
                                Some(value) => match checkbox_bool(value) {
                                    Some(b) => b,
                                    None => {
                                        diagnostics.push(
                                            Diagnostic::error(
                                                codes::CHECKBOX_FAILED,
                                                format!(
                                                    "checkbox \"{node_id_str}\" is bound to a non-boolean value"
                                                ),
                                            )
                                            .at_node(node_id_str.clone())
                                            .at_field(path.as_str()),
                                        );
                                        false
                                    }
                                },
                                None => {
                                    diagnostics.push(crate::render::missing_value_diagnostic(
                                        &node_id_str,
                                        path,
                                        required,
                                    ));
                                    false
                                }
                            }
                        }
                        _ => {
                            diagnostics.push(
                                Diagnostic::error(
                                    codes::CHECKBOX_FAILED,
                                    format!(
                                        "checkbox \"{node_id_str}\" has no binding (no fieldPath, no expression)"
                                    ),
                                )
                                .at_node(node_id_str.clone()),
                            );
                            false
                        }
                    };
                    let color = parse_style(effective_style.as_ref(), &Style::default()).color;
                    draw_positioned_checkbox(
                        Placement {
                            page: &mut pages[item.page],
                            box_: BoxPt {
                                x: box_x,
                                y: box_y,
                                w: box_w,
                                h: box_h,
                            },
                        },
                        checked,
                        color,
                    );
                }
                ResolvedNode::Barcode {
                    symbology,
                    path,
                    expr,
                    ..
                } => {
                    // D014 / WP10 (docs/FORMAT.md §Barcode): the symbol fills
                    // the frame box (the module grid scales to both extents);
                    // the value must be text — every other outcome warns and
                    // draws nothing (evaluated like a field at the item's
                    // scope).
                    let matrix = crate::render::barcode_value_matrix(
                        &node_id_str,
                        *symbology,
                        path.as_deref(),
                        expr.as_deref(),
                        crate::render::BarcodeState {
                            data,
                            scopes: &item.scopes,
                            rows: item.rows,
                            row_index: item.row_index,
                            page: Some(item.display_page),
                            total_pages: Some(doc.page_count),
                            engine: &engine,
                            exprs: &mut exprs,
                            diagnostics: &mut diagnostics,
                        },
                    );
                    if let Some(m) = matrix {
                        draw_positioned_barcode(
                            &mut pages, item.page, box_x, box_y, box_w, box_h, &m,
                        );
                    }
                }
                ResolvedNode::Crosstab { def, .. } => {
                    // D014 / WP10 (docs/FORMAT.md §Crosstab): the matrix
                    // aggregates over the row source (placement-independent);
                    // the synthesized table fills the frame box with the same
                    // even widths the HTML applies (the draw_positioned_table
                    // machine clips rows at the frame bottom).
                    let matrix = crate::crosstab::crosstab_matrix(
                        ir,
                        data,
                        def,
                        &node_id_str,
                        &mut diagnostics,
                    );
                    let render = crate::crosstab::crosstab_render(
                        &matrix,
                        rpt_core::field_format_for(&ir.fields, &def.measure_path),
                    );
                    let table = crate::crosstab::crosstab_synth_table(&render, box_w, def.grid);
                    draw_positioned_table(
                        Placement {
                            page: &mut pages[item.page],
                            box_: BoxPt {
                                x: box_x,
                                y: box_y,
                                w: box_w,
                                h: box_h,
                            },
                        },
                        &node_id_str,
                        &table,
                        &mut PaintState {
                            display_page: item.display_page,
                            total_pages: doc.page_count,
                            scopes: &item.scopes,
                            rows: item.rows,
                            row_index: item.row_index,
                            data,
                            fields: &ir.fields,
                            engine: &engine,
                            exprs: &mut exprs,
                            required,
                            diagnostics: &mut diagnostics,
                        },
                    );
                }
                ResolvedNode::Chart { def, .. } => {
                    // D014 / WP10 (docs/FORMAT.md §Chart): the points
                    // aggregate over the row source; the pinned geometry
                    // fills the frame box — the same shapes the HTML SVG
                    // carries, translated into page coordinates.
                    let points =
                        crate::chart::chart_points(ir, data, def, &node_id_str, &mut diagnostics);
                    let shapes = crate::chart::chart_shapes(&points, box_w, box_h);
                    draw_positioned_chart(&mut pages, item.page, box_x, box_y, &shapes);
                }
                ResolvedNode::Gauge { def, .. } => {
                    let value = crate::eval::resolve_path(&def.value_path, &item.scopes, data);
                    let value = crate::gauge::gauge_value(def, value);
                    if value.is_none() {
                        diagnostics.push(
                            Diagnostic::error(
                                codes::GAUGE_FAILED,
                                format!(
                                    "gauge \"{node_id_str}\" has no numeric value at {:?}",
                                    def.value_path
                                ),
                            )
                            .at_node(node_id_str.clone())
                            .at_field(def.value_path.as_str()),
                        );
                    }
                    let ops =
                        crate::gauge::gauge_ops(def, value, box_w / PT_PER_MM, box_h / PT_PER_MM);
                    draw_positioned_ops(&mut pages, item.page, box_x, box_y, &ops);
                }
                ResolvedNode::Sparkline { def, .. } => {
                    let chart = crate::sparkline::chart_def_for(def);
                    let points = crate::chart::chart_points(
                        ir,
                        data,
                        &chart,
                        &node_id_str,
                        &mut diagnostics,
                    );
                    let ops = crate::sparkline::sparkline_ops(
                        def,
                        &points,
                        box_w / PT_PER_MM,
                        box_h / PT_PER_MM,
                    );
                    draw_positioned_ops(&mut pages, item.page, box_x, box_y, &ops);
                }
                ResolvedNode::Map { def, .. } => {
                    let regions =
                        crate::map::map_regions(ir, data, def, &node_id_str, &mut diagnostics);
                    let ops =
                        crate::map::map_ops(def, &regions, box_w / PT_PER_MM, box_h / PT_PER_MM);
                    draw_positioned_ops(&mut pages, item.page, box_x, box_y, &ops);
                }
                _ => {
                    draw_positioned_item(
                        Placement {
                            page: &mut pages[item.page],
                            box_: BoxPt {
                                x: box_x,
                                y: box_y,
                                w: box_w,
                                h: box_h,
                            },
                        },
                        &item.node,
                        effective_style.as_ref(),
                        value.as_deref(),
                        runs.as_deref(),
                        &mut diagnostics,
                    );
                }
            }
        }
    }
    diagnostics.extend(exprs.take_variable_diagnostics());
    // D020 / WP41: body sections are the outline entries; their display page
    // is one-based, the PDF page index zero-based.
    let mut bookmarks = Vec::new();
    for item in &doc.body {
        if let ResolvedNode::Section { id, .. } = &item.node {
            bookmarks.push((id.clone(), item.display_page.saturating_sub(1)));
        }
    }
    Ok((
        pages.into_iter().map(|p| (page_w, page_h, p)).collect(),
        diagnostics,
        bookmarks,
    ))
}

fn node_frame_of<'a>(item: &'a crate::positioned::Placed<'_>) -> Option<&'a rpt_core::Frame> {
    match &item.node {
        ResolvedNode::Section { frame, .. }
        | ResolvedNode::Repeat { frame, .. }
        | ResolvedNode::Conditional { frame, .. }
        | ResolvedNode::Text { frame, .. }
        | ResolvedNode::Field { frame, .. }
        | ResolvedNode::Image { frame, .. }
        | ResolvedNode::Table { frame, .. }
        | ResolvedNode::Checkbox { frame, .. }
        | ResolvedNode::Barcode { frame, .. }
        | ResolvedNode::Crosstab { frame, .. }
        | ResolvedNode::Chart { frame, .. }
        | ResolvedNode::Gauge { frame, .. }
        | ResolvedNode::Sparkline { frame, .. }
        | ResolvedNode::Map { frame, .. } => frame.as_ref(),
    }
}

/// The positioned chart draw (D014 / WP10, docs/FORMAT.md §Chart): the
/// pinned geometry fills the frame box — the same shapes the HTML SVG
/// carries, translated into page coordinates.
fn draw_positioned_chart(
    pages: &mut [PageContent],
    page: usize,
    box_x: f64,
    box_y: f64,
    shapes: &crate::chart::ChartShapes,
) {
    let foreground = &mut pages[page].foreground;
    for op in crate::chart::chart_ops(shapes) {
        foreground.push(translate_op(&op, box_x, box_y));
    }
}

/// The CE3 visual kinds (gauge/sparkline/map) draw the same way: one op list
/// translated into the page frame.
fn draw_positioned_ops(pages: &mut [PageContent], page: usize, box_x: f64, box_y: f64, ops: &[Op]) {
    let foreground = &mut pages[page].foreground;
    for op in ops {
        foreground.push(translate_op(op, box_x, box_y));
    }
}

/// The checkbox drawing ops (D014 / WP10, docs/FORMAT.md §Checkbox): the
/// square border as four line segments, the check as a 2-segment path — never
/// a glyph (base-14 fonts print no reliable checkmark). Shared by the flow
/// block placement and the positioned frame draw.
fn draw_checkbox_ops(ops: &mut Vec<Op>, x: f64, y: f64, side: f64, checked: bool, color: Rgb) {
    let w = CHECKBOX_STROKE_PT;
    ops.push(Op::Line {
        x1: x,
        y1: y,
        x2: x + side,
        y2: y,
        width: w,
        color,
        dash: None,
    });
    ops.push(Op::Line {
        x1: x + side,
        y1: y,
        x2: x + side,
        y2: y + side,
        width: w,
        color,
        dash: None,
    });
    ops.push(Op::Line {
        x1: x,
        y1: y + side,
        x2: x + side,
        y2: y + side,
        width: w,
        color,
        dash: None,
    });
    ops.push(Op::Line {
        x1: x,
        y1: y,
        x2: x,
        y2: y + side,
        width: w,
        color,
        dash: None,
    });
    if checked {
        let (ax, ay) = (x + side * 0.25, y + side * 0.5);
        let (bx, by) = (x + side * 0.42, y + side * 0.75);
        let (cx, cy) = (x + side * 0.75, y + side * 0.25);
        ops.push(Op::Line {
            x1: ax,
            y1: ay,
            x2: bx,
            y2: by,
            width: w,
            color,
            dash: None,
        });
        ops.push(Op::Line {
            x1: bx,
            y1: by,
            x2: cx,
            y2: cy,
            width: w,
            color,
            dash: None,
        });
    }
}

/// The positioned barcode draw (D014 / WP10, docs/FORMAT.md §Barcode): the
/// symbol fills the frame box — the module grid scales to both extents, one
/// rect per merged dark run.
fn draw_positioned_barcode(
    pages: &mut [PageContent],
    page: usize,
    box_x: f64,
    box_y: f64,
    box_w: f64,
    box_h: f64,
    matrix: &crate::barcode::BarcodeMatrix,
) {
    let rects =
        crate::barcode::barcode_rect_ops(matrix, box_x, box_y, box_w.max(MIN), box_h.max(MIN));
    let foreground = &mut pages[page].foreground;
    for (x, y, w, h) in rects {
        foreground.push(Op::Rect {
            x,
            y,
            w,
            h,
            color: Rgb(0, 0, 0),
        });
    }
}

/// The positioned checkbox draw (D014 / WP10): the fixed-size square centered
/// in the frame box (the HTML input keeps its intrinsic size too).
fn draw_positioned_checkbox(place: Placement<'_>, checked: bool, color: Rgb) {
    let Placement { page, box_ } = place;
    let side = CHECKBOX_SIDE_PT.min(box_.w.max(MIN)).min(box_.h.max(MIN));
    let x = box_.x + (box_.w - side) / 2.0;
    let y = box_.y + (box_.h - side) / 2.0;
    draw_checkbox_ops(&mut page.foreground, x, y, side, checked, color);
}

fn space_width(style: &Style) -> f64 {
    afm::string_width(style.face(), b" ", style.size, style.letter_spacing)
}

/// Split on collapsible whitespace (HTML white-space: normal). NBSP is a real
/// character, not a separator.
fn split_words(text: &str) -> Vec<&str> {
    text.split([' ', '\t', '\n', '\r', '\u{B}'])
        .filter(|s| !s.is_empty())
        .collect()
}

fn apply_transform(text: &str, transform: Transform) -> String {
    match transform {
        Transform::None => text.to_string(),
        Transform::Upper => text.to_uppercase(),
        Transform::Lower => text.to_lowercase(),
        Transform::Capitalize => text
            .split_whitespace()
            .map(|w| {
                let mut chars = w.chars();
                match chars.next() {
                    Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

// ---------------------------------------------------------------------------
// Flow page-token post-pass (D014 / WP14, docs/FORMAT.md §Page tokens)
// ---------------------------------------------------------------------------

/// Replace the `{page}`/`{pages}` token bytes in every text op of every laid-out
/// flow page. The flow layouter stringifies before paginating (wrapping and page
/// assignment must not depend on page numbers), so the substitution is a
/// post-pass over the laid-out `Op::Text` bytes — it never reflows. The
/// positioned pipeline substitutes at value-render time (WP6) and carries no raw
/// tokens; this pass is flow-only. `draw_margin_boxes` resolves its own tokens.
pub(crate) fn substitute_flow_page_tokens(pages: &mut [PageContent]) {
    let total_bytes = pages.len().to_string().into_bytes();
    for (index, page) in pages.iter_mut().enumerate() {
        let page_bytes = (index + 1).to_string().into_bytes();
        for op in page.background.iter_mut().chain(page.foreground.iter_mut()) {
            if let Op::Text { bytes, .. } = op {
                replace_token_bytes(bytes, b"{pages}", &total_bytes);
                replace_token_bytes(bytes, b"{page}", &page_bytes);
            }
        }
    }
}

/// In-place WinAnsi token replacement. `{pages}` resolves before `{page}`
/// (same order as `render::substitute_page_tokens`); the scan is byte-exact, so
/// tokens inside longer words ("P{page}X") resolve too. Replacement digits are
/// never wider than the token glyphs (≤7 digits vs 6/7 bytes), so a laid-out
/// line never grows past its computed width — the WP14 invariant this pins.
fn replace_token_bytes(bytes: &mut Vec<u8>, token: &[u8], replacement: &[u8]) {
    debug_assert!(replacement.len() <= token.len(), "WP14 width invariant");
    let mut i = 0;
    while i + token.len() <= bytes.len() {
        if &bytes[i..i + token.len()] == token {
            bytes[i..i + replacement.len()].copy_from_slice(replacement);
            bytes.drain(i + replacement.len()..i + token.len());
            i += replacement.len();
        } else {
            i += 1;
        }
    }
}

// ---------------------------------------------------------------------------
// Rich runs (D014 / WP9, docs/FORMAT.md §Runs): run styles merge over the
// node's style (closed grammar — fontFamily/fontSize/bold/italic/underline/
// color); the `"\n"` run is the hard line break.
// ---------------------------------------------------------------------------

/// One run's style overrides merged over the base style.
fn merge_run_style(base: &Style, run: Option<&rpt_core::RunStyle>) -> Style {
    let mut s = base.clone();
    if let Some(r) = run {
        if let Some(f) = r.font_family.as_deref().and_then(parse_family) {
            s.family = f;
        }
        if let Some(b) = r.bold {
            s.bold = b;
        }
        if r.italic == Some(true) {
            s.italic = true;
        }
        if let Some(size) = r.font_size {
            s.size = size.max(0.1);
        }
        if r.underline == Some(true) {
            s.underline = true;
        }
        if r.strike == Some(true) {
            s.strike = true;
        }
        if let Some(spacing) = r.letter_spacing {
            // `letterSpacing` is mm (same unit as styleHints).
            s.letter_spacing = spacing * PT_PER_MM;
        }
        if let Some(c) = r.color.as_deref().and_then(parse_color) {
            s.color = c;
        }
    }
    s
}

/// Paragraphs for a runs list (PR2, docs/FORMAT.md §Runs). The `"\n"` run is
/// the paragraph boundary; the first run after a break owns the next
/// paragraph's metrics. Returns the paragraphs plus the count of characters
/// with no WinAnsi byte (the caller attributes the warning).
fn words_from_runs(runs: &[rpt_core::TextRun], base: &Style) -> (Vec<ParagraphWords>, usize) {
    let mut paragraphs: Vec<ParagraphWords> = Vec::new();
    let mut words: Vec<Word> = Vec::new();
    let mut metrics = ParagraphMetrics::default();
    let mut unsupported = 0usize;
    for run in runs {
        if run.is_break() {
            if !words.is_empty() {
                paragraphs.push(ParagraphWords {
                    words: std::mem::take(&mut words),
                    metrics,
                });
            }
            metrics = ParagraphMetrics::default();
            continue;
        }
        if words.is_empty() {
            metrics = ParagraphMetrics::from_style(run.paragraph.as_ref());
        }
        let mut style = merge_run_style(base, run.style.as_ref());
        if let Some(multiple) = metrics.line_height {
            style.line_height = multiple;
        }
        if metrics.line_height_abs.is_some() {
            style.line_height_abs = metrics.line_height_abs;
        }
        // A dynamic run was resolved to literal text by the caller (the run
        // carries no text otherwise — the HTML path resolves first).
        if run.text.is_empty() {
            continue;
        }
        // `text-transform` inherits into the runs (CSS): the node's casing
        // applies to every run's text.
        let text = apply_transform(&run.text, style.transform);
        for part in split_words(&text) {
            let enc = pdf::encode_winansi(part);
            unsupported += enc.unsupported;
            let width =
                afm::string_width(style.face(), &enc.bytes, style.size, style.letter_spacing);
            words.push(Word::plain(enc.bytes, style.clone(), width));
        }
    }
    if !words.is_empty() {
        paragraphs.push(ParagraphWords { words, metrics });
    }
    (paragraphs, unsupported)
}

/// 1 px at 96 dpi in PDF points (the intrinsic image size convention).
const PT_PER_PX96: f64 = 72.0 / 96.0;

/// Merges one cell child's paragraphs into the cell flow: an unattributed
/// paragraph continues the previous unattributed one (inline-adjacent leaves),
/// while an attributed paragraph starts its own block.
fn merge_paragraphs(target: &mut Vec<ParagraphWords>, incoming: Vec<ParagraphWords>) {
    for paragraph in incoming {
        if paragraph.words.is_empty() {
            continue;
        }
        if paragraph.metrics.is_default()
            && let Some(last) = target.last_mut()
            && last.metrics.is_default()
        {
            last.words.extend(paragraph.words);
            continue;
        }
        target.push(paragraph);
    }
}

/// One laid-out line: the words, its advance, baseline offset, left offset
/// (paragraph left indent + first-line shift) and available width (the
/// paragraph width minus the indents; used by center/right alignment).
type LaidLine = (Vec<Word>, f64, f64, f64, f64);

/// Wraps every paragraph with its own width and metrics (PR2, docs/FORMAT.md
/// §Runs): the left/right indents shrink the line box, the first-line indent
/// shifts (or hangs) the first line. A paragraph without attributes reproduces
/// the historical wrap exactly.
fn layout_paragraph_lines(paragraphs: Vec<ParagraphWords>, content_w: f64) -> Vec<LaidLine> {
    let mut out: Vec<LaidLine> = Vec::new();
    for paragraph in paragraphs {
        if paragraph.words.is_empty() {
            continue;
        }
        let metrics = paragraph.metrics;
        let avail = (content_w - metrics.indent_left - metrics.indent_right).max(MIN);
        for (index, line) in wrap_lines(paragraph.words, avail).into_iter().enumerate() {
            let first = index == 0;
            let shift = if first { metrics.indent_first } else { 0.0 };
            let line_avail = (avail - shift).max(MIN);
            // Line box metrics: height from the tallest inline box, baseline
            // from the deepest ascent (CSS inline layout).
            let mut advance = 0.0_f64;
            let mut baseline_offset = 0.0_f64;
            for word in &line {
                advance = advance.max(word.style.line_h());
                baseline_offset =
                    baseline_offset.max(word.style.half_leading() + word.style.ascent());
            }
            out.push((
                line,
                advance.max(MIN),
                baseline_offset,
                metrics.indent_left + shift,
                line_avail,
            ));
        }
    }
    out
}

/// Greedy word wrap. Words wider than the line are force-broken (a PDF page
/// cannot overflow horizontally). A hard-break word flushes the current line.
fn wrap_lines(words: Vec<Word>, avail: f64) -> Vec<Vec<Word>> {
    let mut lines: Vec<Vec<Word>> = Vec::new();
    let mut current: Vec<Word> = Vec::new();
    let mut current_w = 0.0;
    for word in words {
        if word.hard_break {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                current_w = 0.0;
            }
            continue;
        }
        if word.width > avail {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                current_w = 0.0;
            }
            for chunk in force_break(word, avail) {
                let space = if current.is_empty() {
                    0.0
                } else {
                    space_width(&chunk.style)
                };
                if !current.is_empty() && current_w + space + chunk.width > avail {
                    lines.push(std::mem::take(&mut current));
                    current_w = 0.0;
                }
                current_w += space + chunk.width;
                current.push(chunk);
            }
            continue;
        }
        let space = if current.is_empty() {
            0.0
        } else {
            space_width(&word.style)
        };
        if !current.is_empty() && current_w + space + word.width > avail {
            lines.push(std::mem::take(&mut current));
            current_w = 0.0;
        }
        current_w += space + word.width;
        current.push(word);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn force_break(word: Word, avail: f64) -> Vec<Word> {
    let mut chunks = Vec::new();
    let mut start = 0usize;
    let face = word.style.face();
    while start < word.bytes.len() {
        let mut end = start;
        while end < word.bytes.len() {
            let w = afm::char_width(face, word.bytes[end]) as f64 / 1000.0 * word.style.size
                + word.style.letter_spacing;
            if w > avail && end > start {
                break;
            }
            end += 1;
        }
        if end == start {
            end = start + 1; // single character wider than the line: draw anyway
        }
        let bytes = word.bytes[start..end].to_vec();
        let width = afm::string_width(face, &bytes, word.style.size, word.style.letter_spacing);
        chunks.push(Word::plain(bytes, word.style.clone(), width));
        start = end;
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_bytes_replace_in_place_without_growth() {
        // WP14 width invariant: digits are never wider than the token glyphs,
        // so the byte vector never grows (no laid-out width can be exceeded).
        let mut bytes = b"P{page}X".to_vec();
        replace_token_bytes(&mut bytes, b"{page}", b"1");
        assert_eq!(bytes, b"P1X".to_vec());
        assert!(bytes.len() <= b"P{page}X".len());

        // Adjacent and repeated tokens inside one word (one Op::Text each).
        let mut bytes = b"{page}{pages}".to_vec();
        replace_token_bytes(&mut bytes, b"{pages}", b"12");
        replace_token_bytes(&mut bytes, b"{page}", b"7");
        assert_eq!(bytes, b"712".to_vec());

        // A `{page}` prefix inside a longer literal must not be touched by the
        // `{pages}` pass, and vice versa.
        let mut bytes = b"{pages} e {page}".to_vec();
        replace_token_bytes(&mut bytes, b"{page}", b"3");
        assert_eq!(bytes, b"{pages} e 3".to_vec());
        replace_token_bytes(&mut bytes, b"{pages}", b"9");
        assert_eq!(bytes, b"9 e 3".to_vec());

        // No match: untouched.
        let mut bytes = b"plain text".to_vec();
        replace_token_bytes(&mut bytes, b"{page}", b"1");
        assert_eq!(bytes, b"plain text".to_vec());
    }

    #[test]
    fn flow_page_pass_resolves_every_page_cursor() {
        let mut pages = vec![PageContent::default(); 3];
        for page in pages.iter_mut() {
            page.foreground.push(Op::Text {
                face: Face::TimesRoman,
                size: 12.0,
                x: 0.0,
                y: 0.0,
                bytes: b"Pagina {page} di {pages}".to_vec(),
                color: Rgb(0, 0, 0),
                letter_spacing: 0.0,
            });
        }
        substitute_flow_page_tokens(&mut pages);
        let bytes = |page: usize| -> Vec<u8> {
            match &pages[page].foreground[0] {
                Op::Text { bytes, .. } => bytes.clone(),
                _ => unreachable!("text op"),
            }
        };
        assert_eq!(bytes(0), b"Pagina 1 di 3".to_vec());
        assert_eq!(bytes(1), b"Pagina 2 di 3".to_vec());
        assert_eq!(bytes(2), b"Pagina 3 di 3".to_vec());
    }
}
