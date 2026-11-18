//! Shared HTML builders for the rich kinds (D014):
//! rich-run text (§Runs), image leaves (§Images) and the table grid (§Tables).
//! One generator, many consumers — the runtime HTML pipeline, the designer
//! preview mirror and the four template exporters all emit this exact shape.

use crate::css::{escape_html, js_f64, style_hints_to_css};
use crate::resolve::{node_id, node_visibility, ResolvedNode, ResolvedTable};
use rpt_core::{Asset, ProjectIr};

/// `assets[]` → data URIs keyed by asset id (docs/FORMAT.md §Images): the
/// template surfaces embed the media inline (`data:<mediaType>;base64,…`) so
/// a static template stays self-contained and deterministic.
pub fn asset_data_uris(ir: &ProjectIr) -> std::collections::HashMap<String, String> {
    ir.assets
        .iter()
        .map(|asset: &Asset| {
            (
                asset.id.clone(),
                format!("data:{};base64,{}", asset.media_type, asset.data_base64),
            )
        })
        .collect()
}

/// The `<img>` tag of an image leaf. `Some(uri)` renders the media; `None`
/// (a placement without data, or an asset this consumer cannot resolve)
/// renders the honest comment — the box is real geometry either way.
pub fn image_html(id: &str, uri: Option<&str>, style: &str) -> String {
    let style = if style.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", escape_html(style))
    };
    match uri {
        Some(uri) => format!(
            "<img class=\"rs-image\" data-node-id=\"{}\" src=\"{}\"{}>",
            escape_html(id),
            escape_html(uri),
            style
        ),
        None => format!(
            "<!-- rpt-studio: image \"{id}\" carries no asset data; the box renders empty -->\n<img class=\"rs-image\" data-node-id=\"{}\"{}>",
            escape_html(id),
            style
        ),
    }
}

/// How one cell child becomes HTML. Each consumer binds this to its own leaf
/// renderer so cell fields/expressions/totals speak the same syntax as the
/// surrounding template (and the runtime evaluates the same way it does at
/// body level). `&mut self`: the runtime's renderer evaluates with mutable
/// scope state.
pub trait CellEmit {
    fn cell_child(&mut self, node: &ResolvedNode, out: &mut Vec<String>);
    /// The visibility wrapper for one cell child (D014 / WP7 contract — a
    /// suppressed object never renders, inside cells either): `(open, close)`
    /// around the child's lines. The unresolved guard (`expr: null`) never
    /// reaches this method: `cell_html` emits the hidden comment only.
    fn cell_guard(&mut self, node: &ResolvedNode) -> (String, String);
}

/// The inner HTML of one `<td>`: the cell's children rendered in order, one
/// line each (block content inside the cell, like the flow body). Guards wrap
/// their child (or hide it, unresolved) like body-level nodes.
fn cell_html(emit: &mut dyn CellEmit, children: &[ResolvedNode]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for child in children {
        if let Some(visibility) = node_visibility(child) {
            match &visibility.expr {
                Some(_) => {
                    let (open, close) = emit.cell_guard(child);
                    lines.push(open);
                    emit.cell_child(child, &mut lines);
                    lines.push(close);
                }
                None => lines.push(format!(
                    "<!-- rpt-studio: visibility \"{}\" could not be lowered to Rhai; the object stays hidden -->",
                    escape_html(node_id(child))
                )),
            }
            continue;
        }
        emit.cell_child(child, &mut lines);
    }
    lines.join("\n")
}

/// One cell's `td` attributes: spans (only when they differ from 1) and the
/// cell's own closed style declarations.
fn cell_attrs(
    col_span: Option<u32>,
    row_span: Option<u32>,
    style_hints: Option<&rpt_core::NodeStyle>,
) -> String {
    let mut attrs = String::new();
    if let Some(span) = col_span.filter(|s| *s != 1) {
        attrs.push_str(&format!(" colspan=\"{span}\""));
    }
    if let Some(span) = row_span.filter(|s| *s != 1) {
        attrs.push_str(&format!(" rowspan=\"{span}\""));
    }
    let css = style_hints_to_css(style_hints);
    if !css.is_empty() {
        attrs.push_str(&format!(" style=\"{}\"", escape_html(&css)));
    }
    attrs
}

/// The `<table>` HTML of a table node (docs/FORMAT.md §Tables): a `colgroup`
/// pins the authored column widths in mm; rows and cells carry the authored
/// spans and styles. Cell children render through [`CellEmit`].
pub fn table_html(id: &str, table: &ResolvedTable, emit: &mut dyn CellEmit, style: &str) -> String {
    let mut out = String::new();
    let style = if style.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", escape_html(style))
    };
    out.push_str(&format!(
        "<table class=\"rs-table\" data-node-id=\"{}\"{}>",
        escape_html(id),
        style
    ));
    if !table.columns.is_empty() {
        out.push_str("\n<colgroup>");
        for column in &table.columns {
            out.push_str(&format!(
                "<col style=\"width:{}mm\">",
                js_f64(column.as_f64())
            ));
        }
        out.push_str("</colgroup>");
    }
    for row in &table.rows {
        out.push_str("\n<tr>");
        for cell in &row.cells {
            out.push_str(&format!(
                "\n<td{}>{}</td>",
                cell_attrs(cell.col_span, cell.row_span, cell.style_hints.as_ref()),
                cell_html(emit, &cell.children)
            ));
        }
        out.push_str("\n</tr>");
    }
    out.push_str("\n</table>");
    out
}
