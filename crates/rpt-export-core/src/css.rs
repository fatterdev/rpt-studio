//! HTML escaping, styleHints → CSS and the `@page` generator
//! (port of `exporters/core/html.ts`, `styleHints.ts` and `extension/src/ir.ts::pageSetupCss`).

use rpt_core::{
    BorderLineStyle, BorderSide, BreakMode, HAlign, Margins, NodeStyle, PageSetup, PageSize,
    PresetSize, RunStyle, StylePadding, TextRun, TextTransform, VAlign,
};

pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

// styleHints is the closed style struct: every field maps
// to a CSS declaration here, so nothing reads as saved while being dropped.
// `keepWithNext` is canvas/chunker semantics (a wrapper around the pair), not
// a CSS declaration — it is the only field without a mapping, documented in
// docs/FORMAT.md §styleHints.

/// JS `String(number)` semantics: integral floats print without a decimal part.
pub fn js_num(n: &serde_json::Number) -> String {
    if let Some(v) = n.as_f64() {
        return js_f64(v);
    }
    n.to_string()
}

/// Same semantics for a bare `f64` (the struct stores plain floats).
pub fn js_f64(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    format!("{v}")
}

fn border_css(prop: &str, side: &BorderSide) -> String {
    // CSS shows a border only with a style: default solid so a width/color-only
    // declaration never renders as nothing.
    let style = match side.style.unwrap_or(BorderLineStyle::Solid) {
        BorderLineStyle::Solid => "solid",
        BorderLineStyle::Dashed => "dashed",
        BorderLineStyle::Dotted => "dotted",
        BorderLineStyle::Double => "double",
    };
    let mut shorthand = String::new();
    if let Some(width) = side.width {
        shorthand.push_str(&format!("{}pt ", js_f64(width)));
    }
    shorthand.push_str(style);
    if let Some(color) = &side.color {
        shorthand.push_str(&format!(" {color}"));
    }
    format!("{prop}: {shorthand}")
}

fn padding_css(padding: &StylePadding) -> String {
    format!(
        "padding: {}mm {}mm {}mm {}mm",
        js_f64(padding.top.unwrap_or(0.0)),
        js_f64(padding.right.unwrap_or(0.0)),
        js_f64(padding.bottom.unwrap_or(0.0)),
        js_f64(padding.left.unwrap_or(0.0))
    )
}

fn break_css(prop: &str, mode: BreakMode) -> String {
    let value = match mode {
        BreakMode::Page => "page",
        BreakMode::Avoid => "avoid",
    };
    format!("{prop}: {value}")
}

pub fn style_hints_to_css(style: Option<&NodeStyle>) -> String {
    let Some(style) = style else {
        return String::new();
    };
    let mut decls: Vec<String> = Vec::new();
    if let Some(family) = &style.font_family {
        decls.push(format!("font-family: {family}"));
    }
    if let Some(size) = style.font_size {
        decls.push(format!("font-size: {}pt", js_f64(size)));
    }
    if style.bold == Some(true) {
        decls.push("font-weight: 700".to_string());
    }
    if style.italic == Some(true) {
        decls.push("font-style: italic".to_string());
    }
    let mut decorations: Vec<&str> = Vec::new();
    if style.underline == Some(true) {
        decorations.push("underline");
    }
    if style.strike == Some(true) {
        decorations.push("line-through");
    }
    if !decorations.is_empty() {
        decls.push(format!("text-decoration: {}", decorations.join(" ")));
    }
    if let Some(transform) = style.text_transform {
        let value = match transform {
            TextTransform::Uppercase => "uppercase",
            TextTransform::Lowercase => "lowercase",
            TextTransform::Capitalize => "capitalize",
        };
        decls.push(format!("text-transform: {value}"));
    }
    if let Some(align) = style.h_align {
        let value = match align {
            HAlign::Left => "left",
            HAlign::Center => "center",
            HAlign::Right => "right",
            HAlign::Justify => "justify",
        };
        decls.push(format!("text-align: {value}"));
    }
    if let Some(align) = style.v_align {
        let value = match align {
            VAlign::Top => "top",
            VAlign::Middle => "middle",
            VAlign::Bottom => "bottom",
        };
        decls.push(format!("vertical-align: {value}"));
    }
    if let Some(color) = &style.color {
        decls.push(format!("color: {color}"));
    }
    if let Some(background) = &style.background {
        decls.push(format!("background-color: {background}"));
    }
    if let Some(side) = &style.border_top {
        decls.push(border_css("border-top", side));
    }
    if let Some(side) = &style.border_right {
        decls.push(border_css("border-right", side));
    }
    if let Some(side) = &style.border_bottom {
        decls.push(border_css("border-bottom", side));
    }
    if let Some(side) = &style.border_left {
        decls.push(border_css("border-left", side));
    }
    if let Some(padding) = &style.padding {
        decls.push(padding_css(padding));
    }
    if let Some(spacing) = style.letter_spacing {
        decls.push(format!("letter-spacing: {}mm", js_f64(spacing)));
    }
    if let Some(ratio) = style.line_height {
        decls.push(format!("line-height: {}", js_f64(ratio)));
    }
    if let Some(mode) = style.break_before {
        decls.push(break_css("break-before", mode));
    }
    if let Some(mode) = style.break_after {
        decls.push(break_css("break-after", mode));
    }
    decls.join("; ")
}

