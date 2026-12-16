//! Strict export pre-validation (D018 / CE5).
//!
//! The exporters never substitute a comment, an empty box or a children-once
//! fallback for a construct they cannot emit. This pass walks the resolved
//! document **before** any file is produced and reports every unsupported
//! construct as a structured [`Diagnostic`] error; `export_document` then
//! returns `ok: false` with no files.
//!
//! The checks mirror the runtime's strict semantics exactly:
//! - a field/checkbox/barcode without a binding is `field.unbound` /
//!   `checkbox.failed` / `barcode.failed`;
//! - a conditional without a condition is `condition.unbound`, an operator
//!   this exporter cannot emit is `condition.operator`;
//! - a repeat without a collection is `repeat.collection`;
//! - an unresolved visibility guard is `visibility.failed`;
//! - an image without resolvable asset data is `image.asset`;
//! - a container inside a table cell is `table.cell` (cells carry leaves).
//!
//! Value absence is not an export concern: the template evaluates values at
//! render time, so a missing optional value stays the target's empty output
//! and a missing required value fails the runtime render (`value.required`).

use rpt_core::diagnostic::{Diagnostic, codes};

use crate::document::ExportDocument;
use crate::resolve::{ResolvedNode, known_condition, node_asset_id, node_id, node_visibility};

/// Runs the strict checks over the document tree (group bands and table cells
/// included) and returns every construct error.
pub fn validate_export(document: &ExportDocument) -> Vec<Diagnostic> {
    let mut diagnostics = document.diagnostics.clone();
    walk(&document.root, document, &mut diagnostics);
    diagnostics
}

fn walk(node: &ResolvedNode, document: &ExportDocument, out: &mut Vec<Diagnostic>) {
    // Visibility guard (docs/FORMAT.md §Visibility): an unresolved guard
    // (`expr: null`) cannot be emitted — the node would stay hidden forever.
    if let Some(visibility) = node_visibility(node)
        && visibility.expr.is_none()
    {
        out.push(
            Diagnostic::error(
                codes::VISIBILITY_FAILED,
                format!(
                    "visibility guard of \"{}\" could not be lowered to Rhai",
                    node_id(node)
                ),
            )
            .at_node(node_id(node)),
        );
    }
    match node {
        ResolvedNode::Section { children, .. }
        | ResolvedNode::Conditional { children, .. }
        | ResolvedNode::Repeat { children, .. } => {
            if let ResolvedNode::Conditional { condition, .. } = node
                && known_condition(condition.as_ref()).is_none()
            {
                out.push(match condition {
                        None => Diagnostic::error(
                            codes::CONDITION_UNBOUND,
                            format!(
                                "condition \"{}\" is unbound (no conditions entry)",
                                node_id(node)
                            ),
                        ),
                        Some(condition) => Diagnostic::error(
                            codes::CONDITION_OPERATOR,
                            format!(
                                "condition \"{}\" uses operator {:?}, which this exporter cannot emit",
                                node_id(node),
                                condition.operator.as_str()
                            ),
                        ),
                    }
                    .at_node(node_id(node)));
            }
            if let ResolvedNode::Repeat {
                collection_path, ..
            } = node
                && collection_path.is_empty()
            {
                out.push(
                    Diagnostic::error(
                        codes::REPEAT_COLLECTION,
                        format!("repeat \"{}\" has no collectionPath", node_id(node)),
                    )
                    .at_node(node_id(node)),
                );
            }
            if let ResolvedNode::Repeat { groups, .. } = node {
                for group in groups {
                    if let Some(header) = &group.header {
                        walk(header, document, out);
                    }
                    if let Some(footer) = &group.footer {
                        walk(footer, document, out);
                    }
                }
            }
            for child in children {
                walk(child, document, out);
            }
        }
        ResolvedNode::Text { .. } => {}
        ResolvedNode::Image { .. } => {
            // No source at all is a missing optional value (the template
            // renders the empty value); a declared source that does not
            // resolve is a construct error.
            if let Some(asset) = node_asset_id(node)
                && !document.assets.contains_key(asset)
            {
                out.push(
                    Diagnostic::error(
                        codes::IMAGE_ASSET,
                        format!(
                            "image \"{}\" references {asset:?}, which carries no asset data",
                            node_id(node)
                        ),
                    )
                    .at_node(node_id(node)),
                );
            }
        }
        ResolvedNode::Table { table, .. } => {
            for row in &table.rows {
                for cell in &row.cells {
                    for child in &cell.children {
                        if matches!(
                            child,
                            ResolvedNode::Section { .. }
                                | ResolvedNode::Repeat { .. }
                                | ResolvedNode::Conditional { .. }
                        ) {
                            out.push(
                                Diagnostic::error(
                                    codes::TABLE_CELL,
                                    format!(
                                        "a container node sits inside a table cell of \"{}\"; cells carry leaf content",
                                        node_id(node)
                                    ),
                                )
                                .at_node(node_id(child)),
                            );
                        }
                        walk(child, document, out);
                    }
                }
            }
        }
        ResolvedNode::Field { path, expr, .. } => {
            let is_total_display = document.totals_by_node.contains_key(node_id(node));
            if !is_total_display && path.is_none() && expr.is_none() {
                out.push(
                    Diagnostic::error(
                        codes::FIELD_UNBOUND,
                        format!(
                            "field \"{}\" has no binding (no fieldPath, no expression)",
                            node_id(node)
                        ),
                    )
                    .at_node(node_id(node)),
                );
            }
        }
        ResolvedNode::Checkbox { path, expr, .. } => {
            if path.is_none() && expr.is_none() {
                out.push(
                    Diagnostic::error(
                        codes::CHECKBOX_FAILED,
                        format!(
                            "checkbox \"{}\" has no binding (no fieldPath, no expression)",
                            node_id(node)
                        ),
                    )
                    .at_node(node_id(node)),
                );
            }
        }
        ResolvedNode::Barcode { path, expr, .. } => {
            if path.is_none() && expr.is_none() {
                out.push(
                    Diagnostic::error(
                        codes::BARCODE_FAILED,
                        format!(
                            "barcode \"{}\" has no binding (no fieldPath, no expression)",
                            node_id(node)
                        ),
                    )
                    .at_node(node_id(node)),
                );
            }
        }
        ResolvedNode::Crosstab { .. }
        | ResolvedNode::Chart { .. }
        | ResolvedNode::Gauge { .. }
        | ResolvedNode::Sparkline { .. }
        | ResolvedNode::Map { .. } => {}
    }
}
