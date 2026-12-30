//! The crosstab walk (D014 / WP10, docs/FORMAT.md §Crosstab): the closed
//! pivot def aggregates over the row source at render time — one matrix
//! builder feeds the HTML table, the PDF table synthesis and the wasm
//! facade, so every consumer renders the same numbers.

use rpt_core::{CrosstabDef, CrosstabTotals, FieldFormat, ProjectIr};
use serde_json::Value;

use crate::render::{Diagnostic, codes, format_or_raw};
use crate::totals::{Bucket, RowSource, primary_repeat, source_of, walk_value};

/// The aggregated matrix: keys keep first-seen arrival order (the same
/// deterministic convention the totals walk uses for group instances); a
/// row×column combination never observed stays `None` — the empty
/// cell, never a zero.
pub struct CrosstabMatrix {
    pub row_keys: Vec<Value>,
    pub col_keys: Vec<Value>,
    pub cells: Vec<Vec<Option<Value>>>,
    /// Per-row totals (the trailing "Total" column), present when the def
    /// carries `totals.perRow`.
    pub row_totals: Vec<Option<Value>>,
    /// Per-column totals (the trailing "Total" row), present when the def
    /// carries `totals.perColumn`.
    pub col_totals: Vec<Option<Value>>,
    /// The grand total (both totals flags on).
    pub grand: Option<Value>,
    /// `true` when the def carries totals flags (the render shows the
    /// "Total" header labels).
    pub totals: CrosstabTotals,
}

/// The row source of a def path (FORMAT.md §Crosstab/§Chart): the repeat the
/// path's head names (alias, then collection head — the same rules a total's
/// `fieldPath` uses), else the primary repeat. Shared with the chart walk.
pub(crate) fn def_row_source(ir: &ProjectIr, head: &str) -> Option<RowSource> {
    if !head.is_empty() {
        if let Some(repeat) = ir
            .repeats
            .iter()
            .find(|r| !r.alias.is_empty() && r.alias == head)
        {
            return Some(source_of(repeat));
        }
        if let Some(repeat) = ir.repeats.iter().find(|r| {
            r.collection_path
                .split('.')
                .next()
                .is_some_and(|c| c == head)
        }) {
            return Some(source_of(repeat));
        }
    }
    let primary = primary_repeat(&ir.document)?;
    ir.repeats
        .iter()
        .find(|r| r.node_id.as_str() == primary.id.as_str())
        .map(source_of)
}

/// The row source of a crosstab (FORMAT.md §Crosstab): the repeat the
/// measure path names (alias head, then collection head — the same rules a
/// total's `fieldPath` uses), else the primary repeat. A row-counting
/// aggregation (`count`/`countDistinct`) has no measure path and binds the
/// primary repeat directly.
pub(crate) fn crosstab_row_source(ir: &ProjectIr, def: &CrosstabDef) -> Option<RowSource> {
    let head = def
        .measure_path
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    def_row_source(ir, &head)
}

/// Row-relative resolution of one def path against a source row (the same
/// head-stripping a total's `fieldPath` applies): alias/collection head
/// stripped, resolved on the row, falling back to the root data. A missing
/// value buckets as `null` — the gap stays visible in the matrix.
pub(crate) fn crosstab_path<'a>(
    path: &str,
    source: &RowSource,
    row: &'a Value,
    data: &'a Value,
) -> Option<&'a Value> {
    let parts: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    let head = parts[0];
    let key_parts: Vec<&str> = if (head == source.alias && !source.alias.is_empty())
        || (!source.collection_head.is_empty() && head == source.collection_head)
    {
        parts[1..].to_vec()
    } else {
        parts.clone()
    };
    if key_parts.is_empty() {
        return Some(row);
    }
    walk_value(row, &key_parts).or_else(|| walk_value(data, &parts))
}

