//! `.rpts` document evaluated against data → laid-out PDF pages (v2).
//!
//! Mirrors `render.rs` (HTML): same evaluation semantics (loop-alias-first
//! resolution, JS truthiness, honest placeholders + warnings — [docs/FORMAT.md]
//! (../../docs/FORMAT.md)), but the output is a flow layout in points instead of
//! HTML. The block model follows the CSS conventions the HTML pipeline relies on
//! (browser defaults: `<p>` margin 1em, adjacent-margin collapsing, inline
//! `field` spans, `@page` margin boxes) so v2 PDF output matches the Paged.js
//! preview as closely as a base-14 engine can.

use crate::afm::{self, Face};
use crate::eval::{compare, js_truthy, resolve_path, Scope};
use crate::pdf::{self, Dash, Op, PageContent, Rgb, PT_PER_MM};
use crate::render::{
    checkbox_bool, format_or_raw, substitute_page_tokens, value_to_string, RenderError,
    RuntimeWarning, WarningCode,
};
use rpt_core::{
    BorderLineStyle, BorderSide, ConditionOperator, HAlign, NodeStyle, PageSize, PresetSize,
    ProjectIr, TextTransform, VAlign,
};
use rpt_export_core::resolve::{
    known_condition, node_id, node_style_hints, node_visibility, ResolvedNode,
};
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
        self.line_height * self.size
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

