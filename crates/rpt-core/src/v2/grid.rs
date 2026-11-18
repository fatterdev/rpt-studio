//! Grid derivation and parent content boxes (rpts-v2 §7).
//!
//! The grid is a checked projection of `frame`: the same integer formula
//! (`round(W_um × index / N)`) must produce `frame.x`/`frame.width` exactly,
//! at the micrometre quantum. There is no tolerance and no second geometry.
//!
//! [`recompute_grid_frames`] applies the precedence rule: `gridRef` is the
//! authoring intent, so tools recompute `frame.x`/`frame.width` from it on
//! write (a node without `gridRef` keeps its mm-precise geometry).

use std::collections::HashSet;

use crate::v2::{Node, PageSetup, ProjectIr, TableCell, TableDef};
use crate::{units, PageSize, PresetSize};

/// The page content box width in micrometres (page width − left/right
/// margins). Negative when the margins exceed the page.
pub fn page_content_width_um(page: &PageSetup) -> i64 {
    let page_width = match &page.size {
        PageSize::Preset(preset) => preset_width_um(preset),
        PageSize::Custom(size) => units::mm_to_um(size.width.as_f64()),
    };
    page_width
        - units::mm_to_um(page.margins.left.as_f64())
        - units::mm_to_um(page.margins.right.as_f64())
}

/// The page content box height in micrometres (page height − top/bottom
/// margins).
pub fn page_content_height_um(page: &PageSetup) -> i64 {
    let page_height = match &page.size {
        PageSize::Preset(preset) => preset_height_um(preset),
        PageSize::Custom(size) => units::mm_to_um(size.height.as_f64()),
    };
    page_height
        - units::mm_to_um(page.margins.top.as_f64())
        - units::mm_to_um(page.margins.bottom.as_f64())
}

fn preset_width_um(preset: &PresetSize) -> i64 {
    let (width, _) = super::preset_size_mm(preset);
    units::mm_to_um(width)
}

fn preset_height_um(preset: &PresetSize) -> i64 {
    let (_, height) = super::preset_size_mm(preset);
    units::mm_to_um(height)
}

/// The content box width of a node: `frame.width` minus horizontal padding.
/// `None` for a flow node (no frame).
pub fn node_content_width_um(node: &Node) -> Option<i64> {
    let frame = node.frame.as_ref()?;
    let (left, right) = node_padding_um(node);
    Some(units::mm_to_um(frame.width.as_f64()) - left - right)
}

/// The horizontal padding of a node in micrometres (0 when absent).
pub fn node_padding_um(node: &Node) -> (i64, i64) {
    let Some(padding) = node.style_hints.as_ref().and_then(|s| s.padding.as_ref()) else {
        return (0, 0);
    };
    (
        units::mm_to_um(padding.left.unwrap_or(0.0)),
        units::mm_to_um(padding.right.unwrap_or(0.0)),
    )
}

/// The horizontal padding of a table cell in micrometres (0 when absent).
pub fn cell_padding_um(cell: &TableCell) -> (i64, i64) {
    let Some(padding) = cell.style_hints.as_ref().and_then(|s| s.padding.as_ref()) else {
        return (0, 0);
    };
    (
        units::mm_to_um(padding.left.unwrap_or(0.0)),
        units::mm_to_um(padding.right.unwrap_or(0.0)),
    )
}

/// The micrometre-exact derivation of one grid edge:
/// `round(parent_width_um × index / columns)`.
pub fn derive_grid_um(parent_width_um: i64, index: u32, columns: u32) -> i64 {
    debug_assert!(columns > 0, "grid columns must be positive");
    let numerator = parent_width_um as i128 * index as i128;
    let denominator = columns as i128;
    let rounded = if numerator >= 0 {
        (numerator + denominator / 2) / denominator
    } else {
        (numerator - denominator / 2) / denominator
    };
    rounded as i64
}