/// The composite key of one row for a level list (D018 / CE3): a single level
/// keeps the plain value (the pre-CE3 shape); multiple levels become one array
/// so the matrix keeps the exact level tuple. A missing level is `null` — the
/// gap stays visible.
fn crosstab_key(levels: &[&str], source: &RowSource, row: &Value, data: &Value) -> Value {
    if levels.len() == 1 {
        return crosstab_path(levels[0], source, row, data)
            .cloned()
            .unwrap_or(Value::Null);
    }
    Value::Array(
        levels
            .iter()
            .map(|path| {
                crosstab_path(path, source, row, data)
                    .cloned()
                    .unwrap_or(Value::Null)
            })
            .collect(),
    )
}

/// A matrix key label: a composite level tuple joins with " / ".
fn key_label(value: &Value) -> String {
    match value {
        Value::Array(items) => items
            .iter()
            .map(crate::render::value_to_string)
            .collect::<Vec<_>>()
            .join(" / "),
        other => crate::render::value_to_string(other),
    }
}

/// Aggregate the def over the row source (docs/FORMAT.md §Crosstab). A row
/// source that is missing or not an array warns `crosstabFailed` and yields
/// the empty matrix; zero rows yield the empty matrix without a
/// warning (the gap is visible, nothing failed).
pub fn crosstab_matrix(
    ir: &ProjectIr,
    data: &Value,
    def: &CrosstabDef,
    node_id: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> CrosstabMatrix {
    let totals = def.totals.unwrap_or_default();
    let empty = CrosstabMatrix {
        row_keys: Vec::new(),
        col_keys: Vec::new(),
        cells: Vec::new(),
        row_totals: Vec::new(),
        col_totals: Vec::new(),
        grand: None,
        totals,
    };
    let Some(source) = crosstab_row_source(ir, def) else {
        diagnostics.push(
            Diagnostic::error(
                codes::CROSSTAB_FAILED,
                format!(
                    "crosstab \"{node_id}\" has no row source (no repeat matches its measure path and the document has no primary repeat)"
                ),
            )
            .at_node(node_id),
        );
        return empty;
    };
    let Some(rows) = crate::eval::collection_rows(data, &source.collection_path) else {
        diagnostics.push(
            Diagnostic::error(
                codes::CROSSTAB_FAILED,
                format!(
                    "crosstab \"{node_id}\" row source {:?} is missing or not an array in the data",
                    source.collection_path
                ),
            )
            .at_node(node_id),
        );
        return empty;
    };
    // The repeat's row filter (D014 / WP11, docs/FORMAT.md §Filters): the row
    // source is the **selected** rows — a crosstab over a filtered repeat
    // aggregates the same rows the placement walks.
    let kept: Vec<usize> = match &source.filter {
        Some(script) => crate::exprs::apply_repeat_filter(
            data,
            &source.node_id,
            script,
            &source.alias,
            rows,
            diagnostics,
        ),
        None => (0..rows.len()).collect(),
    };

    let mut row_keys: Vec<Value> = Vec::new();
    let mut col_keys: Vec<Value> = Vec::new();
    let mut buckets: Vec<Vec<Bucket>> = Vec::new();
    let mut row_buckets: Vec<Bucket> = Vec::new();
    let mut col_buckets: Vec<Bucket> = Vec::new();
    let mut grand = Bucket::default();

    let row_levels: Vec<&str> = if def.row_keys.is_empty() {
        vec![def.row_key_path.as_str()]
    } else {
        def.row_keys.iter().map(String::as_str).collect()
    };
    let col_levels: Vec<&str> = if def.col_keys.is_empty() {
        vec![def.col_key_path.as_str()]
    } else {
        def.col_keys.iter().map(String::as_str).collect()
    };

    for &index in &kept {
        let row = &rows[index];
        let row_key = crosstab_key(&row_levels, &source, row, data);
        let col_key = crosstab_key(&col_levels, &source, row, data);
        let measure = crosstab_path(&def.measure_path, &source, row, data);
        let row_index = match row_keys.iter().position(|k| *k == row_key) {
            Some(index) => index,
            None => {
                row_keys.push(row_key.clone());
                // A row created after the columns exist starts sized to them
                // (every observed column has a bucket — possibly empty).
                buckets.push(vec![Bucket::default(); col_keys.len()]);
                row_buckets.push(Bucket::default());
                row_keys.len() - 1
            }
        };
        let col_index = match col_keys.iter().position(|k| *k == col_key) {
            Some(index) => index,
            None => {
                col_keys.push(col_key.clone());
                for row_cells in &mut buckets {
                    row_cells.push(Bucket::default());
                }
                col_buckets.push(Bucket::default());
                col_keys.len() - 1
            }
        };
        let value = measure;
        buckets[row_index][col_index].observe(value);
        if totals.per_row {
            row_buckets[row_index].observe(value);
        }
        if totals.per_column {
            col_buckets[col_index].observe(value);
        }
        if totals.per_row && totals.per_column {
            grand.observe(value);
        }
    }

    let cells: Vec<Vec<Option<Value>>> = buckets
        .iter()
        .map(|row| {
            row.iter()
                .map(|bucket| {
                    // A combination never observed has no bucket semantics —
                    // the empty cell (a zero would be a guessed
                    // value; an observed bucket whose values were all null
                    // finalizes like any total bucket does).
                    (bucket.rows > 0)
                        .then(|| bucket.finalize(&def.agg))
                        .flatten()
                })
                .collect()
        })
        .collect();
    let mut row_keys = row_keys;
    let mut col_keys = col_keys;
    let mut cells = cells;
    let mut row_totals: Vec<Option<Value>> = row_buckets
        .iter()
        .map(|bucket| bucket.finalize(&def.agg))
        .collect();
    let mut col_totals: Vec<Option<Value>> = col_buckets
        .iter()
        .map(|bucket| bucket.finalize(&def.agg))
        .collect();
    // Crystal empty-row/column suppression (WP10 D3, `def.suppressEmpty*`):
    // a row/column whose every cell stayed empty drops after finalize — a
    // key the walk observed with at least one valued cell always stays. An
    // all-empty row/column contributes nothing to any total bucket, so the
    // totals survive the drop unchanged.
    if def.suppress_empty_rows {
        let mut kept_keys = Vec::new();
        let mut kept_cells = Vec::new();
        let mut kept_totals = Vec::new();
        for (r, row) in cells.iter().enumerate() {
            if row.iter().any(|cell| cell.is_some()) {
                kept_keys.push(row_keys[r].clone());
                kept_cells.push(row.clone());
                kept_totals.push(row_totals[r].clone());
            }
        }
        row_keys = kept_keys;
        cells = kept_cells;
        row_totals = kept_totals;
    }
    if def.suppress_empty_columns {
        let mut kept_keys = Vec::new();
        let mut kept_cells: Vec<Vec<Option<Value>>> = vec![Vec::new(); cells.len()];
        let mut kept_totals = Vec::new();
        for (c, col_key) in col_keys.iter().enumerate() {
            if cells.iter().any(|row| row[c].is_some()) {
                kept_keys.push(col_key.clone());
                for (r, row) in cells.iter().enumerate() {
                    kept_cells[r].push(row[c].clone());
                }
                kept_totals.push(col_totals[c].clone());
            }
        }
        col_keys = kept_keys;
        cells = kept_cells;
        col_totals = kept_totals;
    }
    CrosstabMatrix {
        row_totals,
        col_totals,
        grand: (totals.per_row && totals.per_column)
            .then(|| grand.finalize(&def.agg))
            .flatten(),
        row_keys,
        col_keys,
        cells,
        totals,
    }
}

/// The display strings of a matrix (both the HTML table and the PDF
/// synthesis render exactly these — parity is pinned in the goldens): cells
/// format through the measure path's catalog entry (WP6), keys render raw.
pub struct CrosstabRender {
    pub corner: String,
    pub cols: Vec<String>,
    pub rows: Vec<String>,
    pub cells: Vec<Vec<String>>,
    /// Empty when the def carries no per-row totals (no "Total" column).
    pub row_totals: Vec<String>,
    /// Empty when the def carries no per-column totals (no "Total" row).
    pub col_totals: Vec<String>,
    pub grand: String,
}

pub fn crosstab_render(
    matrix: &CrosstabMatrix,
    measure_format: Option<&FieldFormat>,
) -> CrosstabRender {
    let cell_text = |value: &Option<Value>| match value {
        Some(value) => format_or_raw(measure_format, value),
        None => String::new(),
    };
    CrosstabRender {
        corner: String::new(),
        cols: matrix.col_keys.iter().map(key_label).collect(),
        rows: matrix.row_keys.iter().map(key_label).collect(),
        cells: matrix
            .cells
            .iter()
            .map(|row| row.iter().map(&cell_text).collect())
            .collect(),
        row_totals: if matrix.totals.per_row {
            matrix.row_totals.iter().map(&cell_text).collect()
        } else {
            Vec::new()
        },
        col_totals: if matrix.totals.per_column {
            matrix.col_totals.iter().map(&cell_text).collect()
        } else {
            Vec::new()
        },
        grand: if matrix.totals.per_row && matrix.totals.per_column {
            cell_text(&matrix.grand)
        } else {
            String::new()
        },
    }
}

const TOTAL_LABEL: &str = "Total";

/// The column count of the rendered grid: the row-key corner, the observed
/// columns and the optional totals column. Always ≥ 1 (the corner exists
/// even for an empty matrix).
fn column_count(render: &CrosstabRender) -> usize {
    1 + render.cols.len() + usize::from(!render.row_totals.is_empty())
}

/// An even column width in mm (`Mm` is a validated JSON number — clamped to
/// a positive minimum so a degenerate width cannot fabricate an invalid one).
fn mm_of(value: f64) -> rpt_core::Mm {
    let v = value.max(0.1);
    rpt_core::Mm::from_f64(v).unwrap_or_else(|| rpt_core::Mm::from_i64(1).expect("1 is a valid mm"))
}

/// The `<table>` of a crosstab node (docs/FORMAT.md §Crosstab): even column
/// widths across `total_width_mm` (the flow content box or the positioned
/// frame box — the same distribution the PDF synthesis applies, so the two
/// surfaces correspond). `None` (a crosstab inside a table cell, where no
/// width is pinned) omits the `colgroup` — the browser auto-layouts, the
/// documented degradation of the cell case. Missing combinations render the
/// empty cell. `grid` (def.grid, WP10 D3) pins the cell border
/// geometry: 0.5pt solid #999999 on every cell with `border-collapse`.
pub fn crosstab_table_html(
    id: &str,
    style_css: &str,
    render: &CrosstabRender,
    total_width_mm: Option<f64>,
    grid: bool,
) -> String {
    use rpt_export_core::css::escape_html;
    const GRID_BORDER: &str = "border:0.5pt solid #999999";
    let columns = column_count(render);
    let style_attr = match (style_css.is_empty(), grid) {
        (true, false) => String::new(),
        (true, true) => " style=\"border-collapse:collapse\"".to_string(),
        (false, false) => format!(" style=\"{}\"", escape_html(style_css)),
        (false, true) => format!(
            " style=\"{};border-collapse:collapse\"",
            escape_html(style_css)
        ),
    };
    let td = |text: &str| -> String {
        if grid {
            format!("<td style=\"{GRID_BORDER}\">{}</td>", escape_html(text))
        } else {
            format!("<td>{}</td>", escape_html(text))
        }
    };
    let mut out = format!(
        "<table class=\"rs-crosstab\" data-node-id=\"{}\"{}>",
        escape_html(id),
        style_attr
    );
    if let Some(total) = total_width_mm {
        let width = mm_of(total / columns as f64);
        out.push_str("\n<colgroup>");
        for _ in 0..columns {
            out.push_str(&format!("<col style=\"width:{}mm\">", width.as_f64()));
        }
        out.push_str("</colgroup>");
    }
    // Header row: the corner, the column keys and the totals column label.
    out.push_str("\n<tr>");
    out.push_str(&td(&render.corner));
    for col in &render.cols {
        out.push_str(&td(col));
    }
    if !render.row_totals.is_empty() {
        out.push_str(&td(TOTAL_LABEL));
    }
    out.push_str("\n</tr>");
    for (r, row_key) in render.rows.iter().enumerate() {
        out.push_str("\n<tr>");
        out.push_str(&td(row_key));
        for cell in &render.cells[r] {
            out.push_str(&td(cell));
        }
        if let Some(total) = render.row_totals.get(r) {
            out.push_str(&td(total));
        }
        out.push_str("\n</tr>");
    }
    if !render.col_totals.is_empty() {
        out.push_str("\n<tr>");
        out.push_str(&td(TOTAL_LABEL));
        for total in &render.col_totals {
            out.push_str(&td(total));
        }
        if !render.row_totals.is_empty() {
            out.push_str(&td(&render.grand));
        }
        out.push_str("\n</tr>");
    }
    out.push_str("\n</table>");
    out
}

/// The pinned grid-border geometry (WP10 D3, docs/FORMAT.md §Crosstab):
/// 0.5pt solid #999999 on every cell — the same values the HTML `td` border
/// style and the synthesized PDF cell borders carry.
fn grid_side() -> rpt_core::BorderSide {
    rpt_core::BorderSide {
        width: Some(0.5),
        style: Some(rpt_core::BorderLineStyle::Solid),
        color: Some("#999999".to_string()),
    }
}

/// The PDF synthesis: the same render strings laid out as a plain table (the
/// `place_table` machine applies — even column widths, whole-row breaks,
/// cell padding). The corner and totals labels ride the same cells. `grid`
/// (def.grid, WP10 D3) rides the WP6 cell borders: every synthesized cell
/// carries the pinned 0.5pt solid #999999 border sides, the same geometry the
/// HTML `td` border shows.
pub(crate) fn crosstab_synth_table(
    render: &CrosstabRender,
    total_width_mm: f64,
    grid: bool,
) -> rpt_export_core::resolve::ResolvedTable {
    use rpt_core::NodeStyle;
    use rpt_export_core::resolve::{
        ResolvedNode, ResolvedTable, ResolvedTableCell, ResolvedTableRow,
    };
    let columns = column_count(render);
    let width = total_width_mm / columns as f64;
    fn text_cell(text: &str, grid: bool) -> ResolvedTableCell {
        // A display-only synthesized leaf: pure text (no binding, no guard —
        // nothing references it in any registry). `grid` pins the cell border
        // on the WP6 style struct (0.5pt solid #999999 — the same geometry
        // the HTML td border applies).
        let style_hints = grid.then(|| NodeStyle {
            border_top: Some(grid_side()),
            border_right: Some(grid_side()),
            border_bottom: Some(grid_side()),
            border_left: Some(grid_side()),
            ..NodeStyle::default()
        });
        ResolvedTableCell {
            children: vec![ResolvedNode::Text {
                id: String::new(),
                text: text.to_string(),
                runs: None,
                style_hints: None,
                frame: None,
                role: None,
                visibility: None,
                style_when: Vec::new(),
            }],
            col_span: None,
            row_span: None,
            style_hints,
        }
    }
    let mut rows: Vec<ResolvedTableRow> = Vec::new();
    // Header row: the corner, the column keys and the totals label.
    let mut header: Vec<ResolvedTableCell> = vec![text_cell(&render.corner, grid)];
    for col in &render.cols {
        header.push(text_cell(col, grid));
    }
    if !render.row_totals.is_empty() {
        header.push(text_cell(TOTAL_LABEL, grid));
    }
    rows.push(ResolvedTableRow { cells: header });
    for (r, row_key) in render.rows.iter().enumerate() {
        let mut cells = vec![text_cell(row_key, grid)];
        for cell in &render.cells[r] {
            cells.push(text_cell(cell, grid));
        }
        if let Some(total) = render.row_totals.get(r) {
            cells.push(text_cell(total, grid));
        }
        rows.push(ResolvedTableRow { cells });
    }
    if !render.col_totals.is_empty() {
        let mut cells = vec![text_cell(TOTAL_LABEL, grid)];
        for total in &render.col_totals {
            cells.push(text_cell(total, grid));
        }
        if !render.row_totals.is_empty() {
            cells.push(text_cell(&render.grand, grid));
        }
        rows.push(ResolvedTableRow { cells });
    }
    ResolvedTable {
        columns: vec![mm_of(width); columns],
        rows,
    }
}