fn parse_color(s: &str) -> Option<Rgb> {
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
        let parts: Vec<&str> = inner
            .split(|c: char| c == ',' || c == ' ')
            .filter(|p| !p.is_empty())
            .collect();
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
    warnings: Vec<RuntimeWarning>,
    pages: Vec<PageContent>,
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
    pub(crate) fn new(ir: &'a ProjectIr, data: &'a Value) -> Self {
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
        let mut l = Layouter {
            ir,
            data,
            scopes: Vec::new(),
            exprs: crate::exprs::ExprsEngine::new(data),
            totals: crate::totals::TotalEngine::build(ir, data),
            rows: None,
            row_index: None,
            warnings: Vec::new(),
            pages: Vec::new(),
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

    fn warn(&mut self, id: &str, code: WarningCode, message: String) {
        self.warnings.push(RuntimeWarning {
            node_id: id.to_string(),
            code,
            message,
        });
    }

    fn resolve(&self, path: &str) -> Option<&'a Value> {
        resolve_path(path, &self.scopes, self.data)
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
        if let Some(bg) = frame.bg {
            if bottom > top {
                page.background.push(Op::Rect {
                    x: frame.box_x,
                    y: top,
                    w: frame.box_w,
                    h: bottom - top,
                    color: bg,
                });
            }
        }
        if is_last {
            if let Some(b) = frame.border_bottom {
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
        }
        if frame.first_fragment {
            if let Some(b) = frame.border_top {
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

    /// Hand the laid-out pages and collected warnings back to the caller.
    pub(crate) fn into_result(self) -> (Vec<PageContent>, Vec<RuntimeWarning>) {
        (self.pages, self.warnings)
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

    /// The visibility verdict of one flow node (D014 / WP7): the guard script
    /// evaluates truthy → hidden; an unresolved guard or a failed script
    /// hides as well (fail-safe) and warns. The degraded-case honesty surface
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
        };
        let outcome = crate::exprs::visibility_outcome(
            &id,
            Some(visibility),
            &mut self.exprs,
            &self.totals,
            input,
            &mut self.warnings,
        );
        !matches!(outcome, crate::exprs::GuardOutcome::Render)
    }

    fn flow_block(&mut self, node: &ResolvedNode, base: &Style) {
        match node {
            ResolvedNode::Section {
                style_hints,
                children,
                ..
            } => {
                let style = parse_style(style_hints.as_ref(), base);
                self.container(&style, children, base);
            }
            ResolvedNode::Text {
                id,
                text,
                runs,
                style_hints,
                ..
            } => {
                let style = parse_style(style_hints.as_ref(), base);
                let mut box_style = style.clone();
                // `<p>` UA default margin (1em). Margins never come from the
                // style struct (§4 sink: placement lives on `frame`).
                let m = PARAGRAPH_MARGIN_EM * style.size;
                box_style.margin.top = m;
                box_style.margin.bottom = m;
                let (words, unsupported) = match runs {
                    // Rich runs (D014 / WP9, docs/FORMAT.md §Runs): words carry
                    // the merged per-run style; the `"\n"` run breaks the line.
                    Some(runs) => words_from_runs(runs, &style),
                    None => {
                        let transformed = apply_transform(text, style.transform);
                        (self.build_words(id, &transformed, &style), 0)
                    }
                };
                if unsupported > 0 {
                    self.unsupported_count += unsupported;
                    if self.unsupported_node.is_none() {
                        self.unsupported_node = Some(id.clone());
                    }
                }
                self.place_block(id, &box_style, words, style.align);
            }
            ResolvedNode::Image {
                id,
                asset_id,
                style_hints,
                ..
            } => {
                // D014 / WP9 (docs/FORMAT.md §Images): the intrinsic size
                // (96-dpi px → pt) fits the content width; undecodable or
                // missing media warns and draws nothing.
                let style = parse_style(style_hints.as_ref(), base);
                self.place_image(id, asset_id.as_deref(), &style);
            }
            ResolvedNode::Table {
                id,
                table,
                style_hints,
                ..
            } => {
                // D014 / WP9 (docs/FORMAT.md §Tables): the grid lays out rows
                // like blocks (rows break whole between pages).
                let style = parse_style(style_hints.as_ref(), base);
                self.place_table(id, table, &style);
            }
            ResolvedNode::Checkbox {
                id,
                path,
                expr,
                style_hints,
                ..
            } => {
                // D014 / WP10 (docs/FORMAT.md §Checkbox): a fixed-size square
                // control; the 2-segment check draws only on a true boolean.
                let style = parse_style(style_hints.as_ref(), base);
                self.place_checkbox(id, path.as_deref(), expr.as_deref(), &style);
            }
            ResolvedNode::Barcode {
                id,
                symbology,
                path,
                expr,
                style_hints,
                ..
            } => {
                // D014 / WP10 (docs/FORMAT.md §Barcode): the natural-size
                // symbol (module grid × the pinned constants); the value
                // resolves like a field's (expr → engine, path → data) and
                // must be text — anything else warns and draws nothing.
                let style = parse_style(style_hints.as_ref(), base);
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
            ResolvedNode::Repeat {
                id,
                collection_path,
                alias,
                filter,
                style_hints,
                children,
                ..
            } => {
                let style = parse_style(style_hints.as_ref(), base);
                if collection_path.is_empty() {
                    self.warn(
                        id,
                        WarningCode::RepeatWithoutCollection,
                        format!("repeat \"{id}\" has no collectionPath; rendering children once"),
                    );
                    self.container(&style, children, base);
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
                                &mut self.warnings,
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
                        self.warn(
                            id,
                            WarningCode::RepeatWithoutCollection,
                            format!(
                                "repeat \"{id}\" collection {collection_path:?} is not an array in the data; rendering children once"
                            ),
                        );
                        self.container(&style, children, base);
                    }
                }
            }
            ResolvedNode::Conditional {
                id,
                condition,
                style_hints,
                children,
                ..
            } => {
                let known = known_condition(condition.as_ref());
                let Some((path, operator, expected)) = known else {
                    let message = match condition {
                        None => format!(
                            "condition \"{id}\" is unbound (no conditions entry); rendering children once"
                        ),
                        Some(c) => format!(
                            "condition \"{id}\" uses operator {:?} which is not supported here; rendering children once",
                            c.operator.as_str()
                        ),
                    };
                    self.warn(
                        id,
                        match condition {
                            None => WarningCode::UnboundConditional,
                            Some(_) => WarningCode::UnknownOperator,
                        },
                        message,
                    );
                    let style = parse_style(style_hints.as_ref(), base);
                    self.container(&style, children, base);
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
                        self.warn(
                            id,
                            WarningCode::UnboundConditional,
                            format!("condition \"{id}\" compares without a scalar value; rendering children once"),
                        );
                        let style = parse_style(style_hints.as_ref(), base);
                        self.container(&style, children, base);
                        return;
                    }
                    (ConditionOperator::Other(_), _) => unreachable!("filtered by known_condition"),
                };
                if holds {
                    let style = parse_style(style_hints.as_ref(), base);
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
            style_hints,
            ..
        } = node
        else {
            unreachable!()
        };
        let style = parse_style(style_hints.as_ref(), base);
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
            };
            return match self.exprs.eval(source, &self.totals, input) {
                Ok(value) => {
                    inline.push((value_to_string(&value), style, id.to_string()));
                }
                Err(message) => {
                    self.warn(
                        id,
                        WarningCode::ExprFailed,
                        format!("expression of field \"{id}\" failed: {message}"),
                    );
                }
            };
        }
        match path {
            Some(path) => {
                match self.resolve(path) {
                    Some(value) => {
                        // Flow body `{page}`/`{pages}` tokens stay literal: the
                        // margin boxes are the supported page-token surface in
                        // flow documents (docs/FORMAT.md). A declared field
                        // format applies (WP6).
                        let text = format_or_raw(format.as_ref(), value);
                        inline.push((text, style, id.to_string()));
                    }
                    None => {
                        self.warn(
                        id,
                        WarningCode::UnboundField,
                        format!("field \"{id}\" is bound to {path:?} but the data has no value there"),
                    );
                    }
                }
            }
            None => {
                self.warn(
                    id,
                    WarningCode::UnboundField,
                    format!("field \"{id}\" has no bindings entry (no fieldPath)"),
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
        self.place_block(&first_id, &Style::default(), words, base.align);
    }

    /// Place a block of wrapped text (paragraph or anonymous inline block).
    fn place_block(&mut self, node_id: &str, box_style: &Style, words: Vec<Word>, align: Align) {
        if self.unsupported_count > 0 {
            let count = std::mem::take(&mut self.unsupported_count);
            let node = self
                .unsupported_node
                .take()
                .unwrap_or_else(|| node_id.to_string());
            self.warn(
                &node,
                WarningCode::UnsupportedGlyphs,
                format!(
                    "{count} character(s) have no WinAnsi encoding and were replaced with \"?\" in the PDF output"
                ),
            );
        }
        if words.is_empty() {
            // No line boxes (CSS: empty block, height 0) — margins still flow.
            self.pending = self
                .pending
                .max(box_style.margin.top)
                .max(box_style.margin.bottom);
            return;
        }
        let placed_before = self.placed;
        self.open_box(box_style);
        self.layout_words(words, align);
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

    fn layout_words(&mut self, words: Vec<Word>, align: Align) {
        let avail = (self.x1 - self.x0).max(MIN);
        for line in wrap_lines(words, avail) {
            // Line box metrics: height from the tallest inline box, baseline
            // from the deepest ascent (CSS inline layout).
            let mut advance = 0.0_f64;
            let mut baseline_offset = 0.0_f64;
            for word in &line {
                advance = advance.max(word.style.line_h());
                baseline_offset =
                    baseline_offset.max(word.style.half_leading() + word.style.ascent());
            }
            advance = advance.max(MIN);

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
                + match align {
                    Align::Left => 0.0,
                    Align::Center => ((avail - line_width) / 2.0).max(0.0),
                    Align::Right => (avail - line_width).max(0.0),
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
        let bytes = asset_id
            .and_then(|a| self.ir.assets.iter().find(|s| s.id == a))
            .and_then(|s| s.decoded());
        let Some(bytes) = bytes else {
            self.warn(
                id,
                WarningCode::MissingAsset,
                format!("image \"{id}\" carries no resolvable asset data; the box renders empty"),
            );
            return;
        };
        let Ok(image) = crate::images::decode(&bytes) else {
            self.warn(
                id,
                WarningCode::UnsupportedImage,
                format!(
                    "image \"{id}\" could not be embedded in the PDF ({}); the HTML surface renders it",
                    crate::images::decode(&bytes).err().map(|e| e.0).unwrap_or_default()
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
        let key = asset_id.expect("decoded above implies a key").to_string();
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
    /// strictly boolean (every other outcome warns and renders unchecked —
    /// the truth state is never guessed).
    fn checkbox_value(&mut self, id: &str, path: Option<&str>, expr: Option<&str>) -> bool {
        if let Some(source) = expr {
            let input = crate::exprs::ExprInput {
                scopes: &self.scopes,
                rows: self.rows,
                row_index: self.row_index,
                page: None,
                total_pages: None,
            };
            return match self.exprs.eval(source, &self.totals, input) {
                Ok(value) => match checkbox_bool(&value) {
                    Some(b) => b,
                    None => {
                        self.warn(
                            id,
                            WarningCode::CheckboxFailed,
                            format!("checkbox \"{id}\" resolved to a non-boolean value; renders unchecked"),
                        );
                        false
                    }
                },
                Err(message) => {
                    self.warn(
                        id,
                        WarningCode::ExprFailed,
                        format!("expression of checkbox \"{id}\" failed: {message}"),
                    );
                    false
                }
            };
        }
        match path {
            Some(path) => match self.resolve(path) {
                Some(value) => match checkbox_bool(value) {
                    Some(b) => b,
                    None => {
                        self.warn(
                            id,
                            WarningCode::CheckboxFailed,
                            format!("checkbox \"{id}\" is bound to a non-boolean value; renders unchecked"),
                        );
                        false
                    }
                },
                None => {
                    self.warn(
                        id,
                        WarningCode::CheckboxFailed,
                        format!("checkbox \"{id}\" is bound to {path:?} but the data has no value there; renders unchecked"),
                    );
                    false
                }
            },
            None => {
                self.warn(
                    id,
                    WarningCode::CheckboxFailed,
                    format!(
                        "checkbox \"{id}\" has no bindings entry (no fieldPath); renders unchecked"
                    ),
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
            self.data,
            &self.scopes,
            self.rows,
            self.row_index,
            None,
            None,
            &self.totals,
            &mut self.exprs,
            &mut self.warnings,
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
        let mut warnings = std::mem::take(&mut self.warnings);
        let matrix = crate::crosstab::crosstab_matrix(self.ir, self.data, def, id, &mut warnings);
        self.warnings = warnings;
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
        let mut warnings = std::mem::take(&mut self.warnings);
        let points = crate::chart::chart_points(self.ir, self.data, def, id, &mut warnings);
        self.warnings = warnings;
        let w_mm = (self.x1 - self.x0) / PT_PER_MM;
        let h_mm = crate::chart::CHART_FLOW_HEIGHT_MM;
        let shapes = crate::chart::chart_shapes(&points, w_mm, h_mm);
        let h_pt = h_mm * PT_PER_MM;
        // Page break before the chart if it does not fit.
        if self.cursor + h_pt > self.content_bottom() && self.cursor > self.m_top {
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
        let foreground = &mut self.page().foreground;
        for op in crate::chart::chart_ops(&shapes) {
            foreground.push(translate_op(&op, x, y));
        }
        self.cursor += h_pt;
        self.placed += 1;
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
    ) -> (Vec<Op>, Vec<Op>, f64, Vec<RuntimeWarning>) {
        let mut sub = Layouter::new(self.ir, self.data);
        sub.x0 = 0.0;
        sub.x1 = width.max(MIN);
        sub.cursor = 0.0;
        sub.m_top = 0.0;
        sub.m_bottom = 0.0;
        sub.page_h = f64::MAX / 4.0;
        sub.pending = 0.0;
        sub.flow_nodes(children, base);
        let height = (sub.cursor + sub.pending.max(0.0)).max(MIN);
        let (pages, warnings) = sub.into_result();
        let page = &pages[0];
        (
            page.background.clone(),
            page.foreground.clone(),
            height,
            warnings,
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
                let (bg_ops, fg_ops, content_h, warnings) =
                    self.sublayout(&cell.children, &cell_style, content_w);
                for warning in warnings {
                    self.warnings.push(warning);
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
                // (painted on the first fragment only — the honest note).
                if cells
                    .iter()
                    .any(|c| c.rs > 1 && c.row <= r && r < c.row + c.rs - 1)
                    && !span_broken
                {
                    span_broken = true;
                    self.warn(
                        node_id,
                        WarningCode::TableOverflow,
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
            let mut next_offset: Vec<f64> = Vec::new();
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
                WarningCode::TableOverflow,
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
#[allow(clippy::too_many_arguments)]
fn draw_positioned_image(
    pages: &mut [PageContent],
    page: usize,
    box_x: f64,
    box_y: f64,
    box_w: f64,
    box_h: f64,
    id: &str,
    asset_id: Option<&str>,
    ir: &ProjectIr,
    warnings: &mut Vec<RuntimeWarning>,
) {
    let bytes = asset_id
        .and_then(|a| ir.assets.iter().find(|s| s.id == a))
        .and_then(|s| s.decoded());
    let Some(bytes) = bytes else {
        warnings.push(RuntimeWarning {
            node_id: id.to_string(),
            code: WarningCode::MissingAsset,
            message: format!(
                "image \"{id}\" carries no resolvable asset data; the box renders empty"
            ),
        });
        return;
    };
    let Ok(image) = crate::images::decode(&bytes) else {
        warnings.push(RuntimeWarning {
            node_id: id.to_string(),
            code: WarningCode::UnsupportedImage,
            message: format!(
                "image \"{id}\" could not be embedded in the PDF ({}); the HTML surface renders it",
                crate::images::decode(&bytes)
                    .err()
                    .map(|e| e.0)
                    .unwrap_or_default()
            ),
        });
        return;
    };
    let (w_px, h_px) = image.dimensions();
    let intrinsic_w = w_px as f64 * PT_PER_PX96;
    let intrinsic_h = h_px as f64 * PT_PER_PX96;
    let scale = (box_w / intrinsic_w.max(MIN)).min(box_h / intrinsic_h.max(MIN));
    let w = intrinsic_w * scale;
    let h = intrinsic_h * scale;
    pages[page].foreground.push(Op::Image {
        x: box_x + (box_w - w) / 2.0,
        y: box_y + (box_h - h) / 2.0,
        w,
        h,
        image: asset_id.expect("decoded above implies a key").to_string(),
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
    align: Align,
    lines: Vec<Vec<Word>>,
    baseline_offsets: Vec<f64>,
    advances: Vec<f64>,
}

/// Draw one positioned table (D014 / WP9, docs/FORMAT.md §Tables): the grid
/// lays out inside the frame (columns scale down to the frame width when
/// wider); rows measure from their leaf cells and clip at the frame bottom
/// (an overflow warns, a row span past the clip keeps its first fragment
/// only). Cell leaves evaluate like positioned leaves (total/expr/format/
/// path); containers inside a cell warn and skip.
#[allow(clippy::too_many_arguments)]
fn draw_positioned_table(
    pages: &mut [PageContent],
    page: usize,
    box_x: f64,
    box_y: f64,
    box_w: f64,
    box_h: f64,
    id: &str,
    table: &rpt_export_core::resolve::ResolvedTable,
    data: &Value,
    scopes: &[Scope<'_>],
    fields: &[rpt_core::Field],
    engine: &crate::totals::TotalEngine<'_>,
    exprs: &mut crate::exprs::ExprsEngine,
    total_pages: usize,
    warnings: &mut Vec<RuntimeWarning>,
) {
    if table.columns.is_empty() || table.rows.is_empty() {
        return;
    }
    let sum: f64 = table
        .columns
        .iter()
        .map(|c| c.as_f64() * PT_PER_MM)
        .sum::<f64>()
        .max(MIN);
    let scale = if sum > box_w { box_w / sum } else { 1.0 };
    let col_w: Vec<f64> = table
        .columns
        .iter()
        .map(|c| (c.as_f64() * PT_PER_MM * scale).max(MIN))
        .collect();
    let columns = col_w.len();
    let total = table.rows.len();

    // The leaf value of a cell child (the positioned leaf semantics).
    let mut cell_value = |child: &ResolvedNode,
                          warnings: &mut Vec<RuntimeWarning>|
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
                if engine.total_of_node(&child_id).is_some() {
                    let format = engine
                        .total_of_node(&child_id)
                        .and_then(|def| rpt_core::field_format_for(fields, &def.field_path))
                        .cloned();
                    return match engine.display_value(&child_id, scopes, None) {
                        Ok(value) => Some(format_or_raw(format.as_ref(), &value)),
                        Err(message) => {
                            warnings.push(RuntimeWarning {
                                node_id: child_id.clone(),
                                code: WarningCode::UnresolvedTotal,
                                message,
                            });
                            None
                        }
                    };
                }
                if let Some(source) = expr {
                    let input = crate::exprs::ExprInput {
                        scopes,
                        rows: None,
                        row_index: None,
                        page: Some(page + 1),
                        total_pages: Some(total_pages),
                    };
                    return match exprs.eval(source, engine, input) {
                        Ok(v) => Some(value_to_string(&v)),
                        Err(message) => {
                            warnings.push(RuntimeWarning {
                                node_id: child_id.clone(),
                                code: WarningCode::ExprFailed,
                                message: format!(
                                    "expression of field \"{child_id}\" failed: {message}"
                                ),
                            });
                            None
                        }
                    };
                }
                match path {
                    Some(path) => match resolve_path(path.as_str(), scopes, data) {
                        Some(v) => Some(format_or_raw(child_format(fields, path).as_ref(), v)),
                        None => {
                            warnings.push(RuntimeWarning {
                                node_id: child_id.clone(),
                                code: WarningCode::UnboundField,
                                message: format!(
                                    "field \"{child_id}\" is bound to {path:?} but the data has no value there"
                                ),
                            });
                            None
                        }
                    },
                    None => {
                        warnings.push(RuntimeWarning {
                            node_id: child_id.clone(),
                            code: WarningCode::UnboundField,
                            message: format!(
                                "field \"{child_id}\" has no bindings entry (no fieldPath)"
                            ),
                        });
                        None
                    }
                }
            }
            other => {
                warnings.push(RuntimeWarning {
                    node_id: node_id(other).to_string(),
                    code: WarningCode::TableOverflow,
                    message: format!(
                        "a {} inside a positioned table cell does not render (cells carry leaf content)",
                        match other {
                            ResolvedNode::Section { .. } => "section",
                            ResolvedNode::Repeat { .. } => "repeat",
                            ResolvedNode::Conditional { .. } => "conditional",
                            _ => "nested construct",
                        }
                    ),
                });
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
            // Wrapped lines of the leaf content.
            let mut words: Vec<Word> = Vec::new();
            let mut unsupported = 0usize;
            for child in &cell.children {
                match child {
                    ResolvedNode::Text { text, runs, .. } => {
                        if let Some(runs) = runs {
                            let (run_words, count) = words_from_runs(runs, &cell_style);
                            unsupported += count;
                            words.extend(run_words);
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
                            words.extend(w);
                        }
                    }
                    ResolvedNode::Field { .. } => {
                        if let Some(value) = cell_value(child, warnings) {
                            for part in split_words(&value) {
                                let enc = pdf::encode_winansi(part);
                                unsupported += enc.unsupported;
                                let width = afm::string_width(
                                    cell_style.face(),
                                    &enc.bytes,
                                    cell_style.size,
                                    cell_style.letter_spacing,
                                );
                                words.push(Word::plain(enc.bytes, cell_style.clone(), width));
                            }
                        }
                    }
                    ResolvedNode::Image { .. } => {
                        // Images inside positioned cells keep their frame box
                        // only when standalone — inside a cell the leaf draws
                        // as an inline-sized op at the current line; v1 draws
                        // the frame-height box (honest simplification).
                        warnings.push(RuntimeWarning {
                            node_id: node_id(child).to_string(),
                            code: WarningCode::TableOverflow,
                            message: "an image inside a positioned table cell does not render (cells carry text/field leaves)".to_string(),
                        });
                    }
                    other => {
                        let _ = cell_value(other, warnings);
                    }
                }
            }
            if unsupported > 0 {
                warnings.push(RuntimeWarning {
                    node_id: id.to_string(),
                    code: WarningCode::UnsupportedGlyphs,
                    message: format!(
                        "{count} character(s) have no WinAnsi encoding and were replaced with \"?\" in the PDF output",
                        count = unsupported
                    ),
                });
            }
            let lines = wrap_lines(words, content_w);
            let mut advances: Vec<f64> = Vec::with_capacity(lines.len());
            let mut baseline_offsets: Vec<f64> = Vec::with_capacity(lines.len());
            for line in &lines {
                let mut advance = 0.0_f64;
                let mut baseline_offset = 0.0_f64;
                for word in line {
                    advance = advance.max(word.style.line_h());
                    baseline_offset =
                        baseline_offset.max(word.style.half_leading() + word.style.ascent());
                }
                advances.push(advance.max(1.0));
                baseline_offsets.push(baseline_offset);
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
                align: cell_style.align,
                lines,
                baseline_offsets,
                advances,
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
    let page_ref = &mut pages[page];
    let mut y = box_y;
    let bottom = box_y + box_h;
    let mut clipped = false;
    let mut col_x: Vec<f64> = Vec::with_capacity(columns);
    let mut offset = 0.0;
    for w in &col_w {
        col_x.push(offset);
        offset += *w;
    }
    for (r, rh) in row_h.iter().enumerate() {
        let rh = *rh;
        if y + rh > bottom && y > box_y {
            clipped = true;
            break;
        }
        for cell in cells.iter().filter(|c| c.row == r) {
            let cell_x = box_x + col_x[cell.col];
            let cell_w = col_w[cell.col..(cell.col + cell.cs).min(columns)]
                .iter()
                .sum::<f64>();
            let cell_h: f64 = row_h[cell.row..(cell.row + cell.rs).min(total)]
                .iter()
                .sum();
            if let Some(color) = cell.bg {
                page_ref.background.push(Op::Rect {
                    x: cell_x,
                    y,
                    w: cell_w,
                    h: cell_h,
                    color,
                });
            }
            for (side, (x1, y1, x2, y2)) in [
                (0usize, (cell_x, y, cell_x + cell_w, y)),
                (1, (cell_x + cell_w, y, cell_x + cell_w, y + cell_h)),
                (2, (cell_x, y + cell_h, cell_x + cell_w, y + cell_h)),
                (3, (cell_x, y, cell_x, y + cell_h)),
            ] {
                if let Some(b) = &cell.borders[side] {
                    page_ref.foreground.push(Op::Line {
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
                        + match cell.align {
                            Align::Left => 0.0,
                            Align::Center => {
                                ((content_width_of(cell_w, cell.x_pad) - line_width) / 2.0).max(0.0)
                            }
                            Align::Right => {
                                (content_width_of(cell_w, cell.x_pad) - line_width).max(0.0)
                            }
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
        warnings.push(RuntimeWarning {
            node_id: id.to_string(),
            code: WarningCode::PositionedOverflow,
            message: format!(
                "table \"{id}\" does not fit its frame height in the PDF output; the overflow is clipped"
            ),
        });
    }
}

/// The content width of a positioned cell box (frame width minus the default
/// padding the content inset used).
fn content_width_of(cell_w: f64, pad: f64) -> f64 {
    (cell_w - 2.0 * pad).max(MIN)
}

/// The declared display format of a field path (same resolution rules as
/// `rpt_core::field_format_for`, kept local to avoid an import churn).
fn child_format(fields: &[rpt_core::Field], path: &str) -> Option<rpt_core::FieldFormat> {
    rpt_core::field_format_for(fields, path).cloned()
}

/// Draw one positioned placement into its page. Reports an overflow warning
/// when leaf text does not fit its frame (clip, never silently drop). Rich
/// runs (D014 / WP9, docs/FORMAT.md §Runs) wrap across run boundaries with
/// their merged styles.
#[allow(clippy::too_many_arguments)]
fn draw_positioned_item(
    pages: &mut [PageContent],
    page: usize,
    box_x: f64,
    box_y: f64,
    box_w: f64,
    box_h: f64,
    node: &ResolvedNode,
    value: Option<&str>,
    runs: Option<&[rpt_core::TextRun]>,
    warnings: &mut Vec<RuntimeWarning>,
) {
    let hints = node_style_hints(node);
    let id = node_id(node).to_string();
    let container = matches!(
        node,
        ResolvedNode::Section { .. }
            | ResolvedNode::Repeat { .. }
            | ResolvedNode::Conditional { .. }
    );
    let page = &mut pages[page];
    let (bg, sides) = parse_box_paint(hints);
    if container {
        if let Some(color) = bg {
            page.background.push(Op::Rect {
                x: box_x,
                y: box_y,
                w: box_w,
                h: box_h,
                color,
            });
        }
        let lines = [
            (sides[0].clone(), box_x, box_y, box_x + box_w, box_y),
            (
                sides[1].clone(),
                box_x + box_w,
                box_y,
                box_x + box_w,
                box_y + box_h,
            ),
            (
                sides[2].clone(),
                box_x,
                box_y + box_h,
                box_x + box_w,
                box_y + box_h,
            ),
            (sides[3].clone(), box_x, box_y, box_x, box_y + box_h),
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
        return;
    }
    // Leaf: wrapped text inside the frame (field value or literal text), or
    // rich runs with per-run styles (D014 / WP9, docs/FORMAT.md §Runs).
    let style = parse_style(hints, &Style::default());
    let (words, unsupported): (Vec<Word>, usize) = if let Some(runs) = runs {
        words_from_runs(runs, &style)
    } else {
        let Some(text) = value else {
            return;
        };
        let transformed = apply_transform(text, style.transform);
        let mut words: Vec<Word> = Vec::new();
        for part in split_words(&transformed) {
            let enc = pdf::encode_winansi(part);
            if enc.unsupported > 0 {
                warnings.push(RuntimeWarning {
                    node_id: id.clone(),
                    code: WarningCode::UnsupportedGlyphs,
                    message: format!(
                        "{count} character(s) have no WinAnsi encoding and were replaced with \"?\" in the PDF output",
                        count = enc.unsupported
                    ),
                });
            }
            let width =
                afm::string_width(style.face(), &enc.bytes, style.size, style.letter_spacing);
            words.push(Word::plain(enc.bytes, style.clone(), width));
        }
        (words, 0)
    };
    if unsupported > 0 {
        warnings.push(RuntimeWarning {
            node_id: id.clone(),
            code: WarningCode::UnsupportedGlyphs,
            message: format!(
                "{count} character(s) have no WinAnsi encoding and were replaced with \"?\" in the PDF output",
                count = unsupported
            ),
        });
    }
    let lines = wrap_lines(words, box_w);
    let metrics: Vec<(f64, f64)> = lines
        .iter()
        .map(|line| {
            let mut advance = 0.0_f64;
            let mut baseline_offset = 0.0_f64;
            for word in line {
                advance = advance.max(word.style.line_h());
                baseline_offset =
                    baseline_offset.max(word.style.half_leading() + word.style.ascent());
            }
            (advance.max(1.0), baseline_offset)
        })
        .collect();
    // `vAlign` positions the text block inside the frame (top by default).
    let total: f64 = metrics.iter().map(|(advance, _)| advance).sum();
    let start_y = match style.v_align {
        VAlign::Top => box_y,
        VAlign::Middle => (box_y + (box_h - total) / 2.0).max(box_y),
        VAlign::Bottom => (box_y + box_h - total).max(box_y),
    };
    let mut y = start_y;
    let bottom = box_y + box_h;
    let mut clipped = false;
    for (line, &(advance, baseline_offset)) in lines.iter().zip(metrics.iter()) {
        if y + advance > bottom && y > start_y {
            clipped = true;
            break;
        }
        let line_width: f64 = line
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let space = if i > 0 { space_width(&w.style) } else { 0.0 };
                space + w.width
            })
            .sum();
        let mut x = box_x
            + match style.align {
                Align::Left => 0.0,
                Align::Center => ((box_w - line_width) / 2.0).max(0.0),
                Align::Right => (box_w - line_width).max(0.0),
            };
        let baseline = y + baseline_offset;
        for (i, word) in line.iter().enumerate() {
            if i > 0 {
                x += space_width(&word.style);
            }
            let s = &word.style;
            page.foreground.push(Op::Text {
                face: s.face(),
                size: s.size,
                x,
                y: baseline,
                bytes: word.bytes.clone(),
                color: s.color,
                letter_spacing: s.letter_spacing,
            });
            if s.underline {
                page.foreground.push(Op::Line {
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
                page.foreground.push(Op::Line {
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
        y += advance;
    }
    if clipped {
        warnings.push(RuntimeWarning {
            node_id: id,
            code: WarningCode::PositionedOverflow,
            message: format!(
                "text \"{id}\" does not fit its frame height in the PDF output; the overflow is clipped",
                id = node_id(node)
            ),
        });
    }
}

/// Positioned document → absolute PDF pages (mm placements × PT_PER_MM).
pub(crate) fn positioned_pages(
    ir: &ProjectIr,
    data: &Value,
) -> Result<(Vec<(f64, f64, PageContent)>, Vec<RuntimeWarning>), RenderError> {
    // One expression engine per positioned render: the paginator evaluated
    // the visibility guards on it (placement time), the PDF backend keeps
    // evaluating the value scripts on the same cursor (D014 / WP7).
    let (doc, engine, mut exprs) = crate::positioned::paginate(ir, data);
    let mut warnings = doc.warnings;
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
            let box_h = frame.height.as_f64() * PT_PER_MM;
            let node_id_str = node_id(&item.node).to_string();
            // Rich runs of a text leaf (D014 / WP9, docs/FORMAT.md §Runs):
            // runs carry the styles; `text` stays empty in that shape.
            let runs: Option<Vec<rpt_core::TextRun>> = match &item.node {
                ResolvedNode::Text { runs, .. } => runs.clone(),
                _ => None,
            };
            let value: Option<String> = match &item.node {
                ResolvedNode::Text { text, runs, .. } => {
                    if runs.is_some() {
                        None
                    } else {
                        // Body page tokens resolve against the paginator's cursor.
                        Some(substitute_page_tokens(text, item.page, doc.page_count))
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
                    match engine.display_value(&node_id_str, &item.scopes, Some(item.page)) {
                        Ok(value) => Some(substitute_page_tokens(
                            &format_or_raw(format.as_ref(), &value),
                            item.page,
                            doc.page_count,
                        )),
                        Err(message) => {
                            warnings.push(RuntimeWarning {
                                node_id: node_id_str.clone(),
                                code: WarningCode::UnresolvedTotal,
                                message,
                            });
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
                        page: Some(item.page + 1),
                        total_pages: Some(doc.page_count),
                    };
                    match exprs.eval(expr.as_deref().expect("guarded above"), &engine, input) {
                        Ok(v) => Some(value_to_string(&v)),
                        Err(message) => {
                            warnings.push(RuntimeWarning {
                                node_id: node_id_str.clone(),
                                code: WarningCode::ExprFailed,
                                message: format!(
                                    "expression of field \"{node_id_str}\" failed: {message}"
                                ),
                            });
                            None
                        }
                    }
                }
                ResolvedNode::Field { path, format, .. } => match path {
                    Some(path) => match resolve_path(path.as_str(), &item.scopes, data) {
                        Some(v) => Some(substitute_page_tokens(
                            &format_or_raw(format.as_ref(), v),
                            item.page,
                            doc.page_count,
                        )),
                        None => {
                            warnings.push(RuntimeWarning {
                                node_id: node_id_str.clone(),
                                code: WarningCode::UnboundField,
                                message: format!(
                                    "field \"{id}\" is bound to {path:?} but the data has no value there",
                                    id = node_id(&item.node),
                                    path = path
                                ),
                            });
                            None
                        }
                    },
                    None => {
                        warnings.push(RuntimeWarning {
                            node_id: node_id_str.clone(),
                            code: WarningCode::UnboundField,
                            message: format!(
                                "field \"{id}\" has no bindings entry (no fieldPath)",
                                id = node_id(&item.node)
                            ),
                        });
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
                        &mut pages,
                        item.page,
                        box_x,
                        box_y,
                        box_w,
                        box_h,
                        id,
                        asset_id.as_deref(),
                        ir,
                        &mut warnings,
                    );
                }
                ResolvedNode::Table { id, table, .. } => {
                    // D014 / WP9 (docs/FORMAT.md §Tables): the grid lays out
                    // inside the frame; rows clip at the frame bottom.
                    draw_positioned_table(
                        &mut pages,
                        item.page,
                        box_x,
                        box_y,
                        box_w,
                        box_h,
                        id,
                        table,
                        data,
                        &item.scopes,
                        &ir.fields,
                        &engine,
                        &mut exprs,
                        doc.page_count,
                        &mut warnings,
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
                                page: Some(item.page + 1),
                                total_pages: Some(doc.page_count),
                            };
                            match exprs.eval(source, &engine, input) {
                                Ok(value) => match checkbox_bool(&value) {
                                    Some(b) => b,
                                    None => {
                                        warnings.push(RuntimeWarning {
                                            node_id: node_id_str.clone(),
                                            code: WarningCode::CheckboxFailed,
                                            message: format!(
                                                "checkbox \"{node_id_str}\" resolved to a non-boolean value; renders unchecked"
                                            ),
                                        });
                                        false
                                    }
                                },
                                Err(message) => {
                                    warnings.push(RuntimeWarning {
                                        node_id: node_id_str.clone(),
                                        code: WarningCode::ExprFailed,
                                        message: format!(
                                            "expression of checkbox \"{node_id_str}\" failed: {message}"
                                        ),
                                    });
                                    false
                                }
                            }
                        }
                        (None, Some(path)) => {
                            match resolve_path(path.as_str(), &item.scopes, data) {
                                Some(value) => match checkbox_bool(value) {
                                    Some(b) => b,
                                    None => {
                                        warnings.push(RuntimeWarning {
                                            node_id: node_id_str.clone(),
                                            code: WarningCode::CheckboxFailed,
                                            message: format!(
                                                "checkbox \"{node_id_str}\" is bound to a non-boolean value; renders unchecked"
                                            ),
                                        });
                                        false
                                    }
                                },
                                None => {
                                    warnings.push(RuntimeWarning {
                                        node_id: node_id_str.clone(),
                                        code: WarningCode::CheckboxFailed,
                                        message: format!(
                                            "checkbox \"{node_id_str}\" is bound to {path:?} but the data has no value there; renders unchecked"
                                        ),
                                    });
                                    false
                                }
                            }
                        }
                        _ => {
                            warnings.push(RuntimeWarning {
                                node_id: node_id_str.clone(),
                                code: WarningCode::CheckboxFailed,
                                message: format!(
                                    "checkbox \"{node_id_str}\" has no bindings entry (no fieldPath); renders unchecked"
                                ),
                            });
                            false
                        }
                    };
                    let color = parse_style(node_style_hints(&item.node), &Style::default()).color;
                    draw_positioned_checkbox(
                        &mut pages, item.page, box_x, box_y, box_w, box_h, checked, color,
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
                        data,
                        &item.scopes,
                        item.rows,
                        item.row_index,
                        Some(item.page + 1),
                        Some(doc.page_count),
                        &engine,
                        &mut exprs,
                        &mut warnings,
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
                        &mut warnings,
                    );
                    let render = crate::crosstab::crosstab_render(
                        &matrix,
                        rpt_core::field_format_for(&ir.fields, &def.measure_path),
                    );
                    let table = crate::crosstab::crosstab_synth_table(&render, box_w, def.grid);
                    draw_positioned_table(
                        &mut pages,
                        item.page,
                        box_x,
                        box_y,
                        box_w,
                        box_h,
                        &node_id_str,
                        &table,
                        data,
                        &item.scopes,
                        &ir.fields,
                        &engine,
                        &mut exprs,
                        doc.page_count,
                        &mut warnings,
                    );
                }
                ResolvedNode::Chart { def, .. } => {
                    // D014 / WP10 (docs/FORMAT.md §Chart): the points
                    // aggregate over the row source; the pinned geometry
                    // fills the frame box — the same shapes the HTML SVG
                    // carries, translated into page coordinates.
                    let points =
                        crate::chart::chart_points(ir, data, def, &node_id_str, &mut warnings);
                    let shapes = crate::chart::chart_shapes(&points, box_w, box_h);
                    draw_positioned_chart(&mut pages, item.page, box_x, box_y, &shapes);
                }
                _ => {
                    draw_positioned_item(
                        &mut pages,
                        item.page,
                        box_x,
                        box_y,
                        box_w,
                        box_h,
                        &item.node,
                        value.as_deref(),
                        runs.as_deref(),
                        &mut warnings,
                    );
                }
            }
        }
    }
    Ok((
        pages.into_iter().map(|p| (page_w, page_h, p)).collect(),
        warnings,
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
        | ResolvedNode::Chart { frame, .. } => frame.as_ref(),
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
fn draw_positioned_checkbox(
    pages: &mut [PageContent],
    page: usize,
    box_x: f64,
    box_y: f64,
    box_w: f64,
    box_h: f64,
    checked: bool,
    color: Rgb,
) {
    let side = CHECKBOX_SIDE_PT.min(box_w.max(MIN)).min(box_h.max(MIN));
    let x = box_x + (box_w - side) / 2.0;
    let y = box_y + (box_h - side) / 2.0;
    let page = &mut pages[page];
    draw_checkbox_ops(&mut page.foreground, x, y, side, checked, color);
}

fn space_width(style: &Style) -> f64 {
    afm::string_width(style.face(), b" ", style.size, style.letter_spacing)
}

/// Split on collapsible whitespace (HTML white-space: normal). NBSP is a real
/// character, not a separator.
fn split_words(text: &str) -> Vec<&str> {
    text.split(|c: char| c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\u{B}')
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
        if let Some(c) = r.color.as_deref().and_then(parse_color) {
            s.color = c;
        }
    }
    s
}

/// Words for a runs list. Returns the words plus the count of characters
/// with no WinAnsi byte (the caller attributes the warning).
fn words_from_runs(runs: &[rpt_core::TextRun], base: &Style) -> (Vec<Word>, usize) {
    let mut words: Vec<Word> = Vec::new();
    let mut unsupported = 0usize;
    for run in runs {
        if run.text == "\n" {
            words.push(Word {
                bytes: Vec::new(),
                style: base.clone(),
                width: 0.0,
                hard_break: true,
            });
            continue;
        }
        let style = merge_run_style(base, run.style.as_ref());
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
    (words, unsupported)
}

/// 1 px at 96 dpi in PDF points (the intrinsic image size convention).
const PT_PER_PX96: f64 = 72.0 / 96.0;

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