pub fn style_attr(hints: Option<&NodeStyle>) -> String {
    let css = style_hints_to_css(hints);
    if css.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", escape_html(&css))
    }
}

// Rich runs (D014 / WP9, docs/FORMAT.md §Runs): a run's style rides on a
// `<span>` carrying only the run's own declarations (the node's styleHints
// stay on the block); a `"\n"` run is the line break. The declaration set is
// the closed run grammar — never a wider CSS surface.

fn run_style_to_css(style: &RunStyle) -> String {
    let mut decls: Vec<String> = Vec::new();
    if let Some(family) = &style.font_family {
        decls.push(format!("font-family: {family}"));
    }
    if let Some(size) = style.font_size {
        decls.push(format!("font-size: {}pt", js_f64(size)));
    }
    if style.bold == Some(true) {
        decls.push("font-weight: 700".to_string());
    }
    if style.italic == Some(true) {
        decls.push("font-style: italic".to_string());
    }
    if style.underline == Some(true) {
        decls.push("text-decoration: underline".to_string());
    }
    if let Some(color) = &style.color {
        decls.push(format!("color: {color}"));
    }
    decls.join("; ")
}

/// Rich runs → inline HTML: `"\n"` runs become `<br>`, styled runs get a
/// `<span>`, plain runs emit escaped text. One generator for the runtime, the
/// designer mirror and the four exporters.
pub fn runs_to_html(runs: &[TextRun]) -> String {
    let mut out = String::new();
    for run in runs {
        if run.text == "\n" {
            out.push_str("<br>");
            continue;
        }
        let body = escape_html(&run.text);
        match &run.style {
            Some(style) => {
                let css = run_style_to_css(style);
                if css.is_empty() {
                    out.push_str(&body);
                } else {
                    out.push_str(&format!(
                        "<span style=\"{}\">{}</span>",
                        escape_html(&css),
                        body
                    ));
                }
            }
            None => out.push_str(&body),
        }
    }
    out
}

fn json_quote(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

/// Page-template tokens (FORMAT.md): `{page}` / `{pages}` inside running
/// header/footer templates become `counter(page)` / `counter(pages)` in the
/// `@page` margin boxes; every other segment stays a quoted string (the same
/// split the designer preview applies). Pieces join with a space; a template
/// without tokens is a plain quoted string.
fn margin_box_content(template: &str) -> String {
    let mut rendered: Vec<String> = Vec::new();
    let mut literal = String::new();
    let mut rest = template;
    loop {
        let Some(idx) = rest.find('{') else {
            literal.push_str(rest);
            break;
        };
        literal.push_str(&rest[..idx]);
        rest = &rest[idx..];
        let token = if rest.starts_with("{page}") {
            Some(("{page}", "counter(page)"))
        } else if rest.starts_with("{pages}") {
            Some(("{pages}", "counter(pages)"))
        } else {
            None
        };
        match token {
            Some((tok, counter)) => {
                if !literal.is_empty() {
                    rendered.push(json_quote(&literal));
                    literal.clear();
                }
                rendered.push(counter.to_string());
                rest = &rest[tok.len()..];
            }
            // Not a token: the `{` stays literal text.
            None => {
                literal.push('{');
                rest = &rest[1..];
            }
        }
    }
    if !literal.is_empty() {
        rendered.push(json_quote(&literal));
    }
    if rendered.is_empty() {
        "\"\"".to_string()
    } else {
        rendered.join(" ")
    }
}

pub fn page_setup_css(setup: &PageSetup) -> String {
    let size = match &setup.size {
        PageSize::Preset(preset) => match preset {
            PresetSize::A4 => "A4".to_string(),
            PresetSize::A5 => "A5".to_string(),
            PresetSize::Letter => "Letter".to_string(),
            PresetSize::Legal => "Legal".to_string(),
        },
        PageSize::Custom(custom) => {
            format!(
                "{}mm {}mm",
                js_num(custom.width.as_number()),
                js_num(custom.height.as_number())
            )
        }
    };
    let m: &Margins = &setup.margins;
    let mut css = format!(
        "@page {{\n  size: {size};\n  margin: {}mm {}mm {}mm {}mm;\n",
        js_num(m.top.as_number()),
        js_num(m.right.as_number()),
        js_num(m.bottom.as_number()),
        js_num(m.left.as_number())
    );
    if let Some(header) = &setup.running_header {
        css.push_str(&format!(
            "  @top-center {{ content: {}; font-size: 9pt; color: #444; }}\n",
            margin_box_content(header)
        ));
    }
    if let Some(footer) = &setup.running_footer {
        css.push_str(&format!(
            "  @bottom-center {{ content: {}; font-size: 9pt; color: #444; }}\n",
            margin_box_content(footer)
        ));
    }
    if setup.show_page_numbers == Some(true) {
        css.push_str(
            "  @bottom-right { content: counter(page) \" / \" counter(pages); font-size: 9pt; color: #444; }\n",
        );
    }
    css.push('}');
    css
}
