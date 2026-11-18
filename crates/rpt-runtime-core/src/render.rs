//! `.rpts` document evaluated against data → rendered HTML (v1).
//!
//! Shares the IR→HTML conventions with the exporters (same `rs-*` classes,
//! `styleHints` → inline CSS, `@page` generator, honest placeholders) — one
//! generator, two delivery shells. See [docs/RUNTIME.md](../../docs/RUNTIME.md).

use crate::barcode::BarcodeMatrix;
use crate::eval::{compare, js_truthy, resolve_path, Scope};
use crate::exprs::{ExprInput, ExprsEngine};
use crate::positioned::{self, Placed};
use crate::totals::TotalEngine;
use rpt_core::{Condition, ConditionOperator, FieldFormat, FormatKind, Layout, ProjectIr};
use rpt_export_core::css::{escape_html, js_num, page_setup_css, style_attr};
use rpt_export_core::resolve::{
    known_condition, node_id, node_style_hints, node_visibility, resolve_document, root_children,
    ResolvedNode,
};
use serde_json::Value;

pub const SUPPORTED_FORMAT_VERSIONS: [&str; 3] = ["0", "1", "2"];

/// The versions the legacy execution model (`&ProjectIr`) accepts directly:
/// `"2"` documents load through [`crate::RuntimeTemplate`] and adapt in
/// memory. Keeping this list separate prevents a hand-built v1 IR labelled
/// `"2"` from rendering through the legacy registries (the WP16 false-green).
pub(crate) const LEGACY_EXECUTION_VERSIONS: [&str; 2] = ["0", "1"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenderOptions {
    /// Reserved for locale-aware date/number formatting (v1.x); accepted and
    /// stored, currently unused — behavior never depends on it silently.
    pub locale: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WarningCode {
    UnboundField,
    RepeatWithoutCollection,
    UnboundConditional,
    UnknownOperator,
    /// PDF-only honesty signal: characters with no WinAnsi byte were replaced
    /// with `?` (additive enum value — TS consumers tolerate unknown codes).
    UnsupportedGlyphs,
    /// Positioned honesty signal: content extended past the page body (nested
    /// repeats never break; overlap is allowed). Additive enum value.
    PositionedOverflow,
    /// Totals honesty signal: a total display node could not resolve its
    /// bucket (page scope outside the paginator, group scope without groups,
    /// unknown kind, no value). Additive enum value.
    UnresolvedTotal,
    /// Expression honesty signal: a `bindings[].expr` script failed to compile
    /// or evaluate (the lowered formula stays inert, the honest placeholder
    /// renders instead). Additive enum value.
    ExprFailed,
    /// Visibility honesty signal (D014 / WP7): a `visibilities[]` guard could
    /// not be evaluated (unresolved `expr: null` or script failure) — the
    /// object stays hidden (fail-safe: content the source may have suppressed
    /// never shows). Additive enum value.
    VisibilityFailed,
    /// Groups honesty signal (D014 / WP8): a repeat carries groups this
    /// consumer does not execute (a nested repeat - groups break pages at
    /// body level only) - rows render flat, never grouped, never silent.
    /// Additive enum value.
    GroupsUnsupported,
    /// Row filter honesty signal (D014 / WP11, docs/FORMAT.md §Filters): the
    /// repeat's record-selection script could not be evaluated for a row -
    /// the row stays out (fail-safe: content the source may have selected
    /// out never shows). Additive enum value.
    FilterFailed,
    /// Image honesty signal (D014 / WP9, docs/FORMAT.md §Images): an image
    /// node carries no `assetId` reference, or the referenced asset is not in
    /// `assets[]` — the box renders empty. Additive enum value.
    MissingAsset,
    /// Image honesty signal (D014 / WP9): the asset exists but its encoding
    /// is not renderable on this surface (the PDF writer embeds JPEG/PNG/BMP
    /// raw samples; interlaced PNG or a 4-plane JPEG stays HTML-only).
    /// Additive enum value.
    UnsupportedImage,
    /// Table honesty signal (D014 / WP9, docs/FORMAT.md §Tables): a row does
    /// not fit one page body (placed whole on a fresh page and clipped), or a
    /// row span crosses a page break (the continuation is empty). Additive
    /// enum value.
    TableOverflow,
    /// Checkbox honesty signal (D014 / WP10, docs/FORMAT.md §Checkbox): the
    /// node has no binding, the data has no value at the bound path, or the
    /// resolved value is not a JSON boolean — the box renders unchecked.
    /// Additive enum value.
    CheckboxFailed,
    /// Barcode honesty signal (D014 / WP10, docs/FORMAT.md §Barcode): the
    /// node has no binding, the data has no value there, the value is not
    /// text, or the encoder rejected it (charset / length / check digit) —
    /// the box renders empty. Additive enum value.
    BarcodeFailed,
    /// Crosstab honesty signal (D014 / WP10, docs/FORMAT.md §Crosstab): the
    /// def has no row source (no repeat matches the measure path and the
    /// document has no primary repeat) or the row source is missing / not an
    /// array in the data — the matrix renders empty. A missing row×column
    /// combination is not a failure: it renders the honest empty cell.
    /// Additive enum value.
    CrosstabFailed,
    /// Chart honesty signal (D014 / WP10, docs/FORMAT.md §Chart): the def has
    /// no row source (no repeat matches the category path and the document
    /// has no primary repeat) or the row source is missing / not an array in
    /// the data — the chart renders empty. A category a series never
    /// observed is not a failure: it renders the honest gap.
    /// Additive enum value.
    ChartFailed,
    /// Forward-compatible reader signal (D015 / WP16): a v2 document carried an
    /// unknown additive property; it was ignored (the `*_strict` reader rejects
    /// it). Additive enum value.
    UnknownProperty,
    /// Forward-compatible reader signal (D015 / WP16): a v2 document carried an
    /// unknown additive enum value; the consumer applied the documented
    /// fallback. Additive enum value.
    UnsupportedValue,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeWarning {
    pub node_id: String,
    pub code: WarningCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RenderResult {
    pub html: String,
    pub warnings: Vec<RuntimeWarning>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    UnsupportedFormatVersion(String),
    /// The document could not be loaded (invalid JSON, legacy migration
    /// failure, unsupported version or v2 validation errors). The message is
    /// the reader's loud diagnostic.
    Template(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::UnsupportedFormatVersion(v) => write!(
                f,
                "unsupported schemaVersion {v:?}; the legacy renderer supports {LEGACY_EXECUTION_VERSIONS:?} \
                 (\"2\" documents load through RuntimeTemplate)"
            ),
            RenderError::Template(message) => write!(f, "invalid template: {message}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// Format versions this runtime evaluates (format compatibility policy, FORMAT.md).
pub fn supported_format_versions() -> &'static [&'static str] {
    &SUPPORTED_FORMAT_VERSIONS
}

pub fn render_to_html(
    ir: &ProjectIr,
    data: &Value,
    _options: &RenderOptions,
) -> Result<RenderResult, RenderError> {
    if !LEGACY_EXECUTION_VERSIONS.contains(&ir.schema_version.as_str()) {
        return Err(RenderError::UnsupportedFormatVersion(
            ir.schema_version.clone(),
        ));
    }
    let (body, warnings) = match ir.layout {
        Layout::Positioned => render_positioned_body(ir, data),
        Layout::Flow => {
            let engine = TotalEngine::build(ir, data);
            let mut exprs = ExprsEngine::new(data);
            let assets = rpt_export_core::tables::asset_data_uris(ir);
            let mut renderer = Renderer {
                ir,
                data,
                fields: &ir.fields,
                engine: &engine,
                exprs: &mut exprs,
                scopes: Vec::new(),
                rows: None,
                row_index: None,
                assets: &assets,
                warnings: Vec::new(),
                lines: Vec::new(),
            };
            for node in root_children(&resolve_document(ir)) {
                renderer.render(&node, 1);
            }
            (renderer.lines.join("\n"), renderer.warnings)
        }
    };
    let report_name = report_name(ir, data);
    let mut css = page_setup_css(&ir.page_setup);
    if ir.layout == Layout::Positioned {
        css.push_str(&positioned_page_css(ir));
    }
    // The running header/footer convention (`{{reportName}}` = IR meta.name,
    // mirrored by exporters' sample data) resolves at render time; anything else
    // typed into a margin box stays literal — template expressions are never
    // invented beyond the documented convention.
    css = css.replace("{{reportName}}", &css_string_escape(&report_name));
    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <title>{}</title>\n  <style>\n{}\n  </style>\n</head>\n<body>\n{}\n</body>\n</html>\n",
        escape_html(&report_name),
        css,
        body
    );
    Ok(RenderResult { html, warnings })
}

/// JS `String(number)` semantics for mm values: integral lengths print without
/// decimals (the same convention `rpt_export_core::css::js_num` applies).
pub(crate) fn mm_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// Positioned page CSS: one absolute page box per paginated page; the content
/// coordinates arrive per item. Paged.js is never applied to positioned docs.
fn positioned_page_css(ir: &ProjectIr) -> String {
    let (pw, ph) = positioned::page_size_mm(ir);
    format!(
        "\n.rs-page {{ position: relative; overflow: hidden; width: {}mm; height: {}mm; page-break-after: always; }}\n.rs-page:last-child {{ page-break-after: auto; }}\n.rs-abs {{ position: absolute; box-sizing: border-box; margin: 0; }}\n.rs-abs.rs-text {{ white-space: pre-wrap; overflow: hidden; }}\n",
        mm_num(pw),
        mm_num(ph)
    )
}

/// Positioned HTML body: one `rs-page` section per paginated page; the
/// paginator's depth-first items rebuild the box tree by nesting on `depth`.
fn render_positioned_body(ir: &ProjectIr, data: &Value) -> (String, Vec<RuntimeWarning>) {
    // One expression engine per positioned render: the paginator evaluated the
    // visibility guards on it (placement time), the backend keeps evaluating
    // the value scripts on the same cursor (D014 / WP7).
    let (doc, engine, mut exprs) = positioned::paginate(ir, data);
    let mut warnings = doc.warnings;
    let m = &ir.page_setup.margins;
    let (pw, ph) = positioned::page_size_mm(ir);
    // Asset data URIs (D014 / WP9, docs/FORMAT.md §Images).
    let assets = rpt_export_core::tables::asset_data_uris(ir);
    let mut lines: Vec<String> = Vec::new();
    for page in 0..doc.page_count {
        lines.push(format!(
            "<section class=\"rs-page\" data-page=\"{}\" style=\"width:{}mm;height:{}mm\">",
            page + 1,
            mm_num(pw),
            mm_num(ph)
        ));
        let items: Vec<&Placed> = doc
            .header
            .iter()
            .chain(doc.footer.iter())
            .chain(doc.body.iter())
            .filter(|p| p.page == page)
            .collect();
        let mut open: Vec<usize> = Vec::new();
        for item in items {
            // Close containers the next item is not nested in.
            while open.last().is_some_and(|&d| d >= item.depth) {
                open.pop();
                lines.push("</div>".to_string());
            }
            if emit_positioned_item(
                &mut lines,
                item,
                m,
                data,
                ir,
                &ir.fields,
                &engine,
                &mut exprs,
                doc.page_count,
                &assets,
                &mut warnings,
            ) {
                open.push(item.depth);
            }
        }
        while open.pop().is_some() {
            lines.push("</div>".to_string());
        }
        lines.push("</section>".to_string());
    }
    (lines.join("\n"), warnings)
}

/// One item: containers open a box (children nest inside by depth), leaves are
/// self-contained. Frame geometry follows the depth rule: a page-level box
/// (depth 0) is offset by the page margins because placement coordinates are
/// relative to the content box, while a nested box is positioned against its
/// parent's absolute box — its own frame offsets are already parent-relative.
#[allow(clippy::too_many_arguments)]
fn emit_positioned_item(
    lines: &mut Vec<String>,
    item: &Placed,
    m: &rpt_core::Margins,
    data: &Value,
    ir: &rpt_core::ProjectIr,
    fields: &[rpt_core::Field],
    engine: &TotalEngine,
    exprs: &mut ExprsEngine,
    total_pages: usize,
    assets: &std::collections::HashMap<String, String>,
    warnings: &mut Vec<RuntimeWarning>,
) -> bool {
    let id = escape_html(node_id(&item.node));
    let frame_css = match rpt_export_core::resolve::node_frame(&item.node) {
        Some(frame) => {
            // docs/FORMAT.md §Positioned layout: a child frame is relative to
            // the parent content box, so nested boxes keep their own frame
            // offsets; only the page-level box carries the margin offset.
            let (left, top) = if item.depth == 0 {
                (m.left.as_f64() + item.x, m.top.as_f64() + item.y)
            } else {
                (frame.x.as_f64(), frame.y.as_f64())
            };
            format!(
                "left:{}mm;top:{}mm;width:{}mm;height:{}mm;",
                mm_num(left),
                mm_num(top),
                mm_num(frame.width.as_f64()),
                mm_num(frame.height.as_f64())
            )
        }
        None => String::new(),
    };
    let hints = style_attr(node_style_hints(&item.node));
    let style = if hints.is_empty() {
        frame_css
    } else {
        let decls = hints.trim_start_matches(" style=\"").trim_end_matches('"');
        format!("{frame_css}{decls}")
    };
    let tag = if style.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", escape_html(&style))
    };
    match &item.node {
        ResolvedNode::Section { .. } => {
            lines.push(format!(
                "<div class=\"rs-abs rs-section\" data-node-id=\"{}\"{}>",
                id, tag
            ));
            return true;
        }
        ResolvedNode::Repeat { .. } => {
            lines.push(format!(
                "<div class=\"rs-abs rs-repeat\" data-node-id=\"{}\"{}>",
                id, tag
            ));
            return true;
        }
        ResolvedNode::Conditional { .. } => {
            lines.push(format!(
                "<div class=\"rs-abs rs-conditional\" data-node-id=\"{}\"{}>",
                id, tag
            ));
            return true;
        }
        ResolvedNode::Text { text, runs, .. } => {
            // Body page tokens resolve against the runtime's page cursor.
            let body = match runs {
                // Rich runs (D014 / WP9, docs/FORMAT.md §Runs): tokens
                // resolve per run, the shared generator emits the spans.
                Some(runs) => rpt_export_core::css::runs_to_html(
                    &runs
                        .iter()
                        .map(|run| rpt_core::TextRun {
                            text: substitute_page_tokens(&run.text, item.page, total_pages),
                            style: run.style.clone(),
                        })
                        .collect::<Vec<_>>(),
                ),
                None => escape_html(&substitute_page_tokens(
                    text.as_str(),
                    item.page,
                    total_pages,
                )),
            };
            lines.push(format!(
                "<p class=\"rs-abs rs-text\" data-node-id=\"{}\"{}>{body}</p>",
                id, tag
            ));
        }
        ResolvedNode::Image { .. } => {
            // D014 / WP9 (docs/FORMAT.md §Images): the data URI embeds the
            // media; a placement without data renders the honest empty box.
            // The frame box + styleHints ride the same `tag` as every leaf.
            let image_id = node_id(&item.node).to_string();
            let uri =
                rpt_export_core::resolve::node_asset_id(&item.node).and_then(|a| assets.get(a));
            if uri.is_none() {
                warnings.push(RuntimeWarning {
                    node_id: image_id.clone(),
                    code: WarningCode::MissingAsset,
                    message: format!(
                        "image \"{image_id}\" carries no resolvable asset data; the box renders empty"
                    ),
                });
            }
            lines.push(rpt_export_core::tables::image_html(
                &image_id,
                uri.map(String::as_str),
                &style,
            ));
        }
        ResolvedNode::Table { .. } => {
            // D014 / WP9 (docs/FORMAT.md §Tables): the grid renders through
            // the shared builder; cell leaves evaluate with the item scopes.
            let table_id = node_id(&item.node).to_string();
            let Some(table) = rpt_export_core::resolve::node_table(&item.node) else {
                return false;
            };
            let mut emit = PositionedHtmlCells {
                ir,
                data,
                scopes: &item.scopes,
                rows: item.rows,
                row_index: item.row_index,
                fields,
                engine,
                exprs,
                page: item.page,
                total_pages,
                assets,
                warnings,
            };
            lines.push(rpt_export_core::tables::table_html(
                &table_id, table, &mut emit, &style,
            ));
        }
        ResolvedNode::Field {
            path, expr, format, ..
        } => {
            let node_id_str = node_id(&item.node).to_string();
            if engine.total_of_node(&node_id_str).is_some() {
                // The total's format rides on its field path (WP6).
                let format = engine
                    .total_of_node(&node_id_str)
                    .and_then(|def| rpt_core::field_format_for(fields, &def.field_path))
                    .cloned();
                match engine.display_value(&node_id_str, &item.scopes, Some(item.page)) {
                    Ok(value) => lines.push(format!(
                        "<span class=\"rs-abs rs-field\" data-node-id=\"{}\"{}>{}</span>",
                        id,
                        tag,
                        escape_html(&substitute_page_tokens(
                            &format_or_raw(format.as_ref(), &value),
                            item.page,
                            total_pages
                        ))
                    )),
                    Err(message) => {
                        warnings.push(RuntimeWarning {
                            node_id: node_id_str.clone(),
                            code: WarningCode::UnresolvedTotal,
                            message,
                        });
                        lines.push(unbound_abs_field(&id, &tag));
                    }
                }
            } else if let Some(source) = expr {
                // D014 / WP5: the node's data source is the lowered Rhai
                // script — evaluate on the engine with the page's print state.
                // Script results render raw: no field format, literal `{page}`
                // tokens (the print state is the page surface for scripts).
                let input = ExprInput {
                    scopes: &item.scopes,
                    rows: item.rows,
                    row_index: item.row_index,
                    page: Some(item.page + 1),
                    total_pages: Some(total_pages),
                };
                match exprs.eval(source, engine, input) {
                    Ok(value) => lines.push(format!(
                        "<span class=\"rs-abs rs-field\" data-node-id=\"{}\"{}>{}</span>",
                        id,
                        tag,
                        escape_html(&value_to_string(&value))
                    )),
                    Err(message) => {
                        warnings.push(RuntimeWarning {
                            node_id: node_id_str.clone(),
                            code: WarningCode::ExprFailed,
                            message: format!(
                                "expression of field \"{node_id_str}\" failed: {message}"
                            ),
                        });
                        lines.push(unbound_abs_field(&id, &tag));
                    }
                }
            } else {
                match path {
                    Some(path) => match resolve_path(path.as_str(), &item.scopes, data) {
                        Some(value) => lines.push(format!(
                            "<span class=\"rs-abs rs-field\" data-node-id=\"{}\"{}>{}</span>",
                            id,
                            tag,
                            escape_html(&substitute_page_tokens(
                                &format_or_raw(format.as_ref(), value),
                                item.page,
                                total_pages
                            ))
                        )),
                        None => {
                            warnings.push(RuntimeWarning {
                                node_id: node_id_str.clone(),
                                code: WarningCode::UnboundField,
                                message: format!(
                                    "field \"{}\" is bound to {:?} but the data has no value there",
                                    id, path
                                ),
                            });
                            lines.push(unbound_abs_field(&id, &tag));
                        }
                    },
                    None => {
                        warnings.push(RuntimeWarning {
                            node_id: node_id_str.clone(),
                            code: WarningCode::UnboundField,
                            message: format!(
                                "field \"{}\" has no bindings entry (no fieldPath)",
                                id
                            ),
                        });
                        lines.push(unbound_abs_field(&id, &tag));
                    }
                }
            }
        }
        ResolvedNode::Checkbox { path, expr, .. } => {
            // D014 / WP10 (docs/FORMAT.md §Checkbox): the native input in
            // the frame box; the value must be a JSON boolean, anything
            // else renders unchecked behind the honest warning.
            let node_id_str = node_id(&item.node).to_string();
            let checked = match (expr, path) {
                (Some(source), _) => {
                    let input = ExprInput {
                        scopes: &item.scopes,
                        rows: item.rows,
                        row_index: item.row_index,
                        page: Some(item.page + 1),
                        total_pages: Some(total_pages),
                    };
                    match exprs.eval(source, engine, input) {
                        Ok(value) => match checkbox_bool(&value) {
                            Some(b) => b,
                            None => {
                                warnings.push(RuntimeWarning {
                                        node_id: node_id_str.clone(),
                                        code: WarningCode::CheckboxFailed,
                                        message: format!(
                                            "checkbox \"{id}\" resolved to a non-boolean value; renders unchecked"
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
                                    "expression of checkbox \"{id}\" failed: {message}"
                                ),
                            });
                            false
                        }
                    }
                }
                (None, Some(path)) => match resolve_path(path.as_str(), &item.scopes, data) {
                    Some(value) => match checkbox_bool(value) {
                        Some(b) => b,
                        None => {
                            warnings.push(RuntimeWarning {
                                        node_id: node_id_str.clone(),
                                        code: WarningCode::CheckboxFailed,
                                        message: format!(
                                            "checkbox \"{id}\" is bound to a non-boolean value; renders unchecked"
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
                                        "checkbox \"{id}\" is bound to {path:?} but the data has no value there; renders unchecked"
                                    ),
                                });
                        false
                    }
                },
                _ => {
                    warnings.push(RuntimeWarning {
                            node_id: node_id_str.clone(),
                            code: WarningCode::CheckboxFailed,
                            message: format!(
                                "checkbox \"{id}\" has no bindings entry (no fieldPath); renders unchecked"
                            ),
                        });
                    false
                }
            };
            let slot = if checked { " checked" } else { "" };
            lines.push(format!(
                    "<input type=\"checkbox\" class=\"rs-abs rs-checkbox\" data-node-id=\"{id}\"{tag} disabled{slot}>"
                ));
        }
        ResolvedNode::Barcode {
            symbology,
            path,
            expr,
            ..
        } => {
            // D014 / WP10 (docs/FORMAT.md §Barcode): the symbol fills the
            // frame box — the inner SVG stretches over it (module-unit
            // viewBox, no aspect lock). Every unresolved value warns and
            // renders the empty box, never a guessed symbol.
            let node_id_str = node_id(&item.node).to_string();
            let matrix = barcode_value_matrix(
                &node_id_str,
                *symbology,
                path.as_deref(),
                expr.as_deref(),
                data,
                &item.scopes,
                item.rows,
                item.row_index,
                Some(item.page + 1),
                Some(total_pages),
                engine,
                exprs,
                warnings,
            );
            match matrix {
                Some(m) => lines.push(format!(
                    "<div class=\"rs-abs rs-barcode\" data-node-id=\"{id}\"{tag}>{}</div>",
                    crate::barcode::barcode_svg_fill(&m)
                )),
                None => lines.push(format!(
                    "<div class=\"rs-abs rs-barcode\" data-node-id=\"{id}\"{tag}></div>"
                )),
            }
        }
        ResolvedNode::Crosstab { def, .. } => {
            // D014 / WP10 (docs/FORMAT.md §Crosstab): the matrix aggregates
            // over the row source (placement-independent); the table fills
            // the frame box with the same even widths the PDF applies. A
            // missing row source or a non-array collection warns and renders
            // the honest empty table.
            let node_id_str = node_id(&item.node).to_string();
            let matrix = crate::crosstab::crosstab_matrix(ir, data, def, &node_id_str, warnings);
            let render = crate::crosstab::crosstab_render(
                &matrix,
                rpt_core::field_format_for(fields, &def.measure_path),
            );
            let frame = rpt_export_core::resolve::node_frame(&item.node);
            let width_mm = frame
                .map(|f| f.width.as_f64())
                .unwrap_or_else(|| content_width_mm(ir));
            lines.push(crate::crosstab::crosstab_table_html(
                &node_id_str,
                &style,
                &render,
                Some(width_mm),
                def.grid,
            ));
        }
        ResolvedNode::Chart { def, .. } => {
            // D014 / WP10 (docs/FORMAT.md §Chart): the points aggregate over
            // the row source (placement-independent); the SVG fills the frame
            // box (positioned) or the content box at the pinned flow height.
            // A missing row source or a non-array collection warns and renders
            // the honest empty chart.
            let node_id_str = node_id(&item.node).to_string();
            let points = crate::chart::chart_points(ir, data, def, &node_id_str, warnings);
            let frame = rpt_export_core::resolve::node_frame(&item.node);
            let (width_mm, height_mm) = match frame {
                Some(f) => (f.width.as_f64(), f.height.as_f64()),
                None => (content_width_mm(ir), crate::chart::CHART_FLOW_HEIGHT_MM),
            };
            let shapes = crate::chart::chart_shapes(&points, width_mm, height_mm);
            lines.push(crate::chart::chart_svg(
                &node_id_str,
                &style,
                &shapes,
                Some(width_mm),
            ));
        }
    }
    false
}

/// The content box width in mm (page − margins): the even-distribution
/// width of a crosstab without an explicit frame.
fn content_width_mm(ir: &rpt_core::ProjectIr) -> f64 {
    let (pw, _) = crate::positioned::page_size_mm(ir);
    let m = &ir.page_setup.margins;
    (pw - m.left.as_f64() - m.right.as_f64()).max(1.0)
}

fn unbound_abs_field(id: &str, tag: &str) -> String {
    format!(
        "<!-- rpt-studio: field \"{}\" is not bound to a data field -->\n<span class=\"rs-abs rs-field\"{}></span>",
        id, tag
    )
}

/// The boolean verdict of a checkbox value (D014 / WP10, docs/FORMAT.md
/// §Checkbox): strictly boolean — a checkbox bound to a non-boolean value
/// renders unchecked and warns; truthiness is never guessed.
pub(crate) fn checkbox_bool(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

/// The barcode node's value → module matrix (D014 / WP10, docs/FORMAT.md
/// §Barcode): expr → engine, path → data (loop-alias-first like a field).
/// The value must be text — strings as-is, numbers through the same
/// deterministic `value_to_string` fields render with; every other outcome
/// warns (`BarcodeFailed` / `ExprFailed`) and renders the empty box — the
/// symbol is never guessed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn barcode_value_matrix(
    id: &str,
    symbology: rpt_core::BarcodeSymbology,
    path: Option<&str>,
    expr: Option<&str>,
    data: &Value,
    scopes: &[Scope<'_>],
    rows: Option<&[Value]>,
    row_index: Option<usize>,
    page: Option<usize>,
    total_pages: Option<usize>,
    engine: &TotalEngine<'_>,
    exprs: &mut ExprsEngine,
    warnings: &mut Vec<RuntimeWarning>,
) -> Option<BarcodeMatrix> {
    if let Some(source) = expr {
        let input = ExprInput {
            scopes,
            rows,
            row_index,
            page,
            total_pages,
        };
        return match exprs.eval(source, engine, input) {
            Ok(value) => match crate::barcode::barcode_value_string(&value) {
                Some(text) => encode_barcode(id, symbology, &text, warnings),
                None => {
                    warnings.push(RuntimeWarning {
                        node_id: id.to_string(),
                        code: WarningCode::BarcodeFailed,
                        message: format!(
                            "barcode \"{id}\" resolved to a non-text value; renders empty"
                        ),
                    });
                    None
                }
            },
            Err(message) => {
                warnings.push(RuntimeWarning {
                    node_id: id.to_string(),
                    code: WarningCode::ExprFailed,
                    message: format!("expression of barcode \"{id}\" failed: {message}"),
                });
                None
            }
        };
    }
    match path {
        Some(path) => match resolve_path(path, scopes, data) {
            Some(value) => match crate::barcode::barcode_value_string(value) {
                Some(text) => encode_barcode(id, symbology, &text, warnings),
                None => {
                    warnings.push(RuntimeWarning {
                        node_id: id.to_string(),
                        code: WarningCode::BarcodeFailed,
                        message: format!(
                            "barcode \"{id}\" is bound to a non-text value; renders empty"
                        ),
                    });
                    None
                }
            },
            None => {
                warnings.push(RuntimeWarning {
                    node_id: id.to_string(),
                    code: WarningCode::BarcodeFailed,
                    message: format!(
                        "barcode \"{id}\" is bound to {path:?} but the data has no value there; renders empty"
                    ),
                });
                None
            }
        },
        None => {
            warnings.push(RuntimeWarning {
                node_id: id.to_string(),
                code: WarningCode::BarcodeFailed,
                message: format!(
                    "barcode \"{id}\" has no bindings entry (no fieldPath); renders empty"
                ),
            });
            None
        }
    }
}

/// Encode one resolved value; an encoder rejection (charset, length, check
/// digit) keeps the honest empty box behind the warning.
fn encode_barcode(
    id: &str,
    symbology: rpt_core::BarcodeSymbology,
    text: &str,
    warnings: &mut Vec<RuntimeWarning>,
) -> Option<BarcodeMatrix> {
    match crate::barcode::barcode_modules(symbology, text) {
        Ok(matrix) => Some(matrix),
        Err(message) => {
            warnings.push(RuntimeWarning {
                node_id: id.to_string(),
                code: WarningCode::BarcodeFailed,
                message: format!(
                    "barcode \"{id}\" could not be encoded ({message}); renders empty"
                ),
            });
            None
        }
    }
}

/// The positioned-table cell emitter (D014 / WP9, docs/FORMAT.md §Tables):
/// cell leaves evaluate exactly like positioned leaves (total/expr/format/
/// path precedence, item scopes, page cursor); the guard wrapper stays empty
/// because the evaluation happens inside `cell_child`.
struct PositionedHtmlCells<'a> {
    ir: &'a rpt_core::ProjectIr,
    data: &'a Value,
    scopes: &'a [Scope<'a>],
    rows: Option<&'a [Value]>,
    row_index: Option<usize>,
    fields: &'a [rpt_core::Field],
    engine: &'a TotalEngine<'a>,
    exprs: &'a mut ExprsEngine,
    page: usize,
    total_pages: usize,
    assets: &'a std::collections::HashMap<String, String>,
    warnings: &'a mut Vec<RuntimeWarning>,
}

impl rpt_export_core::tables::CellEmit for PositionedHtmlCells<'_> {
    fn cell_guard(&mut self, _node: &ResolvedNode) -> (String, String) {
        (String::new(), String::new())
    }

    fn cell_child(&mut self, node: &ResolvedNode, out: &mut Vec<String>) {
        let id = node_id(node).to_string();
        // Visibility guard (D014 / WP7 contract holds inside cells): the
        // guard evaluates with the item scopes; an unresolved guard hides.
        if let Some(visibility) = node_visibility(node) {
            let input = ExprInput {
                scopes: self.scopes,
                rows: self.rows,
                row_index: self.row_index,
                page: Some(self.page + 1),
                total_pages: Some(self.total_pages),
            };
            let warnings_ref: &mut Vec<RuntimeWarning> = self.warnings;
            let outcome = crate::exprs::visibility_outcome(
                &id,
                Some(visibility),
                self.exprs,
                self.engine,
                input,
                warnings_ref,
            );
            match outcome {
                crate::exprs::GuardOutcome::Render => {}
                crate::exprs::GuardOutcome::Hidden => return,
                crate::exprs::GuardOutcome::HiddenDegraded => {
                    out.push(format!(
                        "<!-- rpt-studio: visibility \"{id}\" could not be evaluated; the object stays hidden -->"
                    ));
                    return;
                }
            }
        }
        match node {
            ResolvedNode::Text { text, runs, .. } => out.push(match runs {
                Some(runs) => rpt_export_core::css::runs_to_html(
                    &runs
                        .iter()
                        .map(|run| rpt_core::TextRun {
                            text: substitute_page_tokens(&run.text, self.page, self.total_pages),
                            style: run.style.clone(),
                        })
                        .collect::<Vec<_>>(),
                ),
                None => escape_html(&substitute_page_tokens(
                    text.as_str(),
                    self.page,
                    self.total_pages,
                )),
            }),
            ResolvedNode::Image { .. } => {
                let uri =
                    rpt_export_core::resolve::node_asset_id(node).and_then(|a| self.assets.get(a));
                if uri.is_none() {
                    self.warnings.push(RuntimeWarning {
                        node_id: id.clone(),
                        code: WarningCode::MissingAsset,
                        message: format!(
                            "image \"{id}\" carries no resolvable asset data; the box renders empty"
                        ),
                    });
                }
                out.push(rpt_export_core::tables::image_html(
                    &id,
                    uri.map(String::as_str),
                    "",
                ));
            }
            ResolvedNode::Table { .. } => {
                let Some(table) = rpt_export_core::resolve::node_table(node) else {
                    return;
                };
                let mut emit = PositionedHtmlCells {
                    ir: self.ir,
                    data: self.data,
                    scopes: self.scopes,
                    rows: self.rows,
                    row_index: self.row_index,
                    fields: self.fields,
                    engine: self.engine,
                    exprs: self.exprs,
                    page: self.page,
                    total_pages: self.total_pages,
                    assets: self.assets,
                    warnings: self.warnings,
                };
                out.push(rpt_export_core::tables::table_html(
                    &id, table, &mut emit, "",
                ));
            }
            ResolvedNode::Crosstab { def, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Crosstab): the matrix
                // aggregates over the row source (placement-independent); a
                // crosstab inside a table cell has no pinned width — the
                // colgroup is omitted (browser auto-layout, the documented
                // degradation of the cell case).
                let matrix =
                    crate::crosstab::crosstab_matrix(self.ir, self.data, def, &id, self.warnings);
                let render = crate::crosstab::crosstab_render(
                    &matrix,
                    rpt_core::field_format_for(self.fields, &def.measure_path),
                );
                out.push(crate::crosstab::crosstab_table_html(
                    &id, "", &render, None, def.grid,
                ));
            }
            ResolvedNode::Chart { def, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Chart): the points aggregate
                // over the row source; a chart inside a table cell has no
                // pinned width — the SVG scales horizontally over 100% (the
                // documented degradation of the cell case).
                let points =
                    crate::chart::chart_points(self.ir, self.data, def, &id, self.warnings);
                let shapes = crate::chart::chart_shapes(
                    &points,
                    content_width_mm(self.ir),
                    crate::chart::CHART_FLOW_HEIGHT_MM,
                );
                out.push(crate::chart::chart_svg(&id, "", &shapes, None));
            }
            ResolvedNode::Field {
                path, expr, format, ..
            } => {
                if self.engine.total_of_node(&id).is_some() {
                    let format = self
                        .engine
                        .total_of_node(&id)
                        .and_then(|def| rpt_core::field_format_for(self.fields, &def.field_path))
                        .cloned();
                    match self.engine.display_value(&id, self.scopes, Some(self.page)) {
                        Ok(value) => out.push(escape_html(&substitute_page_tokens(
                            &format_or_raw(format.as_ref(), &value),
                            self.page,
                            self.total_pages,
                        ))),
                        Err(message) => {
                            self.warnings.push(RuntimeWarning {
                                node_id: id.clone(),
                                code: WarningCode::UnresolvedTotal,
                                message,
                            });
                        }
                    }
                    return;
                }
                if let Some(source) = expr {
                    let input = ExprInput {
                        scopes: self.scopes,
                        rows: self.rows,
                        row_index: self.row_index,
                        page: Some(self.page + 1),
                        total_pages: Some(self.total_pages),
                    };
                    match self.exprs.eval(source, self.engine, input) {
                        Ok(value) => out.push(escape_html(&value_to_string(&value))),
                        Err(message) => {
                            self.warnings.push(RuntimeWarning {
                                node_id: id.clone(),
                                code: WarningCode::ExprFailed,
                                message: format!("expression of field \"{id}\" failed: {message}"),
                            });
                        }
                    }
                    return;
                }
                match path {
                    Some(path) => match resolve_path(path.as_str(), self.scopes, self.data) {
                        Some(value) => out.push(escape_html(&substitute_page_tokens(
                            &format_or_raw(format.as_ref(), value),
                            self.page,
                            self.total_pages,
                        ))),
                        None => {
                            self.warnings.push(RuntimeWarning {
                                node_id: id.clone(),
                                code: WarningCode::UnboundField,
                                message: format!(
                                    "field \"{id}\" is bound to {path:?} but the data has no value there"
                                ),
                            });
                        }
                    },
                    None => {
                        self.warnings.push(RuntimeWarning {
                            node_id: id.clone(),
                            code: WarningCode::UnboundField,
                            message: format!("field \"{id}\" has no bindings entry (no fieldPath)"),
                        });
                    }
                }
            }
            ResolvedNode::Checkbox { path, expr, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Checkbox): cell leaves evaluate
                // like positioned leaves — the value must be a JSON boolean.
                let checked = match (expr, path) {
                    (Some(source), _) => {
                        let input = ExprInput {
                            scopes: self.scopes,
                            rows: self.rows,
                            row_index: self.row_index,
                            page: Some(self.page + 1),
                            total_pages: Some(self.total_pages),
                        };
                        match self.exprs.eval(source, self.engine, input) {
                            Ok(value) => match checkbox_bool(&value) {
                                Some(b) => b,
                                None => {
                                    self.warnings.push(RuntimeWarning {
                                        node_id: id.clone(),
                                        code: WarningCode::CheckboxFailed,
                                        message: format!(
                                            "checkbox \"{id}\" resolved to a non-boolean value; renders unchecked"
                                        ),
                                    });
                                    false
                                }
                            },
                            Err(message) => {
                                self.warnings.push(RuntimeWarning {
                                    node_id: id.clone(),
                                    code: WarningCode::ExprFailed,
                                    message: format!(
                                        "expression of checkbox \"{id}\" failed: {message}"
                                    ),
                                });
                                false
                            }
                        }
                    }
                    (None, Some(path)) => {
                        match resolve_path(path.as_str(), self.scopes, self.data) {
                            Some(value) => match checkbox_bool(value) {
                                Some(b) => b,
                                None => {
                                    self.warnings.push(RuntimeWarning {
                                        node_id: id.clone(),
                                        code: WarningCode::CheckboxFailed,
                                        message: format!(
                                            "checkbox \"{id}\" is bound to a non-boolean value; renders unchecked"
                                        ),
                                    });
                                    false
                                }
                            },
                            None => {
                                self.warnings.push(RuntimeWarning {
                                    node_id: id.clone(),
                                    code: WarningCode::CheckboxFailed,
                                    message: format!(
                                        "checkbox \"{id}\" is bound to {path:?} but the data has no value there; renders unchecked"
                                    ),
                                });
                                false
                            }
                        }
                    }
                    _ => {
                        self.warnings.push(RuntimeWarning {
                            node_id: id.clone(),
                            code: WarningCode::CheckboxFailed,
                            message: format!(
                                "checkbox \"{id}\" has no bindings entry (no fieldPath); renders unchecked"
                            ),
                        });
                        false
                    }
                };
                out.push(rpt_export_core::checkbox::checkbox_html(
                    &id,
                    "",
                    if checked { " checked" } else { "" },
                ));
            }
            ResolvedNode::Barcode {
                symbology,
                path,
                expr,
                ..
            } => {
                // D014 / WP10 (docs/FORMAT.md §Barcode): cell leaves evaluate
                // like positioned leaves — the value must be text.
                let matrix = barcode_value_matrix(
                    &id,
                    *symbology,
                    path.as_deref(),
                    expr.as_deref(),
                    self.data,
                    self.scopes,
                    self.rows,
                    self.row_index,
                    Some(self.page + 1),
                    Some(self.total_pages),
                    self.engine,
                    self.exprs,
                    self.warnings,
                );
                match matrix {
                    Some(m) => out.push(crate::barcode::barcode_svg_natural(
                        &id,
                        "rs-barcode",
                        "",
                        &m,
                    )),
                    None => out.push(format!(
                        "<span class=\"rs-barcode\" data-node-id=\"{id}\"></span>"
                    )),
                }
            }
            ResolvedNode::Section { children, .. }
            | ResolvedNode::Repeat { children, .. }
            | ResolvedNode::Conditional { children, .. } => {
                let kind = match node {
                    ResolvedNode::Section { .. } => "section",
                    ResolvedNode::Repeat { .. } => "repeat",
                    _ => "conditional",
                };
                out.push(format!(
                    "<!-- rpt-studio: a {kind} inside a table cell renders once, flat (cells carry leaf content) -->"
                ));
                for child in children {
                    self.cell_child(child, out);
                }
            }
        }
    }
}

// The reportName convention: data wins (hosts may override), template metadata
// is the documented fallback — never a guessed field value.
pub(crate) fn report_name(ir: &ProjectIr, data: &Value) -> String {
    match data.get("reportName") {
        Some(Value::String(name)) => name.clone(),
        _ => ir.meta.name.clone(),
    }
}

pub(crate) fn value_to_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_num(n),
        // Non-scalar data is serialized verbatim (deterministic JSON), never
        // `"[object Object]"` — honest about the shape it received.
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

// ---------------------------------------------------------------------------
// Value formatting (WP6, docs/FORMAT.md §Formatting): the closed token grammar
// of `rpt_core::check_format_pattern`, rendered deterministically. A value of
// a different kind than the format renders raw — formatting never invents
// data it cannot interpret.
// ---------------------------------------------------------------------------

/// The display string of a value with the field's optional declared format:
/// formatted when the field declares one, raw otherwise.
pub(crate) fn format_or_raw(format: Option<&FieldFormat>, value: &Value) -> String {
    match format {
        Some(format) => apply_format(format, value),
        None => value_to_string(value),
    }
}

/// Format a bound value with the field's declared display format.
pub(crate) fn apply_format(format: &FieldFormat, value: &Value) -> String {
    match format.kind {
        FormatKind::Number => format_number(&format.pattern, value),
        FormatKind::Date => format_date(&format.pattern, value),
        FormatKind::Boolean => format_boolean(&format.pattern, value),
    }
}

/// Number pattern: optional `'literal'` prefix/suffix, grouping via `,`,
/// decimals = the count of `0` after `.`, optional `%`. The value formats from
/// the number's literal text (serde_json arbitrary precision keeps it — no
/// binary64 hop), rounded half-up by string arithmetic. Non-Number values
/// render raw.
fn format_number(pattern: &str, value: &Value) -> String {
    let Value::Number(n) = value else {
        return value_to_string(value);
    };
    let literal = n.to_string();
    if literal.contains(['e', 'E']) {
        // Scientific literals are outside the simple decimal grammar: raw.
        return value_to_string(value);
    }
    let (prefix, core, suffix) = number_pattern_parts(pattern);
    if core.is_empty() || core.contains('\'') {
        return value_to_string(value);
    }
    let (core, percent) = match core.strip_suffix('%') {
        Some(c) => (c, true),
        None => (core, false),
    };
    let (int_part, decimals) = match core.split_once('.') {
        Some((i, d)) => (i, d),
        None => (core, ""),
    };
    let groups = int_part.contains(',');
    let dec_count = decimals.len();
    let (neg, int, frac) = split_decimal_literal(&literal);
    // `%` multiplies by 100: shift the decimal point two digits right.
    let (mut int, mut frac) = (int, frac);
    if percent {
        for _ in 0..2 {
            let next = if frac.is_empty() { '0' } else { frac.remove(0) };
            int.push(next);
        }
    }
    // Round half-up to the pattern's decimal count on the digit string.
    let kept_len = dec_count.min(frac.len());
    let mut combined: Vec<u8> = int.as_bytes().to_vec();
    combined.extend_from_slice(&frac.as_bytes()[..kept_len]);
    for _ in kept_len..dec_count {
        combined.push(b'0');
    }
    let round_digit = if frac.len() > dec_count {
        frac.as_bytes()[dec_count]
    } else {
        b'0'
    };
    if round_digit >= b'5' {
        increment_digits(&mut combined);
    }
    // Split back: the last `dec_count` digits are decimals.
    let split = combined.len().saturating_sub(dec_count);
    let raw_int = String::from_utf8_lossy(&combined[..split]).to_string();
    let trimmed = raw_int.trim_start_matches('0');
    let int_digits = if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    };
    let frac_digits = String::from_utf8_lossy(&combined[split..]).to_string();
    let grouped = if groups {
        group_thousands(&int_digits)
    } else {
        int_digits
    };
    let body = if dec_count > 0 {
        format!("{grouped}.{frac_digits}")
    } else {
        grouped
    };
    // The sign survives only when the rounded magnitude is not zero.
    let signed = if neg && combined.iter().any(|&b| b != b'0') {
        format!("-{body}")
    } else {
        body
    };
    // The consumed `%` token stays in the output after the number.
    let signed = if percent {
        format!("{signed}%")
    } else {
        signed
    };
    format!("{prefix}{signed}{suffix}")
}

