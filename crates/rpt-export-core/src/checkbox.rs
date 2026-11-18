//! Checkbox emission shared by the exporters and the runtime HTML surfaces
//! (D014 / WP10, docs/FORMAT.md §Checkbox): the native `<input type="checkbox">`
//! with the `checked` slot carrying the target's conditional markup.

use crate::css::escape_html;

/// The bare checkbox input: no class, style or node id of its own — the
/// positioned surface wraps it in the absolute-mm box span (the wrapper owns
/// the placement), flow surfaces use [`checkbox_html`].
pub fn checkbox_input_html(checked_slot: &str) -> String {
    format!("<input type=\"checkbox\" disabled{checked_slot}>")
}

/// The native checkbox input: `checked` is the caller's slot — the target's
/// truthiness conditional over the bound path / engine call (leading space
/// included), or an empty string for an unbound node (honest unchecked box
/// next to the honest placeholder comment).
pub fn checkbox_html(id: &str, style_css: &str, checked_slot: &str) -> String {
    let style = if style_css.trim().is_empty() {
        String::new()
    } else {
        format!(" style=\"{style_css}\"")
    };
    format!(
        "<input type=\"checkbox\" class=\"rs-checkbox\" data-node-id=\"{}\"{style} disabled{checked_slot}>",
        escape_html(id)
    )
}
