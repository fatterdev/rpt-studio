//! Shared v2 assertion helpers for the importer tests (WP18).
//!
//! The importers now produce `rpt_core::v2::ProjectIr` directly; the v1
//! registries (`bindings`, `repeats`, `visibilities`, `assets`) no longer
//! exist. These helpers project the inline v2 fields back into the query shapes
//! the tests assert on (data sources, repeat specs, visibility guards, image
//! sources, total displays) without reintroducing a v1 document.

#![allow(dead_code)]

use rpt_core::v2;

pub fn validate(ir: &v2::ProjectIr) {
    rpt_core::v2::validate_errors(ir).unwrap_or_else(|errors| panic!("v2 validation: {errors:?}"));
}

pub fn nodes(ir: &v2::ProjectIr) -> Vec<&v2::Node> {
    let mut out = Vec::new();
    ir.document.for_each_node(&mut |node| out.push(node));
    out
}

pub fn node_by_id<'a>(ir: &'a v2::ProjectIr, id: &str) -> Option<&'a v2::Node> {
    nodes(ir).into_iter().find(|node| node.id.as_str() == id)
}

pub fn data_nodes(ir: &v2::ProjectIr) -> Vec<&v2::Node> {
    nodes(ir)
        .into_iter()
        .filter(|node| node.data.is_some())
        .collect()
}

pub fn data_paths(ir: &v2::ProjectIr) -> Vec<&str> {
    nodes(ir)
        .into_iter()
        .filter_map(|node| node.data.as_ref()?.field_path.as_deref())
        .collect()
}

pub fn data_exprs(ir: &v2::ProjectIr) -> Vec<&rpt_core::Expr> {
    nodes(ir)
        .into_iter()
        .filter_map(|node| node.data.as_ref()?.expr.as_ref())
        .collect()
}

pub fn node_data_path<'a>(ir: &'a v2::ProjectIr, id: &str) -> Option<&'a str> {
    node_by_id(ir, id)?.data.as_ref()?.field_path.as_deref()
}

/// The field paths inside one subtree (WP23 group-band assertions): the node
/// itself and every descendant, including nested band subtrees.
pub fn node_data_paths(node: &v2::Node) -> Vec<&str> {
    let mut out = Vec::new();
    node.for_each_node(&mut |n| {
        if let Some(path) = n.data.as_ref().and_then(|d| d.field_path.as_deref()) {
            out.push(path);
        }
    });
    out
}

pub fn node_data_expr<'a>(ir: &'a v2::ProjectIr, id: &str) -> Option<&'a rpt_core::Expr> {
    node_by_id(ir, id)?.data.as_ref()?.expr.as_ref()
}

pub fn repeats(ir: &v2::ProjectIr) -> Vec<&v2::RepeatSpec> {
    nodes(ir)
        .into_iter()
        .filter_map(|node| node.repeat.as_ref())
        .collect()
}

pub fn repeat<'a>(ir: &'a v2::ProjectIr, id: &str) -> Option<&'a v2::RepeatSpec> {
    node_by_id(ir, id)?.repeat.as_ref()
}

pub fn first_repeat(ir: &v2::ProjectIr) -> Option<&v2::RepeatSpec> {
    repeats(ir).into_iter().next()
}

pub fn guards(ir: &v2::ProjectIr) -> Vec<&v2::Node> {
    nodes(ir)
        .into_iter()
        .filter(|node| node.hide_when.is_some())
        .collect()
}

pub fn node_guard<'a>(ir: &'a v2::ProjectIr, id: &str) -> Option<&'a Option<rpt_core::Expr>> {
    node_by_id(ir, id)?.hide_when.as_ref()
}

pub fn image_nodes(ir: &v2::ProjectIr) -> Vec<&v2::Node> {
    nodes(ir)
        .into_iter()
        .filter(|node| node.kind == rpt_core::NodeKind::Image)
        .collect()
}

/// The distinct image sources (the v1 asset registry was deduped by bytes;
/// two placements of the same picture share one data URI).
pub fn image_sources(ir: &v2::ProjectIr) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for node in nodes(ir) {
        if let Some(source) = node
            .image
            .as_ref()
            .and_then(|image| image.source.as_deref())
            && !out.contains(&source)
        {
            out.push(source);
        }
    }
    out
}

pub fn image_source<'a>(ir: &'a v2::ProjectIr, id: &str) -> Option<&'a str> {
    node_by_id(ir, id)?
        .image
        .as_ref()
        .and_then(|image| image.source.as_deref())
}

/// The media type of a `data:` URI source (`image/png` for
/// `data:image/png;base64,…`).
pub fn data_uri_media_type(source: &str) -> Option<&str> {
    source
        .strip_prefix("data:")?
        .split(';')
        .next()
        .filter(|media| !media.is_empty())
}

pub fn total_displays<'a>(ir: &'a v2::ProjectIr, total_id: &str) -> Vec<&'a v2::Node> {
    nodes(ir)
        .into_iter()
        .filter(|node| node.total_id.as_deref() == Some(total_id))
        .collect()
}

/// The `hideWhen` script of the first guarded node matching `id` (the guard
/// itself, `None` for the unlowered marker).
pub fn guard_script<'a>(ir: &'a v2::ProjectIr, id: &str) -> Option<&'a rpt_core::Expr> {
    node_guard(ir, id)?.as_ref()
}