/// (prefix literal, numeric core, suffix literal) of a number pattern — the
/// same quoted-literal grammar `rpt_core::check_format_pattern` accepts.
fn number_pattern_parts(pattern: &str) -> (&str, &str, &str) {
    let (prefix, rest) = match pattern
        .strip_prefix('\'')
        .and_then(|r| r.find('\'').map(|end| (&r[..end], &r[end + 1..])))
    {
        Some((p, r)) => (p, r),
        None => ("", pattern),
    };
    let (core, suffix) = match rest
        .strip_suffix('\'')
        .and_then(|r| r.rfind('\'').map(|start| (&r[..start], &r[start + 1..])))
    {
        Some((c, s)) => (c, s),
        None => (rest, ""),
    };
    (prefix, core, suffix)
}

/// (sign, integer digits, fraction digits) of a JSON number literal.
fn split_decimal_literal(literal: &str) -> (bool, String, String) {
    let (neg, rest) = match literal.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, literal),
    };
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, f),
        None => (rest, ""),
    };
    let int = if int.is_empty() {
        "0".to_string()
    } else {
        int.to_string()
    };
    (neg, int, frac.to_string())
}

/// Add one to a digit string in place (half-up rounding carry).
fn increment_digits(digits: &mut Vec<u8>) {
    let mut carry = true;
    for b in digits.iter_mut().rev() {
        if !carry {
            break;
        }
        if *b == b'9' {
            *b = b'0';
        } else {
            *b += 1;
            carry = false;
        }
    }
    if carry {
        digits.insert(0, b'1');
    }
}