/// The expected `(x, width)` of a `gridRef` in micrometres.
pub fn expected_grid_frame_um(
    parent_width_um: i64,
    grid_ref: &super::GridRef,
    columns: u32,
) -> (i64, i64) {
    (
        derive_grid_um(parent_width_um, grid_ref.col, columns),
        derive_grid_um(parent_width_um, grid_ref.span, columns),
    )
}

/// Formats a micrometre value as the 3-decimal millimetre text used in
/// validation findings.
pub fn um_text(um: i64) -> String {
    format!("{:.3} mm ({um} µm)", units::um_to_mm(um))
}

/// The content-box width of every table cell (µm), using the same
/// auto-placement as validation: cells advance past occupied slots, a cell
/// that does not fit yields `None`, and the width is the spanned column sum
/// minus the cell padding.
pub fn table_cell_content_widths(table: &TableDef) -> Vec<Vec<Option<i64>>> {
    let column_count = table.columns.len();
    let mut occupied: HashSet<(usize, usize)> = HashSet::new();
    let mut widths = Vec::with_capacity(table.rows.len());
    for (row_index, row) in table.rows.iter().enumerate() {
        let mut column = 0usize;
        let mut row_widths = Vec::with_capacity(row.cells.len());
        for cell in &row.cells {
            let col_span = cell.col_span.unwrap_or(1) as usize;
            let row_span = cell.row_span.unwrap_or(1) as usize;
            if col_span == 0 {
                row_widths.push(None);
                continue;
            }
            while occupied.contains(&(row_index, column)) {
                column += 1;
            }
            let fits = column
                .checked_add(col_span)
                .is_some_and(|end| end <= column_count);
            if !fits {
                row_widths.push(None);
                continue;
            }
            let cell_width_um: i64 = table.columns[column..column + col_span]
                .iter()
                .map(|mm| units::mm_to_um(mm.as_f64()))
                .sum();
            let (pad_left, pad_right) = cell_padding_um(cell);
            row_widths.push(Some(cell_width_um - pad_left - pad_right));
            let row_limit = row_span.min(table.rows.len().saturating_sub(row_index));
            for delta_row in 0..row_limit {
                for delta_col in 0..col_span {
                    occupied.insert((row_index + delta_row, column + delta_col));
                }
            }
            column += col_span;
        }
        widths.push(row_widths);
    }
    widths
}

/// Recomputes `frame.x`/`frame.width` of every node carrying a `gridRef`
/// (rpts-v2 §7 precedence rule) and returns the number of frames changed.
///
/// Parent content widths follow validation exactly: the root's parent is the
/// page content box, nested nodes use `parent.frame.width − padding`, table
/// cell children use the cell content width, and group bands use the repeat
/// box content width. A document without a grid is untouched; a node whose
/// parent width is unknown is left alone (validation reports it loudly).
pub fn recompute_grid_frames(ir: &mut ProjectIr) -> usize {
    let Some(grid) = ir.page_setup.grid.as_ref() else {
        return 0;
    };
    if grid.columns == 0 {
        return 0;
    }
    let columns = grid.columns;
    let root_width = page_content_width_um(&ir.page_setup);
    let mut changed = 0usize;
    recompute_node(&mut ir.document, Some(root_width), columns, &mut changed);
    changed
}