/// Thousands separators every three digits of the integer part.
fn group_thousands(int_digits: &str) -> String {
    let bytes = int_digits.as_bytes();
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Date pattern tokens `yyyy yy MMMM MMM MM M dd d HH hh mm m ss s a` with
/// literal separators (same element list as `check_format_pattern`, longest
/// match first). Input: ISO `YYYY-MM-DD` or `YYYY-MM-DD(T| )HH:MM(:SS)?`.
/// Unparseable input renders raw.
fn format_date(pattern: &str, value: &Value) -> String {
    let Value::String(s) = value else {
        return value_to_string(value);
    };
    let Some(d) = parse_iso_datetime(s) else {
        return value_to_string(value);
    };
    const ELEMENTS: [&str; 15] = [
        "yyyy", "yy", "MMMM", "MMM", "MM", "M", "dd", "d", "HH", "hh", "mm", "m", "ss", "s", "a",
    ];
    let mut out = String::new();
    let mut rest = pattern;
    'outer: while !rest.is_empty() {
        for element in ELEMENTS {
            if rest.starts_with(element) {
                out.push_str(&date_element(element, &d));
                rest = &rest[element.len()..];
                continue 'outer;
            }
        }
        // Separator/literal character: passes through.
        let ch = rest.chars().next().unwrap_or('?');
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

struct DateParts {
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
}

const MONTHS_FULL: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const MONTHS_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn date_element(element: &str, d: &DateParts) -> String {
    match element {
        "yyyy" => format!("{:04}", d.year),
        "yy" => format!("{:02}", d.year % 100),
        "MMMM" => MONTHS_FULL[(d.month - 1) as usize].to_string(),
        "MMM" => MONTHS_ABBR[(d.month - 1) as usize].to_string(),
        "MM" => format!("{:02}", d.month),
        "M" => d.month.to_string(),
        "dd" => format!("{:02}", d.day),
        "d" => d.day.to_string(),
        "HH" => format!("{:02}", d.hour),
        // 12-hour clock with a leading zero: 0 → 12, 13 → 01.
        "hh" => format!("{:02}", hour12(d.hour)),
        "mm" => format!("{:02}", d.minute),
        "m" => d.minute.to_string(),
        "ss" => format!("{:02}", d.second),
        "s" => d.second.to_string(),
        "a" => if d.hour >= 12 { "PM" } else { "AM" }.to_string(),
        _ => String::new(),
    }
}

/// 12-hour clock value: 0 → 12, 13 → 1 (used by the `hh` element).
fn hour12(hour: u32) -> u32 {
    match hour % 12 {
        0 => 12,
        h => h,
    }
}

/// ISO date/datetime parse: `YYYY-MM-DD` or `YYYY-MM-DD(T| )HH:MM(:SS)?`.
/// Strict component counts and ranges (month 1–12, day 1–31); anything else is
/// unparseable and renders raw.
fn parse_iso_datetime(s: &str) -> Option<DateParts> {
    let s = s.trim();
    let (date, time) = match s.split_once(|c: char| c == 'T' || c == ' ') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let mut date_parts = date.split('-');
    let year: u32 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() {
        return None;
    }
    let (hour, minute, second) = match time {
        Some(t) => {
            let mut parts = t.split(':');
            let hour: u32 = parts.next()?.parse().ok()?;
            let minute: u32 = parts.next().unwrap_or("0").parse().ok()?;
            let second: u32 = parts.next().unwrap_or("0").parse().ok()?;
            if parts.next().is_some() {
                return None;
            }
            (hour, minute, second)
        }
        None => (0, 0, 0),
    };
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    Some(DateParts {
        year,
        month,
        day,
        hour,
        minute,
        second,
    })
}

/// Boolean pattern tokens: `trueFalse | yesNo | onOff | oneZero | tF | yN`.
/// Non-Bool values render raw.
fn format_boolean(pattern: &str, value: &Value) -> String {
    let Value::Bool(b) = value else {
        return value_to_string(value);
    };
    let b = *b;
    match pattern {
        "trueFalse" => {
            if b {
                "true"
            } else {
                "false"
            }
        }
        "yesNo" => {
            if b {
                "Yes"
            } else {
                "No"
            }
        }
        "onOff" => {
            if b {
                "On"
            } else {
                "Off"
            }
        }
        "oneZero" => {
            if b {
                "1"
            } else {
                "0"
            }
        }
        "tF" => {
            if b {
                "T"
            } else {
                "F"
            }
        }
        "yN" => {
            if b {
                "Y"
            } else {
                "N"
            }
        }
        _ => return value_to_string(value),
    }
    .to_string()
}

/// Body page tokens (docs/FORMAT.md): `{page}`/`{pages}` in positioned text
/// and field values resolve against the runtime's page cursor. Flow body
/// values keep them literal — the margin boxes are the supported page-token
/// surface there (see the flow field branch).
pub(crate) fn substitute_page_tokens(text: &str, page: usize, total_pages: usize) -> String {
    text.replace("{pages}", &total_pages.to_string())
        .replace("{page}", &(page + 1).to_string())
}

struct Renderer<'a> {
    ir: &'a rpt_core::ProjectIr,
    data: &'a Value,
    /// The field catalog (`ir.fields`): formats resolve by binding path (WP6).
    fields: &'a [rpt_core::Field],
    engine: &'a TotalEngine<'a>,
    exprs: &'a mut ExprsEngine,
    scopes: Vec<Scope<'a>>,
    /// The row list + index of the innermost repeat (the expr print state's
    /// record counters and Previous/Next rows).
    rows: Option<&'a [Value]>,
    row_index: Option<usize>,
    /// `assets[]` → data URIs (D014 / WP9, docs/FORMAT.md §Images).
    assets: &'a std::collections::HashMap<String, String>,
    warnings: Vec<RuntimeWarning>,
    lines: Vec<String>,
}

impl<'a> Renderer<'a> {
    fn resolve(&self, path: &str) -> Option<&'a Value> {
        resolve_path(path, &self.scopes, self.data)
    }

    fn warn(&mut self, node_id: &str, code: WarningCode, message: String) {
        self.warnings.push(RuntimeWarning {
            node_id: node_id.to_string(),
            code,
            message,
        });
    }

    fn render(&mut self, node: &ResolvedNode, depth: usize) {
        let pad = "  ".repeat(depth);
        let id = node_id(node);
        let style = style_attr(node_style_hints(node));
        // Visibility guard (D014 / WP7, docs/FORMAT.md §Visibility): the node
        // renders where the guard script is falsy — evaluated on the same
        // engine at the node's placement (row scopes active). A degraded
        // guard (unresolved or failed) hides behind the honest comment.
        if let Some(visibility) = node_visibility(node) {
            let input = ExprInput {
                scopes: &self.scopes,
                rows: self.rows,
                row_index: self.row_index,
                page: None,
                total_pages: None,
            };
            let outcome = crate::exprs::visibility_outcome(
                id,
                Some(visibility),
                &mut self.exprs,
                self.engine,
                input,
                &mut self.warnings,
            );
            match outcome {
                crate::exprs::GuardOutcome::Render => {}
                crate::exprs::GuardOutcome::Hidden => return,
                crate::exprs::GuardOutcome::HiddenDegraded => {
                    self.lines.push(format!(
                        "{pad}<!-- rpt-studio: visibility \"{id}\" could not be evaluated; the object stays hidden -->"
                    ));
                    return;
                }
            }
        }
        match node {
            ResolvedNode::Section { children, .. } => {
                self.lines.push(format!(
                    "{pad}<section class=\"rs-section\" data-node-id=\"{}\"{style}>",
                    escape_html(id)
                ));
                for child in children {
                    self.render(child, depth + 1);
                }
                self.lines.push(format!("{pad}</section>"));
            }
            ResolvedNode::Text { text, runs, .. } => {
                let body = match runs {
                    // Rich runs (D014 / WP9, docs/FORMAT.md §Runs): the shared
                    // generator — spans carry the run's declarations, `"\n"`
                    // runs break the line.
                    Some(runs) => rpt_export_core::css::runs_to_html(runs),
                    None => escape_html(text.as_str()),
                };
                self.lines.push(format!(
                    "{pad}<p class=\"rs-text\" data-node-id=\"{}\"{style}>{body}</p>",
                    escape_html(id)
                ));
            }
            ResolvedNode::Image { asset_id, .. } => {
                // D014 / WP9 (docs/FORMAT.md §Images): the data URI embeds the
                // media; a placement without data (or an unresolvable asset)
                // renders the honest empty box and warns.
                let uri = asset_id.as_deref().and_then(|a| self.assets.get(a));
                if uri.is_none() {
                    self.warn(
                        id,
                        WarningCode::MissingAsset,
                        format!("image \"{id}\" carries no resolvable asset data; the box renders empty"),
                    );
                }
                self.lines.push(format!(
                    "{pad}{}",
                    rpt_export_core::tables::image_html(
                        id,
                        uri.map(String::as_str),
                        &rpt_export_core::css::style_hints_to_css(node_style_hints(node))
                    )
                ));
            }
            ResolvedNode::Table { table, .. } => {
                // D014 / WP9 (docs/FORMAT.md §Tables): the grid renders through
                // the shared builder; cell leaves evaluate like body leaves.
                let style_css = rpt_export_core::css::style_hints_to_css(node_style_hints(node));
                let mut cells = RendererCells {
                    renderer: &mut *self,
                };
                let html = rpt_export_core::tables::table_html(
                    node_id(node),
                    table,
                    &mut cells,
                    &style_css,
                );
                self.lines.push(format!("{pad}{html}"));
            }
            ResolvedNode::Field {
                path, expr, format, ..
            } => {
                if self.engine.total_of_node(id).is_some() {
                    // A total display node formats by its total's field path
                    // (WP6): the node itself carries no binding, so the format
                    // rides on the aggregate definition.
                    let format = self
                        .engine
                        .total_of_node(id)
                        .and_then(|def| rpt_core::field_format_for(self.fields, &def.field_path))
                        .cloned();
                    match self.engine.display_value(id, &self.scopes, None) {
                        Ok(value) => self.lines.push(format!(
                            "{pad}<span class=\"rs-field\" data-node-id=\"{}\"{style}>{}</span>",
                            escape_html(id),
                            escape_html(&format_or_raw(format.as_ref(), &value))
                        )),
                        Err(message) => {
                            self.warn(id, WarningCode::UnresolvedTotal, message);
                            self.unbound_field_placeholder(id, depth);
                        }
                    }
                    return;
                }
                if let Some(source) = expr {
                    // D014 / WP5: the node's data source is the lowered Rhai
                    // script — evaluate on the engine with the cursor. Script
                    // results render raw: no field format, literal `{page}`
                    // tokens (the print state is the page surface for scripts).
                    let input = ExprInput {
                        scopes: &self.scopes,
                        rows: self.rows,
                        row_index: self.row_index,
                        page: None,
                        total_pages: None,
                    };
                    match self.exprs.eval(source, self.engine, input) {
                        Ok(value) => self.lines.push(format!(
                            "{pad}<span class=\"rs-field\" data-node-id=\"{}\"{style}>{}</span>",
                            escape_html(id),
                            escape_html(&value_to_string(&value))
                        )),
                        Err(message) => {
                            self.warn(
                                id,
                                WarningCode::ExprFailed,
                                format!("expression of field \"{id}\" failed: {message}"),
                            );
                            self.unbound_field_placeholder(id, depth);
                        }
                    }
                    return;
                }
                match path {
                    Some(path) => match self.resolve(path) {
                        Some(value) => {
                            // Flow body `{page}`/`{pages}` tokens stay literal:
                            // the margin boxes are the supported page-token
                            // surface in flow documents (docs/FORMAT.md).
                            let text = format_or_raw(format.as_ref(), value);
                            self.lines.push(format!(
                                "{pad}<span class=\"rs-field\" data-node-id=\"{}\"{style}>{}</span>",
                                escape_html(id),
                                escape_html(&text)
                            ));
                        }
                        // Present binding, absent data: the unbound rule (FORMAT.md),
                        // reported — never a guessed value, never silent blanking.
                        None => {
                            self.warn(
                                id,
                                WarningCode::UnboundField,
                                format!("field \"{id}\" is bound to {path:?} but the data has no value there"),
                            );
                            self.unbound_field_placeholder(id, depth);
                        }
                    },
                    None => {
                        self.warn(
                            id,
                            WarningCode::UnboundField,
                            format!("field \"{id}\" has no bindings entry (no fieldPath)"),
                        );
                        self.unbound_field_placeholder(id, depth);
                    }
                }
            }
            ResolvedNode::Checkbox { path, expr, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Checkbox): the native input;
                // the value resolves like a field's (expr → engine, path →
                // data) and must be a JSON boolean — anything else renders
                // unchecked behind the honest warning.
                let checked = self.checkbox_value(id, path.as_deref(), expr.as_deref());
                let slot = if checked { " checked" } else { "" };
                self.lines.push(format!(
                    "{pad}{}",
                    rpt_export_core::checkbox::checkbox_html(
                        id,
                        &rpt_export_core::css::style_hints_to_css(node_style_hints(node)),
                        slot
                    )
                ));
            }
            ResolvedNode::Barcode {
                symbology,
                path,
                expr,
                ..
            } => {
                // D014 / WP10 (docs/FORMAT.md §Barcode): the natural-size SVG
                // (module-unit viewBox, mm extents from the module counts);
                // every unresolved value warns and renders the empty box.
                let matrix = barcode_value_matrix(
                    id,
                    *symbology,
                    path.as_deref(),
                    expr.as_deref(),
                    self.data,
                    &self.scopes,
                    self.rows,
                    self.row_index,
                    None,
                    None,
                    self.engine,
                    &mut *self.exprs,
                    &mut self.warnings,
                );
                let style_css = rpt_export_core::css::style_hints_to_css(node_style_hints(node));
                let svg = match matrix {
                    Some(m) => {
                        crate::barcode::barcode_svg_natural(id, "rs-barcode", &style_css, &m)
                    }
                    None => format!(
                        "<span class=\"rs-barcode\" data-node-id=\"{}\"{style}></span>",
                        escape_html(id),
                        style = style_attr(node_style_hints(node))
                    ),
                };
                self.lines.push(format!("{pad}{svg}"));
            }
            ResolvedNode::Crosstab { def, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Crosstab): the matrix
                // aggregates over the row source; the table distributes the
                // even column widths across the flow content box (the same
                // distribution the PDF applies).
                let matrix = crate::crosstab::crosstab_matrix(
                    self.ir,
                    self.data,
                    def,
                    id,
                    &mut self.warnings,
                );
                let render = crate::crosstab::crosstab_render(
                    &matrix,
                    rpt_core::field_format_for(self.fields, &def.measure_path),
                );
                let html = crate::crosstab::crosstab_table_html(
                    id,
                    &rpt_export_core::css::style_hints_to_css(node_style_hints(node)),
                    &render,
                    Some(content_width_mm(self.ir)),
                    def.grid,
                );
                self.lines.push(format!("{pad}{html}"));
            }
            ResolvedNode::Chart { def, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Chart): the points aggregate
                // over the row source; the SVG distributes the pinned layout
                // over the flow content box (the same geometry the PDF
                // draws).
                let points =
                    crate::chart::chart_points(self.ir, self.data, def, id, &mut self.warnings);
                let shapes = crate::chart::chart_shapes(
                    &points,
                    content_width_mm(self.ir),
                    crate::chart::CHART_FLOW_HEIGHT_MM,
                );
                let svg = crate::chart::chart_svg(
                    id,
                    &rpt_export_core::css::style_hints_to_css(node_style_hints(node)),
                    &shapes,
                    Some(content_width_mm(self.ir)),
                );
                self.lines.push(format!("{pad}{svg}"));
            }
            ResolvedNode::Repeat {
                id: raw_id,
                collection_path,
                alias,
                filter,
                children,
                ..
            } => {
                if collection_path.is_empty() {
                    self.warn(
                        raw_id,
                        WarningCode::RepeatWithoutCollection,
                        format!(
                            "repeat \"{raw_id}\" has no collectionPath; rendering children once"
                        ),
                    );
                    self.render_repeat_placeholder(raw_id, children, depth, &style);
                    return;
                }
                match self.resolve(collection_path) {
                    Some(Value::Array(rows)) => {
                        let alias = if alias.is_empty() {
                            "item".to_string()
                        } else {
                            alias.clone()
                        };
                        // The repeat's row filter (D014 / WP11, docs/FORMAT.md
                        // §Filters): the lowered record selection drops the
                        // rows where the script is not truthy — the selection
                        // runs before the walk; a failed script drops its row
                        // with an additive warning (fail-safe).
                        let kept: Vec<usize> = match filter.as_deref() {
                            Some(script) => crate::exprs::apply_repeat_filter(
                                self.data,
                                raw_id,
                                script,
                                &alias,
                                rows,
                                &mut self.warnings,
                            ),
                            None => (0..rows.len()).collect(),
                        };
                        let saved_rows = self.rows;
                        let saved_index = self.row_index;
                        for &index in &kept {
                            let row = &rows[index];
                            self.scopes.push((alias.clone(), row));
                            self.rows = Some(rows.as_slice());
                            self.row_index = Some(index);
                            self.lines.push(format!(
                                "{pad}<div class=\"rs-repeat\" data-node-id=\"{}\"{style}>",
                                escape_html(raw_id)
                            ));
                            for child in children {
                                self.render(child, depth + 1);
                            }
                            self.lines.push(format!("{pad}</div>"));
                            self.scopes.pop();
                        }
                        self.rows = saved_rows;
                        self.row_index = saved_index;
                    }
                    // Missing or non-array collection: honest placeholder instead
                    // of a silently empty report section.
                    _ => {
                        self.warn(
                            raw_id,
                            WarningCode::RepeatWithoutCollection,
                            format!(
                                "repeat \"{raw_id}\" collection {collection_path:?} is not an array in the data; rendering children once"
                            ),
                        );
                        self.render_repeat_placeholder(raw_id, children, depth, &style);
                    }
                }
            }
            ResolvedNode::Conditional {
                id: raw_id,
                condition,
                children,
                ..
            } => {
                let known = known_condition(condition.as_ref());
                let Some((path, operator, expected)) = known else {
                    let message = unbound_condition_message(raw_id, condition.as_ref());
                    self.warn(
                        raw_id,
                        match condition {
                            None => WarningCode::UnboundConditional,
                            Some(_) => WarningCode::UnknownOperator,
                        },
                        message.clone(),
                    );
                    self.render_conditional_placeholder(raw_id, &message, children, depth, &style);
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
                    // validate() rejects comparisons without a scalar value; an
                    // invalid producer degrades honestly, it never panics.
                    (ConditionOperator::Equals | ConditionOperator::NotEquals, None) => {
                        let message = format!(
                            "condition \"{raw_id}\" compares without a scalar value; rendering children once"
                        );
                        self.warn(raw_id, WarningCode::UnboundConditional, message.clone());
                        self.render_conditional_placeholder(
                            raw_id, &message, children, depth, &style,
                        );
                        return;
                    }
                    // Exhaustive: `known_condition` filters `Other` operators out.
                    (ConditionOperator::Other(_), _) => unreachable!("filtered by known_condition"),
                };
                if holds {
                    self.lines.push(format!(
                        "{pad}<div class=\"rs-conditional\" data-node-id=\"{}\"{style}>",
                        escape_html(raw_id)
                    ));
                    for child in children {
                        self.render(child, depth + 1);
                    }
                    self.lines.push(format!("{pad}</div>"));
                }
            }
        }
    }

    fn unbound_field_placeholder(&mut self, id: &str, depth: usize) {
        self.lines.push(format!(
            "{pad}<!-- rpt-studio: field \"{id}\" is not bound to a data field -->",
            pad = "  ".repeat(depth)
        ));
    }

    /// The boolean verdict of a checkbox node's value (D014 / WP10,
    /// docs/FORMAT.md §Checkbox): expr → engine with the active scopes, path
    /// → data lookup. Every unresolvable or non-boolean case warns
    /// (`CheckboxFailed` / `ExprFailed`) and renders unchecked — the truth
    /// state is never guessed.
    fn checkbox_value(&mut self, id: &str, path: Option<&str>, expr: Option<&str>) -> bool {
        if let Some(source) = expr {
            let input = ExprInput {
                scopes: &self.scopes,
                rows: self.rows,
                row_index: self.row_index,
                page: None,
                total_pages: None,
            };
            return match self.exprs.eval(source, self.engine, input) {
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

    /// The cell emitter of runtime tables (D014 / WP9, docs/FORMAT.md
    /// §Tables): cell leaves evaluate exactly like body leaves (same
    /// total/expr/format/path precedence, same guards) but write into the
    /// cell's HTML lines.
    fn cell_child(&mut self, node: &ResolvedNode, out: &mut Vec<String>) {
        let id = node_id(node).to_string();
        // Visibility guard (D014 / WP7 contract holds inside cells): the
        // guard script evaluates on the same engine with the active scopes —
        // a suppressed object never renders, unresolved stays hidden.
        if let Some(visibility) = node_visibility(node) {
            let input = ExprInput {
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
                self.engine,
                input,
                &mut self.warnings,
            );
            match outcome {
                crate::exprs::GuardOutcome::Render => {}
                crate::exprs::GuardOutcome::Hidden => return,
                crate::exprs::GuardOutcome::HiddenDegraded => {
                    out.push(format!(
                        "<!-- rpt-studio: visibility \"{id}\" could not be evaluated; the object stays hidden -->"
                    ));
                    return;
                }
            }
        }
        match node {
            ResolvedNode::Text { text, runs, .. } => out.push(match runs {
                Some(runs) => rpt_export_core::css::runs_to_html(runs),
                None => escape_html(text.as_str()),
            }),
            ResolvedNode::Image { asset_id, .. } => {
                let uri = asset_id.as_deref().and_then(|a| self.assets.get(a));
                if uri.is_none() {
                    self.warn(
                        &id,
                        WarningCode::MissingAsset,
                        format!("image \"{id}\" carries no resolvable asset data; the box renders empty"),
                    );
                }
                out.push(rpt_export_core::tables::image_html(
                    &id,
                    uri.map(String::as_str),
                    "",
                ));
            }
            ResolvedNode::Table { table, .. } => {
                let mut cells = RendererCells {
                    renderer: &mut *self,
                };
                out.push(rpt_export_core::tables::table_html(
                    &id, table, &mut cells, "",
                ));
            }
            ResolvedNode::Crosstab { def, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Crosstab): the matrix
                // aggregates over the row source; inside a flow table cell
                // no width is pinned — the colgroup is omitted (browser
                // auto-layout, the documented degradation of the cell case).
                let matrix = crate::crosstab::crosstab_matrix(
                    self.ir,
                    self.data,
                    def,
                    &id,
                    &mut self.warnings,
                );
                let render = crate::crosstab::crosstab_render(
                    &matrix,
                    rpt_core::field_format_for(self.fields, &def.measure_path),
                );
                out.push(crate::crosstab::crosstab_table_html(
                    &id, "", &render, None, def.grid,
                ));
            }
            ResolvedNode::Chart { def, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Chart): the points aggregate
                // over the row source; inside a flow table cell no width is
                // pinned — the SVG scales horizontally over 100% (the
                // documented degradation of the cell case).
                let points =
                    crate::chart::chart_points(self.ir, self.data, def, &id, &mut self.warnings);
                let shapes = crate::chart::chart_shapes(
                    &points,
                    content_width_mm(self.ir),
                    crate::chart::CHART_FLOW_HEIGHT_MM,
                );
                out.push(crate::chart::chart_svg(&id, "", &shapes, None));
            }
            ResolvedNode::Field {
                path, expr, format, ..
            } => {
                if self.engine.total_of_node(&id).is_some() {
                    let format = self
                        .engine
                        .total_of_node(&id)
                        .and_then(|def| rpt_core::field_format_for(self.fields, &def.field_path))
                        .cloned();
                    match self.engine.display_value(&id, &self.scopes, None) {
                        Ok(value) => out.push(escape_html(&format_or_raw(format.as_ref(), &value))),
                        Err(message) => {
                            self.warn(&id, WarningCode::UnresolvedTotal, message);
                        }
                    }
                    return;
                }
                if let Some(source) = expr {
                    let input = ExprInput {
                        scopes: &self.scopes,
                        rows: self.rows,
                        row_index: self.row_index,
                        page: None,
                        total_pages: None,
                    };
                    match self.exprs.eval(source, self.engine, input) {
                        Ok(value) => out.push(escape_html(&value_to_string(&value))),
                        Err(message) => {
                            self.warn(
                                &id,
                                WarningCode::ExprFailed,
                                format!("expression of field \"{id}\" failed: {message}"),
                            );
                        }
                    }
                    return;
                }
                match path {
                    Some(path) => match self.resolve(path) {
                        Some(value) => {
                            out.push(escape_html(&format_or_raw(format.as_ref(), value)))
                        }
                        None => {
                            self.warn(
                                &id,
                                WarningCode::UnboundField,
                                format!(
                                    "field \"{id}\" is bound to {path:?} but the data has no value there"
                                ),
                            );
                        }
                    },
                    None => {
                        self.warn(
                            &id,
                            WarningCode::UnboundField,
                            format!("field \"{id}\" has no bindings entry (no fieldPath)"),
                        );
                    }
                }
            }
            ResolvedNode::Checkbox { path, expr, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Checkbox): cell leaves evaluate
                // like body leaves — the value must be a JSON boolean.
                let checked = self.checkbox_value(&id, path.as_deref(), expr.as_deref());
                let slot = if checked { " checked" } else { "" };
                out.push(rpt_export_core::checkbox::checkbox_html(&id, "", slot));
            }
            ResolvedNode::Barcode {
                symbology,
                path,
                expr,
                ..
            } => {
                // D014 / WP10 (docs/FORMAT.md §Barcode): cell leaves evaluate
                // like body leaves — the value must be text.
                let matrix = barcode_value_matrix(
                    &id,
                    *symbology,
                    path.as_deref(),
                    expr.as_deref(),
                    self.data,
                    &self.scopes,
                    self.rows,
                    self.row_index,
                    None,
                    None,
                    self.engine,
                    &mut *self.exprs,
                    &mut self.warnings,
                );
                match matrix {
                    Some(m) => out.push(crate::barcode::barcode_svg_natural(
                        &id,
                        "rs-barcode",
                        "",
                        &m,
                    )),
                    None => out.push(format!(
                        "<span class=\"rs-barcode\" data-node-id=\"{id}\"></span>"
                    )),
                }
            }
            ResolvedNode::Section { children, .. }
            | ResolvedNode::Repeat { children, .. }
            | ResolvedNode::Conditional { children, .. } => {
                // Containers inside a cell render once, flat (the WP9 cell
                // capability is leaf content) — the honest comment explains.
                let kind = match node {
                    ResolvedNode::Section { .. } => "section",
                    ResolvedNode::Repeat { .. } => "repeat",
                    _ => "conditional",
                };
                out.push(format!(
                    "<!-- rpt-studio: a {kind} inside a table cell renders once, flat (cells carry leaf content) -->"
                ));
                for child in children {
                    self.cell_child(child, out);
                }
            }
        }
    }

    fn render_repeat_placeholder(
        &mut self,
        raw_id: &str,
        children: &[ResolvedNode],
        depth: usize,
        style: &str,
    ) {
        let pad = "  ".repeat(depth);
        self.lines.push(format!(
            "{pad}<div class=\"rs-repeat\" data-node-id=\"{}\"{style}>",
            escape_html(raw_id)
        ));
        for child in children {
            self.render(child, depth + 1);
        }
        self.lines.push(format!("{pad}</div>"));
    }

    fn render_conditional_placeholder(
        &mut self,
        raw_id: &str,
        message: &str,
        children: &[ResolvedNode],
        depth: usize,
        style: &str,
    ) {
        let pad = "  ".repeat(depth);
        self.lines.push(format!(
            "{pad}<!-- rpt-studio: {} -->",
            escape_html_comment(message)
        ));
        self.lines.push(format!(
            "{pad}<div class=\"rs-conditional\" data-node-id=\"{}\"{style}>",
            escape_html(raw_id)
        ));
        for child in children {
            self.render(child, depth + 1);
        }
        self.lines.push(format!("{pad}</div>"));
    }
}