fn recompute_node(
    node: &mut Node,
    parent_width_um: Option<i64>,
    columns: u32,
    changed: &mut usize,
) {
    if let (Some(grid_ref), Some(parent_width)) = (node.grid_ref, parent_width_um) {
        if parent_width >= 0 {
            let (x_um, width_um) = expected_grid_frame_um(parent_width, &grid_ref, columns);
            if let Some(frame) = node.frame.as_mut() {
                let current_x_um = units::mm_to_um(frame.x.as_f64());
                let current_width_um = units::mm_to_um(frame.width.as_f64());
                if current_x_um != x_um || current_width_um != width_um {
                    if let (Some(x), Some(width)) =
                        (units::mm_signed_from_um(x_um), units::mm_from_um(width_um))
                    {
                        frame.x = x;
                        frame.width = width;
                        *changed += 1;
                    }
                }
            }
        }
    }

    let content_width = node_content_width_um(node);
    if let Some(children) = node.children.as_mut() {
        for child in children {
            recompute_node(child, content_width, columns, changed);
        }
    }
    if let Some(table) = node.table.as_mut() {
        let cell_widths = table_cell_content_widths(table);
        for (row_index, row) in table.rows.iter_mut().enumerate() {
            for (cell_index, cell) in row.cells.iter_mut().enumerate() {
                let width = cell_widths
                    .get(row_index)
                    .and_then(|row| row.get(cell_index))
                    .copied()
                    .flatten();
                for child in &mut cell.children {
                    recompute_node(child, width, columns, changed);
                }
            }
        }
    }
    if let Some(repeat) = node.repeat.as_mut() {
        for group in &mut repeat.groups {
            if let Some(header) = group.header.as_mut() {
                recompute_node(header, content_width, columns, changed);
            }
            if let Some(footer) = group.footer.as_mut() {
                recompute_node(footer, content_width, columns, changed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v2::ProjectIr;
    use serde_json::json;

    fn document(nodes: serde_json::Value) -> ProjectIr {
        let value = json!({
            "schemaVersion": "2",
            "layout": "positioned",
            "meta": { "name": "Grid" },
            "pageSetup": {
                "size": "A4",
                "margins": { "top": 20, "right": 20, "bottom": 20, "left": 20 },
                "grid": { "columns": 12 }
            },
            "fields": [],
            "dataSources": [],
            "document": {
                "id": "root",
                "kind": "section",
                "frame": { "x": 0, "y": 0, "width": 170, "height": 257 },
                "children": nodes
            },
            "totals": [],
            "losses": [],
            "decisions": []
        });
        // The recompute operates on stale frames by design: parse the model
        // directly, without the coherence validation the reader runs.
        serde_json::from_value(value).expect("fixture parses")
    }

    #[test]
    fn recompute_uses_the_micrometre_formula() {
        // A4 (210 mm) − 20/20 margins = 170 mm content box. 170 mm / 12:
        // col 0 → 0, col 3 → 42.5 mm, span 6 → 85 mm.
        let mut ir = document(json!([
            {
                "id": "box",
                "kind": "text",
                "text": "x",
                "frame": { "x": 1, "y": 0, "width": 2, "height": 10 },
                "gridRef": { "col": 3, "span": 6 }
            }
        ]));
        let changed = recompute_grid_frames(&mut ir);
        assert_eq!(changed, 1);
        let frame = ir.document.children.as_ref().unwrap()[0]
            .frame
            .as_ref()
            .unwrap();
        assert_eq!(frame.x.as_f64(), 42.5);
        assert_eq!(frame.width.as_f64(), 85.0);
        // y/height are untouched: the grid covers the X axis only.
        assert_eq!(frame.y.as_f64(), 0.0);
        assert_eq!(frame.height.as_f64(), 10.0);

        // Idempotent: the second run changes nothing.
        assert_eq!(recompute_grid_frames(&mut ir), 0);
    }

    #[test]
    fn recompute_handles_nested_content_boxes_and_table_cells() {
        let mut ir = document(json!([
            {
                "id": "panel",
                "kind": "section",
                "frame": { "x": 0, "y": 0, "width": 120, "height": 100 },
                "styleHints": { "padding": { "left": 10, "right": 10 } },
                "children": [
                    {
                        "id": "inner",
                        "kind": "text",
                        "text": "x",
                        "frame": { "x": 0, "y": 0, "width": 1, "height": 5 },
                        "gridRef": { "col": 0, "span": 12 }
                    }
                ]
            },
            {
                "id": "grid",
                "kind": "table",
                "frame": { "x": 0, "y": 0, "width": 170, "height": 20 },
                "table": {
                    "columns": [40, 40],
                    "rows": [
                        {
                            "cells": [
                                {
                                    "styleHints": { "padding": { "left": 2, "right": 2 } },
                                    "children": [
                                        {
                                            "id": "cell-field",
                                            "kind": "field",
                                            "data": { "fieldPath": "a.b" },
                                            "frame": { "x": 0, "y": 0, "width": 1, "height": 5 },
                                            "gridRef": { "col": 1, "span": 1 }
                                        }
                                    ]
                                }
                            ]
                        }
                    ]
                }
            }
        ]));
        let changed = recompute_grid_frames(&mut ir);
        assert_eq!(changed, 2);
        let children = ir.document.children.as_ref().unwrap();
        let inner = &children[0].children.as_ref().unwrap()[0];
        // Parent content width: 120 − 10 − 10 = 100 mm; span 12 = 100 mm.
        assert_eq!(inner.frame.as_ref().unwrap().width.as_f64(), 100.0);
        let cell = &children[1].table.as_ref().unwrap().rows[0].cells[0];
        let field = &cell.children[0];
        // Cell content width: 40 − 2 − 2 = 36 mm; col 1 of 12 → 3 mm.
        assert_eq!(field.frame.as_ref().unwrap().x.as_f64(), 3.0);
        assert_eq!(field.frame.as_ref().unwrap().width.as_f64(), 3.0);
        assert_eq!(recompute_grid_frames(&mut ir), 0);
    }

    #[test]
    fn recompute_ignores_nodes_without_grid_ref_and_documents_without_a_grid() {
        let mut ir = document(json!([
            {
                "id": "mm-exact",
                "kind": "text",
                "text": "x",
                "frame": { "x": 12.345, "y": 0, "width": 40, "height": 10 }
            }
        ]));
        assert_eq!(recompute_grid_frames(&mut ir), 0);
        let frame = ir.document.children.as_ref().unwrap()[0]
            .frame
            .as_ref()
            .unwrap();
        assert_eq!(frame.x.as_f64(), 12.345);
        assert_eq!(frame.width.as_f64(), 40.0);

        ir.page_setup.grid = None;
        let mut with_ref = document(json!([
            {
                "id": "ref",
                "kind": "text",
                "text": "x",
                "frame": { "x": 1, "y": 0, "width": 2, "height": 10 },
                "gridRef": { "col": 0, "span": 6 }
            }
        ]));
        with_ref.page_setup.grid = None;
        assert_eq!(recompute_grid_frames(&mut with_ref), 0);
        let frame = with_ref.document.children.as_ref().unwrap()[0]
            .frame
            .as_ref()
            .unwrap();
        assert_eq!(frame.x.as_f64(), 1.0);
        assert_eq!(frame.width.as_f64(), 2.0);
    }

    #[test]
    fn recompute_walks_group_bands() {
        let mut ir = document(json!([
            {
                "id": "lines",
                "kind": "repeat",
                "frame": { "x": 0, "y": 0, "width": 170, "height": 100 },
                "repeat": {
                    "collectionPath": "lines",
                    "alias": "line",
                    "groups": [
                        {
                            "id": "by-region",
                            "keyPath": "line.region",
                            "header": {
                                "id": "band",
                                "kind": "section",
                                "frame": { "x": 0, "y": 0, "width": 170, "height": 8 },
                                "children": [
                                    {
                                        "id": "band-label",
                                        "kind": "text",
                                        "text": "Region",
                                        "frame": { "x": 1, "y": 0, "width": 2, "height": 8 },
                                        "gridRef": { "col": 0, "span": 3 }
                                    }
                                ]
                            }
                        }
                    ]
                },
                "children": []
            }
        ]));
        assert_eq!(recompute_grid_frames(&mut ir), 1);
        let group = &ir.document.children.as_ref().unwrap()[0]
            .repeat
            .as_ref()
            .unwrap()
            .groups[0];
        let label = &group.header.as_ref().unwrap().children.as_ref().unwrap()[0];
        assert_eq!(label.frame.as_ref().unwrap().width.as_f64(), 42.5);
    }
}