/// The runtime table-cell adapter (D014 / WP9, docs/FORMAT.md §Tables):
/// delegates to [`Renderer::cell_child`], which evaluates cell leaves exactly
/// like body leaves (guards included). The guard wrapper is empty — the
/// evaluation happens inside `cell_child`.
struct RendererCells<'r, 'a> {
    renderer: &'r mut Renderer<'a>,
}

impl rpt_export_core::tables::CellEmit for RendererCells<'_, '_> {
    fn cell_guard(&mut self, _node: &ResolvedNode) -> (String, String) {
        (String::new(), String::new())
    }

    fn cell_child(&mut self, node: &ResolvedNode, out: &mut Vec<String>) {
        self.renderer.cell_child(node, out);
    }
}

fn unbound_condition_message(id: &str, condition: Option<&Condition>) -> String {
    match condition {
        None => {
            format!("condition \"{id}\" is unbound (no conditions entry); rendering children once")
        }
        Some(c) => format!(
            "condition \"{id}\" uses operator {:?} which is not supported here; rendering children once",
            c.operator.as_str()
        ),
    }
}

// HTML comments must not terminate early: `--` collapses to `-`; `<` would also
// break out of the <style> context in the @page replacement below, so CSS
// strings get proper CSS escapes instead.
fn escape_html_comment(text: &str) -> String {
    text.replace("--", "-")
}

fn css_string_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '<' => out.push_str("\\3c "),
            '>' => out.push_str("\\3e "),
            '\n' => out.push_str("\\a "),
            '\r' => {}
            _ => out.push(ch),
        }
    }
    out
}
