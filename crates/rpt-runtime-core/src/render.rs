//! `.rpts` document evaluated against data → rendered HTML (v1).
//!
//! Shares the IR→HTML conventions with the exporters (same `rs-*` classes,
//! `styleHints`  inline CSS, `@page` generator, explicit empty values) - one
//! generator, two delivery shells. See [docs/RUNTIME.md](../../docs/RUNTIME.md).

use crate::barcode::BarcodeMatrix;
use crate::eval::{Scope, compare, js_truthy, resolve_path};
use crate::exprs::{ExprInput, ExprsEngine};
use crate::positioned::{self, Placed};
use crate::totals::TotalEngine;
use rpt_core::v2::VariableDef;
use rpt_core::{Condition, ConditionOperator, Layout, ProjectIr};
use rpt_export_core::css::{escape_html, page_setup_css, style_attr};
use rpt_export_core::resolve::{
    ResolvedNode, known_condition, node_id, node_visibility, resolve_document, root_children,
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

// The shared diagnostic contract (D018 / CE5): one `Diagnostic` shape for
// runtime, exporters and the designer. Codes are stable strings
// (`rpt_core::diagnostic::codes`); an unsupported construct is an error and
// fails the render, a missing optional value is a `value.missing` warning.
pub use rpt_core::diagnostic::codes;
pub use rpt_core::{Diagnostic, DiagnosticSeverity};

/// The structured render result (D018 / CE5).
///
/// `ok == false` means the document could not be rendered as specified: the
/// `errors` list says why and `html` is empty — a partial document is never
/// returned as if it were valid. `warnings` are reported degradations that
/// still render (missing optional values, layout overflow, PDF glyph
/// substitution).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderResult {
    pub ok: bool,
    pub html: String,
    pub warnings: Vec<Diagnostic>,
    pub errors: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    UnsupportedFormatVersion(String),
    /// The document could not be loaded (invalid JSON, legacy migration
    /// failure, unsupported version or v2 validation errors). The message is
    /// the reader's loud diagnostic.
    Template(String),
}

impl RenderError {
    /// The structured form of the load failure (D018 / CE5).
    pub fn diagnostic(&self) -> Diagnostic {
        match self {
            RenderError::UnsupportedFormatVersion(version) => Diagnostic::error(
                codes::TEMPLATE_VERSION,
                format!(
                    "unsupported schemaVersion {version:?}; this runtime accepts {:?}",
                    SUPPORTED_FORMAT_VERSIONS
                ),
            ),
            RenderError::Template(message) => {
                Diagnostic::error(codes::TEMPLATE_INVALID, message.clone())
            }
        }
    }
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
    options: &RenderOptions,
) -> Result<RenderResult, RenderError> {
    render_to_html_with_variables(ir, data, options, &[])
}

/// The variable-aware form of [`render_to_html`] (D018 / CE3): the v2 template
/// path passes `variables[]`; the legacy entry point passes none.
pub fn render_to_html_with_variables(
    ir: &ProjectIr,
    data: &Value,
    options: &RenderOptions,
    variables: &[VariableDef],
) -> Result<RenderResult, RenderError> {
    render_to_html_with_kinds(
        ir,
        data,
        options,
        variables,
        &std::collections::HashMap::new(),
        &std::collections::HashSet::new(),
    )
}

/// The CE3 form of [`render_to_html`]: the v2 template path passes its
/// first-class variables and the gauge/sparkline/map nodes (the frozen v1
/// model has no payload slot for them). `required` carries the binding paths
/// the data model declares required (D019): an absent required value is an
/// error, an absent optional value is a `value.missing` warning plus the
/// explicit empty value.
pub fn render_to_html_with_kinds(
    ir: &ProjectIr,
    data: &Value,
    options: &RenderOptions,
    variables: &[VariableDef],
    special: &std::collections::HashMap<String, rpt_core::v2::Node>,
    required: &std::collections::HashSet<String>,
) -> Result<RenderResult, RenderError> {
    render_to_html_with_kinds_and_styles(
        ir,
        data,
        options,
        variables,
        special,
        required,
        &std::collections::HashMap::new(),
    )
}

/// The PR5 form of [`render_to_html_with_kinds`]: the v2 template path passes
/// the document's `node.styleWhen[]` rules as a side map keyed by node id (the
/// adapted v1 execution model has no slot for them). The rules execute at each
/// placement with the same expression engine as the rest of the render.
pub fn render_to_html_with_kinds_and_styles(
    ir: &ProjectIr,
    data: &Value,
    _options: &RenderOptions,
    variables: &[VariableDef],
    special: &std::collections::HashMap<String, rpt_core::v2::Node>,
    required: &std::collections::HashSet<String>,
    style_when: &std::collections::HashMap<String, Vec<rpt_core::v2::StyleWhenRule>>,
) -> Result<RenderResult, RenderError> {
    if !LEGACY_EXECUTION_VERSIONS.contains(&ir.schema_version.as_str()) {
        return Err(RenderError::UnsupportedFormatVersion(
            ir.schema_version.clone(),
        ));
    }
    let (body, diagnostics) = match ir.layout {
        Layout::Positioned => {
            render_positioned_body(ir, data, variables, special, required, style_when)
        }
        Layout::Flow => {
            let engine = TotalEngine::build(ir, data);
            let mut exprs = ExprsEngine::new(data);
            exprs.with_variables(variables.to_vec());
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
                required,
                diagnostics: Vec::new(),
                lines: Vec::new(),
            };
            let mut root = resolve_document(ir);
            apply_special_kinds(&mut root, special);
            apply_style_when(&mut root, style_when);
            for node in root_children(&root) {
                renderer.render(&node, 1);
            }
            let lines = std::mem::take(&mut renderer.lines);
            let mut diagnostics = std::mem::take(&mut renderer.diagnostics);
            drop(renderer);
            diagnostics.extend(exprs.take_variable_diagnostics());
            (lines.join("\n"), diagnostics)
        }
    };
    let (warnings, errors) = split_diagnostics(diagnostics);
    if !errors.is_empty() {
        // A construct error fails the render: no partial HTML is returned.
        return Ok(RenderResult {
            ok: false,
            html: String::new(),
            warnings,
            errors,
        });
    }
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
    Ok(RenderResult {
        ok: true,
        html,
        warnings,
        errors,
    })
}

/// Splits the collected diagnostics into `(warnings, errors)` keeping the
/// collection order inside each list.
pub(crate) fn split_diagnostics(
    diagnostics: Vec<Diagnostic>,
) -> (Vec<Diagnostic>, Vec<Diagnostic>) {
    diagnostics.into_iter().partition(Diagnostic::is_warning)
}

/// The diagnostic of an absent bound value (D018 / CE5): a required path
/// (declared by the data model, D019) is an error; an optional path is a
/// `value.missing` warning and the explicit empty value renders.
pub(crate) fn missing_value_diagnostic(
    node_id: &str,
    path: &str,
    required: &std::collections::HashSet<String>,
) -> Diagnostic {
    if required.contains(path) {
        Diagnostic::error(
            codes::VALUE_REQUIRED,
            format!("field \"{node_id}\" is bound to required path {path:?} but the data has no value there"),
        )
        .at_node(node_id)
        .at_field(path)
    } else {
        Diagnostic::warning(
            codes::VALUE_MISSING,
            format!(
                "field \"{node_id}\" is bound to optional path {path:?}; the empty value renders"
            ),
        )
        .at_node(node_id)
        .at_field(path)
    }
}

/// The diagnostic of an expression binding that evaluated to no value: the
/// empty value renders with a `value.missing` warning (an expression carries
/// no declared requirement).
pub(crate) fn missing_expr_diagnostic(node_id: &str) -> Diagnostic {
    Diagnostic::warning(
        codes::VALUE_MISSING,
        format!("expression of \"{node_id}\" evaluated to no value; the empty value renders"),
    )
    .at_node(node_id)
}

/// One inline dynamic run's rendered text (PR2, docs/FORMAT.md §Runs): a
/// `fieldPath` resolves with the field's declared format (missing → empty +
/// the same diagnostic a field node emits); an `expr` evaluates raw (missing →
/// empty + warning, failure → structured error). Literal runs never reach here.
pub(crate) fn run_value(
    fields: &[rpt_core::Field],
    run: &rpt_core::TextRun,
    node_id: &str,
    path_value: Option<&Value>,
    expr_value: Option<Result<Value, String>>,
    required: &std::collections::HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> String {
    if let Some(path) = &run.field_path {
        return match path_value.filter(|value| !value.is_null()) {
            Some(value) => format_or_raw(rpt_core::field_format_for(fields, path), value),
            None => {
                diagnostics.push(missing_value_diagnostic(node_id, path, required));
                String::new()
            }
        };
    }
    match expr_value {
        Some(Ok(value)) => {
            if value.is_null() {
                diagnostics.push(missing_expr_diagnostic(node_id));
                String::new()
            } else {
                value_to_string(&value)
            }
        }
        Some(Err(message)) => {
            diagnostics.push(
                Diagnostic::error(
                    codes::EXPR_FAILED,
                    format!("expression of run in \"{node_id}\" failed: {message}"),
                )
                .at_node(node_id),
            );
            String::new()
        }
        None => String::new(),
    }
}

/// A run list with the inline dynamic runs resolved to literal text and the
/// `"\n"`/literal page tokens substituted for the render cursor (PR2). The
/// paragraph attributes and per-run styles ride through untouched; the caller
/// renders the result with the shared HTML generator.
pub(crate) fn resolve_runs(
    runs: &[rpt_core::TextRun],
    page: Option<(usize, usize)>,
    mut resolve: impl FnMut(&rpt_core::TextRun) -> String,
) -> Vec<rpt_core::TextRun> {
    runs.iter()
        .map(|run| {
            let mut out = run.clone();
            if run.is_dynamic() {
                out.text = resolve(run);
                out.field_path = None;
                out.expr = None;
            } else if let Some((page, total_pages)) = page {
                out.text = substitute_page_tokens(&run.text, page, total_pages);
            }
            out
        })
        .collect()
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
fn render_positioned_body(
    ir: &ProjectIr,
    data: &Value,
    variables: &[VariableDef],
    special: &std::collections::HashMap<String, rpt_core::v2::Node>,
    required: &std::collections::HashSet<String>,
    style_when: &std::collections::HashMap<String, Vec<rpt_core::v2::StyleWhenRule>>,
) -> (String, Vec<Diagnostic>) {
    // One expression engine per positioned render: the paginator evaluated the
    // visibility guards on it (placement time), the backend keeps evaluating
    // the value scripts on the same cursor (D014 / WP7).
    let (doc, engine, mut exprs) = positioned::paginate(ir, data, variables, special, style_when);
    let mut diagnostics = doc.diagnostics;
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
                PositionedRender {
                    data,
                    ir,
                    fields: &ir.fields,
                    engine: &engine,
                    exprs: &mut exprs,
                    total_pages: doc.page_count,
                    assets: &assets,
                    required,
                    diagnostics: &mut diagnostics,
                },
            ) {
                open.push(item.depth);
            }
        }
        while open.pop().is_some() {
            lines.push("</div>".to_string());
        }
        lines.push("</section>".to_string());
    }
    diagnostics.extend(exprs.take_variable_diagnostics());
    (lines.join("\n"), diagnostics)
}

/// The positioned HTML render context: the document/data registries, the
/// shared total/expression engines and the diagnostics sink.
struct PositionedRender<'a, 'b, 'd> {
    data: &'a Value,
    ir: &'a rpt_core::ProjectIr,
    fields: &'a [rpt_core::Field],
    engine: &'a TotalEngine<'d>,
    exprs: &'b mut ExprsEngine,
    total_pages: usize,
    assets: &'a std::collections::HashMap<String, String>,
    required: &'a std::collections::HashSet<String>,
    diagnostics: &'b mut Vec<Diagnostic>,
}

/// One item: containers open a box (children nest inside by depth), leaves are
/// self-contained. Frame geometry follows the depth rule: a page-level box
/// (depth 0) is offset by the page margins because placement coordinates are
/// relative to the content box, while a nested box is positioned against its
/// parent's absolute box — its own frame offsets are already parent-relative.
fn emit_positioned_item(
    lines: &mut Vec<String>,
    item: &Placed,
    m: &rpt_core::Margins,
    ctx: PositionedRender<'_, '_, '_>,
) -> bool {
    let PositionedRender {
        data,
        ir,
        fields,
        engine,
        exprs,
        total_pages,
        assets,
        required,
        diagnostics,
    } = ctx;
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
            // PR3 grow-to-fit: the paginator measured the content height.
            let height = item.height.unwrap_or_else(|| frame.height.as_f64());
            format!(
                "left:{}mm;top:{}mm;width:{}mm;height:{}mm;",
                mm_num(left),
                mm_num(top),
                mm_num(frame.width.as_f64()),
                mm_num(height)
            )
        }
        None => String::new(),
    };
    let effective = {
        let input = ExprInput {
            scopes: &item.scopes,
            rows: item.rows,
            row_index: item.row_index,
            page: Some(item.display_page),
            total_pages: Some(total_pages),
            groups: &[],
            row: None,
        };
        crate::exprs::effective_style_hints(&item.node, exprs, engine, input, diagnostics)
    };
    let hints = style_attr(effective.as_ref());
    let style = if hints.is_empty() {
        frame_css
    } else {
        let decls = hints.trim_start_matches(" style=\"").trim_end_matches('"');
        format!("{frame_css}{decls}")
    };
    // PR3 (docs/FORMAT.md §Layout behavior tokens): the rotation declarations
    // override the frame width/height for 90/270 and rotate the swapped box
    // back onto the frame.
    let rotation = effective
        .as_ref()
        .map(rpt_core::NodeStyle::text_rotation_deg)
        .unwrap_or(0);
    let style = match rpt_export_core::resolve::node_frame(&item.node) {
        Some(frame) if rotation != 0 => {
            let mut style = style;
            if !style.is_empty() && !style.ends_with(';') {
                style.push(';');
            }
            style.push_str(&rpt_export_core::css::rotation_css(
                rotation,
                frame.width.as_f64(),
                frame.height.as_f64(),
            ));
            style
        }
        _ => style,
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
            let node_key = node_id(&item.node);
            // Body page tokens resolve against the runtime's page cursor;
            // inline dynamic runs resolve with the placement's row scopes and
            // print state (PR2, docs/FORMAT.md §Runs).
            let body = match runs {
                Some(runs) => {
                    let resolved = resolve_runs(
                        runs,
                        Some((item.display_page.saturating_sub(1), total_pages)),
                        |run| {
                            let path_value = run
                                .field_path
                                .as_deref()
                                .and_then(|path| resolve_path(path, &item.scopes, data));
                            let expr_value = run.expr.as_ref().map(|expr| {
                                let input = ExprInput {
                                    scopes: &item.scopes,
                                    rows: item.rows,
                                    row_index: item.row_index,
                                    page: Some(item.display_page),
                                    total_pages: Some(total_pages),
                                    groups: &[],
                                    row: None,
                                };
                                exprs.eval(&expr.source, engine, input)
                            });
                            run_value(
                                fields,
                                run,
                                node_key,
                                path_value,
                                expr_value,
                                required,
                                diagnostics,
                            )
                        },
                    );
                    rpt_export_core::css::runs_to_html(&resolved)
                }
                None => escape_html(&substitute_page_tokens(
                    text.as_str(),
                    item.display_page.saturating_sub(1),
                    total_pages,
                )),
            };
            lines.push(format!(
                "<p class=\"rs-abs rs-text\" data-node-id=\"{}\"{}>{body}</p>",
                id, tag
            ));
        }
        ResolvedNode::Image { .. } => {
            // D014 / WP9 + D018 / CE5 (docs/FORMAT.md §Images): the data URI
            // embeds the media. An unresolvable image is a construct error —
            // never an empty box.
            let image_id = node_id(&item.node).to_string();
            let uri = image_uri(&item.node, data, &item.scopes, assets);
            if uri.is_none() {
                let asset_ref = rpt_export_core::resolve::node_asset_id(&item.node);
                match asset_ref {
                    // No source at all: the optional image is absent — the
                    // explicit empty value renders with a warning.
                    None => diagnostics.push(
                        Diagnostic::warning(
                            codes::VALUE_MISSING,
                            format!("image \"{image_id}\" carries no image source; the empty value renders"),
                        )
                        .at_node(image_id.clone()),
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
                                format!("image \"{image_id}\" carries no resolvable image data"),
                            )
                            .at_node(image_id.clone()),
                        );
                    }
                }
            }
            lines.push(rpt_export_core::tables::image_html(
                &image_id,
                uri.as_deref(),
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
                page: item.display_page,
                total_pages,
                assets,
                required,
                diagnostics,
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
                match engine.display_value(
                    &node_id_str,
                    &item.scopes,
                    Some(item.display_page.saturating_sub(1)),
                ) {
                    Ok(value) => lines.push(format!(
                        "<span class=\"rs-abs rs-field\" data-node-id=\"{}\"{}>{}</span>",
                        id,
                        tag,
                        escape_html(&substitute_page_tokens(
                            &format_or_raw(format.as_ref(), &value),
                            item.display_page,
                            total_pages
                        ))
                    )),
                    Err(message) => diagnostics.push(
                        Diagnostic::error(codes::TOTAL_FAILED, message)
                            .at_node(node_id_str.clone()),
                    ),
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
                    page: Some(item.display_page),
                    total_pages: Some(total_pages),
                    groups: &[],
                    row: None,
                };
                match exprs.eval(source, engine, input) {
                    Ok(value) => {
                        if value.is_null() {
                            diagnostics.push(missing_expr_diagnostic(&node_id_str));
                        }
                        lines.push(format!(
                            "<span class=\"rs-abs rs-field\" data-node-id=\"{}\"{}>{}</span>",
                            id,
                            tag,
                            escape_html(&value_to_string(&value))
                        ));
                    }
                    Err(message) => diagnostics.push(
                        Diagnostic::error(
                            codes::EXPR_FAILED,
                            format!("expression of field \"{node_id_str}\" failed: {message}"),
                        )
                        .at_node(node_id_str.clone()),
                    ),
                }
            } else {
                match path {
                    Some(path) => {
                        let value = resolve_path(path.as_str(), &item.scopes, data)
                            .filter(|value| !value.is_null());
                        if value.is_none() {
                            diagnostics.push(missing_value_diagnostic(&node_id_str, path, required));
                        }
                        lines.push(format!(
                            "<span class=\"rs-abs rs-field\" data-node-id=\"{}\"{}>{}</span>",
                            id,
                            tag,
                            escape_html(
                                &value
                                    .map(|value| substitute_page_tokens(
                                        &format_or_raw(format.as_ref(), value),
                                        item.display_page,
                                        total_pages
                                    ))
                                    .unwrap_or_default()
                            )
                        ));
                    }
                    None => diagnostics.push(
                        Diagnostic::error(
                            codes::FIELD_UNBOUND,
                            format!("field \"{node_id_str}\" has no binding (no fieldPath, no expression)"),
                        )
                        .at_node(node_id_str.clone()),
                    ),
                }
            }
        }
        ResolvedNode::Checkbox { path, expr, .. } => {
            // D014 / WP10 + D018 / CE5 (docs/FORMAT.md §Checkbox): the native
            // input in the frame box; the value must be a JSON boolean.
            // Anything else is a construct error, never a guessed checkbox.
            let node_id_str = node_id(&item.node).to_string();
            let checked = match (expr, path) {
                (Some(source), _) => {
                    let input = ExprInput {
                        scopes: &item.scopes,
                        rows: item.rows,
                        row_index: item.row_index,
                        page: Some(item.display_page),
                        total_pages: Some(total_pages),
                        groups: &[],
                        row: None,
                    };
                    match exprs.eval(source, engine, input) {
                        Ok(value) => match checkbox_bool(&value) {
                            Some(b) => b,
                            None => {
                                diagnostics.push(
                                    Diagnostic::error(
                                        codes::CHECKBOX_FAILED,
                                        format!(
                                            "checkbox \"{id}\" resolved to a non-boolean value"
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
                                    format!("expression of checkbox \"{id}\" failed: {message}"),
                                )
                                .at_node(node_id_str.clone()),
                            );
                            false
                        }
                    }
                }
                (None, Some(path)) => match resolve_path(path.as_str(), &item.scopes, data) {
                    Some(value) => match checkbox_bool(value) {
                        Some(b) => b,
                        None => {
                            diagnostics.push(
                                Diagnostic::error(
                                    codes::CHECKBOX_FAILED,
                                    format!("checkbox \"{id}\" is bound to a non-boolean value"),
                                )
                                .at_node(node_id_str.clone())
                                .at_field(path.as_str()),
                            );
                            false
                        }
                    },
                    None => {
                        diagnostics.push(missing_value_diagnostic(&node_id_str, path, required));
                        false
                    }
                },
                _ => {
                    diagnostics.push(
                        Diagnostic::error(
                            codes::CHECKBOX_FAILED,
                            format!(
                                "checkbox \"{id}\" has no binding (no fieldPath, no expression)"
                            ),
                        )
                        .at_node(node_id_str.clone()),
                    );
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
            // D014 / WP10 + D018 / CE5 (docs/FORMAT.md §Barcode): the symbol
            // fills the frame box — the inner SVG stretches over it. Every
            // unresolved value is a structured error, never an empty box.
            let node_id_str = node_id(&item.node).to_string();
            let matrix = barcode_value_matrix(
                &node_id_str,
                *symbology,
                path.as_deref(),
                expr.as_deref(),
                BarcodeState {
                    data,
                    scopes: &item.scopes,
                    rows: item.rows,
                    row_index: item.row_index,
                    page: Some(item.display_page),
                    total_pages: Some(total_pages),
                    engine,
                    exprs,
                    diagnostics,
                },
            );
            if let Some(m) = matrix {
                lines.push(format!(
                    "<div class=\"rs-abs rs-barcode\" data-node-id=\"{id}\"{tag}>{}</div>",
                    crate::barcode::barcode_svg_fill(&m)
                ));
            }
        }
        ResolvedNode::Crosstab { def, .. } => {
            // D014 / WP10 + D018 / CE5 (docs/FORMAT.md §Crosstab): the matrix
            // aggregates over the row source; a missing source is an error.
            let node_id_str = node_id(&item.node).to_string();
            let matrix = crate::crosstab::crosstab_matrix(ir, data, def, &node_id_str, diagnostics);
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
            // D014 / WP10 + D018 / CE5 (docs/FORMAT.md §Chart): the points
            // aggregate over the row source; a missing source is an error.
            let node_id_str = node_id(&item.node).to_string();
            let points = crate::chart::chart_points(ir, data, def, &node_id_str, diagnostics);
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
        ResolvedNode::Gauge { def, .. } => {
            let node_id_str = node_id(&item.node).to_string();
            let frame = rpt_export_core::resolve::node_frame(&item.node);
            let (width_mm, height_mm) = match frame {
                Some(f) => (f.width.as_f64(), f.height.as_f64()),
                None => (content_width_mm(ir), crate::gauge::GAUGE_FLOW_HEIGHT_MM),
            };
            let value = crate::eval::resolve_path(&def.value_path, item.scopes.as_slice(), data);
            lines.push(visual_gauge_svg(
                ir,
                def,
                value,
                VisualBox {
                    id: &node_id_str,
                    style: &style,
                    width: width_mm,
                    height: height_mm,
                },
                diagnostics,
            ));
        }
        ResolvedNode::Sparkline { def, .. } => {
            let node_id_str = node_id(&item.node).to_string();
            let frame = rpt_export_core::resolve::node_frame(&item.node);
            let (width_mm, height_mm) = match frame {
                Some(f) => (f.width.as_f64(), f.height.as_f64()),
                None => (
                    content_width_mm(ir),
                    crate::sparkline::SPARKLINE_FLOW_HEIGHT_MM,
                ),
            };
            lines.push(visual_sparkline_svg(
                ir,
                data,
                def,
                VisualBox {
                    id: &node_id_str,
                    style: &style,
                    width: width_mm,
                    height: height_mm,
                },
                diagnostics,
            ));
        }
        ResolvedNode::Map { def, .. } => {
            let node_id_str = node_id(&item.node).to_string();
            let frame = rpt_export_core::resolve::node_frame(&item.node);
            let (width_mm, height_mm) = match frame {
                Some(f) => (f.width.as_f64(), f.height.as_f64()),
                None => (content_width_mm(ir), crate::map::MAP_FLOW_HEIGHT_MM),
            };
            lines.push(visual_map_svg(
                ir,
                data,
                def,
                VisualBox {
                    id: &node_id_str,
                    style: &style,
                    width: width_mm,
                    height: height_mm,
                },
                diagnostics,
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

/// The boolean verdict of a checkbox value (D014 / WP10, docs/FORMAT.md
/// §Checkbox): strictly boolean — a checkbox bound to a non-boolean value
/// renders unchecked and warns; truthiness is never guessed.
pub(crate) fn checkbox_bool(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

/// The print state and registries one barcode leaf resolves against.
pub(crate) struct BarcodeState<'a, 'b> {
    pub(crate) data: &'a Value,
    pub(crate) scopes: &'b [Scope<'a>],
    pub(crate) rows: Option<&'a [Value]>,
    pub(crate) row_index: Option<usize>,
    pub(crate) page: Option<usize>,
    pub(crate) total_pages: Option<usize>,
    pub(crate) engine: &'b TotalEngine<'a>,
    pub(crate) exprs: &'b mut ExprsEngine,
    pub(crate) diagnostics: &'b mut Vec<Diagnostic>,
}

/// The barcode node's value → module matrix (D014 / WP10 + D018 / CE5,
/// docs/FORMAT.md §Barcode): expr → engine, path → data (loop-alias-first like
/// a field). The value must be text — strings as-is, numbers through the same
/// deterministic `value_to_string` fields render with. Every other outcome is
/// a structured error (`barcode.failed` / `expr.failed`); the symbol is never
/// guessed and no empty box substitutes it.
pub(crate) fn barcode_value_matrix(
    id: &str,
    symbology: rpt_core::BarcodeSymbology,
    path: Option<&str>,
    expr: Option<&str>,
    state: BarcodeState<'_, '_>,
) -> Option<BarcodeMatrix> {
    let BarcodeState {
        data,
        scopes,
        rows,
        row_index,
        page,
        total_pages,
        engine,
        exprs,
        diagnostics,
    } = state;
    if let Some(source) = expr {
        let input = ExprInput {
            scopes,
            rows,
            row_index,
            page,
            total_pages,
            groups: &[],
            row: None,
        };
        return match exprs.eval(source, engine, input) {
            Ok(value) => match crate::barcode::barcode_value_string(&value) {
                Some(text) => encode_barcode(id, symbology, &text, diagnostics),
                None => {
                    diagnostics.push(
                        Diagnostic::error(
                            codes::BARCODE_FAILED,
                            format!("barcode \"{id}\" resolved to a non-text value"),
                        )
                        .at_node(id),
                    );
                    None
                }
            },
            Err(message) => {
                diagnostics.push(
                    Diagnostic::error(
                        codes::EXPR_FAILED,
                        format!("expression of barcode \"{id}\" failed: {message}"),
                    )
                    .at_node(id),
                );
                None
            }
        };
    }
    match path {
        Some(path) => {
            match resolve_path(path, scopes, data) {
                Some(value) => match crate::barcode::barcode_value_string(value) {
                    Some(text) => encode_barcode(id, symbology, &text, diagnostics),
                    None => {
                        diagnostics.push(
                            Diagnostic::error(
                                codes::BARCODE_FAILED,
                                format!("barcode \"{id}\" is bound to a non-text value"),
                            )
                            .at_node(id)
                            .at_field(path),
                        );
                        None
                    }
                },
                None => {
                    diagnostics.push(
                    Diagnostic::error(
                        codes::BARCODE_FAILED,
                        format!("barcode \"{id}\" is bound to {path:?} but the data has no value there"),
                    )
                    .at_node(id)
                    .at_field(path),
                );
                    None
                }
            }
        }
        None => {
            diagnostics.push(
                Diagnostic::error(
                    codes::BARCODE_FAILED,
                    format!("barcode \"{id}\" has no binding (no fieldPath, no expression)"),
                )
                .at_node(id),
            );
            None
        }
    }
}

/// Encode one resolved value; an encoder rejection (charset, length, check
/// digit) is a structured `barcode.failed` error.
fn encode_barcode(
    id: &str,
    symbology: rpt_core::BarcodeSymbology,
    text: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<BarcodeMatrix> {
    match crate::barcode::barcode_modules(symbology, text) {
        Ok(matrix) => Some(matrix),
        Err(message) => {
            diagnostics.push(
                Diagnostic::error(
                    codes::BARCODE_FAILED,
                    format!("barcode \"{id}\" could not be encoded ({message})"),
                )
                .at_node(id),
            );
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
    required: &'a std::collections::HashSet<String>,
    diagnostics: &'a mut Vec<Diagnostic>,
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
                groups: &[],
                row: None,
            };
            let diagnostics_ref: &mut Vec<Diagnostic> = self.diagnostics;
            let outcome = crate::exprs::visibility_outcome(
                &id,
                Some(visibility),
                self.exprs,
                self.engine,
                input,
                diagnostics_ref,
            );
            match outcome {
                crate::exprs::GuardOutcome::Render => {}
                crate::exprs::GuardOutcome::Hidden => return,
                // The guard failure is already a structured error; the render
                // fails as a whole, so nothing is emitted for the node.
                crate::exprs::GuardOutcome::HiddenDegraded => return,
            }
        }
        // Rich runs (D014 / WP9 + PR2, docs/FORMAT.md §Runs): inline dynamic
        // runs resolve with the placement's row scopes and page cursor.
        if let ResolvedNode::Text {
            runs: Some(runs), ..
        } = node
        {
            let fields = self.fields;
            let data = self.data;
            let scopes = self.scopes;
            let rows = self.rows;
            let row_index = self.row_index;
            let engine = self.engine;
            let exprs = &mut *self.exprs;
            let required = self.required;
            let diagnostics = &mut *self.diagnostics;
            let page = self.page;
            let total_pages = self.total_pages;
            let resolved = resolve_runs(runs, Some((page, total_pages)), |run| {
                let path_value = run
                    .field_path
                    .as_deref()
                    .and_then(|path| resolve_path(path, scopes, data));
                let expr_value = run.expr.as_ref().map(|expr| {
                    let input = ExprInput {
                        scopes,
                        rows,
                        row_index,
                        page: Some(page + 1),
                        total_pages: Some(total_pages),
                        groups: &[],
                        row: None,
                    };
                    exprs.eval(&expr.source, engine, input)
                });
                run_value(
                    fields,
                    run,
                    &id,
                    path_value,
                    expr_value,
                    required,
                    diagnostics,
                )
            });
            out.push(rpt_export_core::css::runs_to_html(&resolved));
            return;
        }
        match node {
            // Runs returned above (resolved + rendered); plain text keeps the
            // page-token substitution.
            ResolvedNode::Text {
                text, runs: None, ..
            } => out.push(escape_html(&substitute_page_tokens(
                text.as_str(),
                self.page,
                self.total_pages,
            ))),
            ResolvedNode::Text { runs: Some(_), .. } => {}
            ResolvedNode::Image { .. } => {
                let uri = image_uri(node, self.data, &[], self.assets);
                if uri.is_none() {
                    match rpt_export_core::resolve::node_asset_id(node) {
                        None => self.diagnostics.push(
                            Diagnostic::warning(
                                codes::VALUE_MISSING,
                                format!(
                                    "image \"{id}\" carries no image source; the empty value renders"
                                ),
                            )
                            .at_node(id.clone()),
                        ),
                        Some(asset) => {
                            let data_bound =
                                asset.starts_with(rpt_core::v2::IMAGE_DATA_PATH_PREFIX);
                            self.diagnostics.push(
                                Diagnostic::error(
                                    if data_bound {
                                        codes::IMAGE_DATA
                                    } else {
                                        codes::IMAGE_ASSET
                                    },
                                    format!("image \"{id}\" carries no resolvable image data"),
                                )
                                .at_node(id.clone()),
                            );
                        }
                    }
                }
                out.push(rpt_export_core::tables::image_html(&id, uri.as_deref(), ""));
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
                    required: self.required,
                    diagnostics: self.diagnostics,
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
                let matrix = crate::crosstab::crosstab_matrix(
                    self.ir,
                    self.data,
                    def,
                    &id,
                    self.diagnostics,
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
                // over the row source; a chart inside a table cell has no
                // pinned width — the SVG scales horizontally over 100% (the
                // documented degradation of the cell case).
                let points =
                    crate::chart::chart_points(self.ir, self.data, def, &id, self.diagnostics);
                let shapes = crate::chart::chart_shapes(
                    &points,
                    content_width_mm(self.ir),
                    crate::chart::CHART_FLOW_HEIGHT_MM,
                );
                out.push(crate::chart::chart_svg(&id, "", &shapes, None));
            }
            ResolvedNode::Gauge { def, .. } => {
                let value = crate::eval::resolve_path(&def.value_path, &[], self.data);
                out.push(visual_gauge_svg(
                    self.ir,
                    def,
                    value,
                    VisualBox {
                        id: &id,
                        style: "",
                        width: content_width_mm(self.ir),
                        height: crate::gauge::GAUGE_FLOW_HEIGHT_MM,
                    },
                    self.diagnostics,
                ));
            }
            ResolvedNode::Sparkline { def, .. } => {
                out.push(visual_sparkline_svg(
                    self.ir,
                    self.data,
                    def,
                    VisualBox {
                        id: &id,
                        style: "",
                        width: content_width_mm(self.ir),
                        height: crate::sparkline::SPARKLINE_FLOW_HEIGHT_MM,
                    },
                    self.diagnostics,
                ));
            }
            ResolvedNode::Map { def, .. } => {
                out.push(visual_map_svg(
                    self.ir,
                    self.data,
                    def,
                    VisualBox {
                        id: &id,
                        style: "",
                        width: content_width_mm(self.ir),
                        height: crate::map::MAP_FLOW_HEIGHT_MM,
                    },
                    self.diagnostics,
                ));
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
                            self.diagnostics.push(
                                Diagnostic::error(codes::TOTAL_FAILED, message).at_node(id.clone()),
                            );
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
                        groups: &[],
                        row: None,
                    };
                    match self.exprs.eval(source, self.engine, input) {
                        Ok(value) => {
                            if value.is_null() {
                                self.diagnostics.push(missing_expr_diagnostic(&id));
                            }
                            out.push(escape_html(&value_to_string(&value)));
                        }
                        Err(message) => {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    codes::EXPR_FAILED,
                                    format!("expression of field \"{id}\" failed: {message}"),
                                )
                                .at_node(id.clone()),
                            );
                        }
                    }
                    return;
                }
                match path {
                    Some(path) => {
                        let value = resolve_path(path.as_str(), self.scopes, self.data)
                            .filter(|value| !value.is_null());
                        if value.is_none() {
                            self.diagnostics.push(missing_value_diagnostic(
                                &id,
                                path,
                                self.required,
                            ));
                        }
                        out.push(escape_html(
                            &value
                                .map(|value| {
                                    substitute_page_tokens(
                                        &format_or_raw(format.as_ref(), value),
                                        self.page,
                                        self.total_pages,
                                    )
                                })
                                .unwrap_or_default(),
                        ));
                    }
                    None => {
                        self.diagnostics.push(
                            Diagnostic::error(
                                codes::FIELD_UNBOUND,
                                format!(
                                    "field \"{id}\" has no binding (no fieldPath, no expression)"
                                ),
                            )
                            .at_node(id.clone()),
                        );
                    }
                }
            }
            ResolvedNode::Checkbox { path, expr, .. } => {
                // D014 / WP10 + D018 / CE5 (docs/FORMAT.md §Checkbox): cell
                // leaves evaluate like positioned leaves — the value must be a
                // JSON boolean; anything else is a structured error.
                let checked = match (expr, path) {
                    (Some(source), _) => {
                        let input = ExprInput {
                            scopes: self.scopes,
                            rows: self.rows,
                            row_index: self.row_index,
                            page: Some(self.page + 1),
                            total_pages: Some(self.total_pages),
                            groups: &[],
                            row: None,
                        };
                        match self.exprs.eval(source, self.engine, input) {
                            Ok(value) => match checkbox_bool(&value) {
                                Some(b) => b,
                                None => {
                                    self.diagnostics.push(
                                        Diagnostic::error(
                                            codes::CHECKBOX_FAILED,
                                            format!(
                                                "checkbox \"{id}\" resolved to a non-boolean value"
                                            ),
                                        )
                                        .at_node(id.clone()),
                                    );
                                    false
                                }
                            },
                            Err(message) => {
                                self.diagnostics.push(
                                    Diagnostic::error(
                                        codes::EXPR_FAILED,
                                        format!(
                                            "expression of checkbox \"{id}\" failed: {message}"
                                        ),
                                    )
                                    .at_node(id.clone()),
                                );
                                false
                            }
                        }
                    }
                    (None, Some(path)) => {
                        match resolve_path(path.as_str(), self.scopes, self.data) {
                            Some(value) => match checkbox_bool(value) {
                                Some(b) => b,
                                None => {
                                    self.diagnostics.push(
                                        Diagnostic::error(
                                            codes::CHECKBOX_FAILED,
                                            format!(
                                                "checkbox \"{id}\" is bound to a non-boolean value"
                                            ),
                                        )
                                        .at_node(id.clone())
                                        .at_field(path.as_str()),
                                    );
                                    false
                                }
                            },
                            None => {
                                self.diagnostics.push(missing_value_diagnostic(
                                    &id,
                                    path,
                                    self.required,
                                ));
                                false
                            }
                        }
                    }
                    _ => {
                        self.diagnostics.push(
                            Diagnostic::error(
                                codes::CHECKBOX_FAILED,
                                format!(
                                    "checkbox \"{id}\" has no binding (no fieldPath, no expression)"
                                ),
                            )
                            .at_node(id.clone()),
                        );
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
                    BarcodeState {
                        data: self.data,
                        scopes: self.scopes,
                        rows: self.rows,
                        row_index: self.row_index,
                        page: Some(self.page + 1),
                        total_pages: Some(self.total_pages),
                        engine: self.engine,
                        exprs: &mut *self.exprs,
                        diagnostics: &mut *self.diagnostics,
                    },
                );
                if let Some(m) = matrix {
                    out.push(crate::barcode::barcode_svg_natural(
                        &id,
                        "rs-barcode",
                        "",
                        &m,
                    ))
                }
            }
            ResolvedNode::Section { children, .. }
            | ResolvedNode::Repeat { children, .. }
            | ResolvedNode::Conditional { children, .. } => {
                // Cells carry leaf content (docs/FORMAT.md §Tables): a
                // container inside a cell is an unsupported construct.
                self.diagnostics.push(
                    Diagnostic::error(
                        codes::TABLE_CELL,
                        format!(
                            "a {} node sits inside a table cell; cells carry leaf content",
                            match node {
                                ResolvedNode::Section { .. } => "section",
                                ResolvedNode::Repeat { .. } => "repeat",
                                _ => "conditional",
                            }
                        ),
                    )
                    .at_node(id.clone()),
                );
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

// Value formatting (WP6, docs/FORMAT.md §Formatting; PR4): one shared
// implementation in `rpt_core::format` — the runtime, the expression engine
// (`format_value`) and the exporters execute the same closed grammar.
pub(crate) use rpt_core::format::{format_or_raw, value_to_string};

/// The frame one visual kind renders into: the node id, the resolved style
/// attribute and the box extents in millimetres.
struct VisualBox<'a> {
    id: &'a str,
    style: &'a str,
    width: f64,
    height: f64,
}

/// The gauge leaf's SVG (D018 / CE3, docs/FORMAT.md §Gauge): the value resolves
/// from the placement scopes; no numeric value warns `gaugeFailed` and the
/// scale renders without a needle.
fn visual_gauge_svg(
    _ir: &rpt_core::ProjectIr,
    def: &rpt_core::v2::GaugeDef,
    value: Option<&Value>,
    frame: VisualBox<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> String {
    let VisualBox {
        id,
        style,
        width,
        height,
    } = frame;
    let value = crate::gauge::gauge_value(def, value);
    if value.is_none() {
        diagnostics.push(
            Diagnostic::error(
                codes::GAUGE_FAILED,
                format!(
                    "gauge \"{id}\" has no numeric value at {:?}",
                    def.value_path
                ),
            )
            .at_node(id)
            .at_field(def.value_path.as_str()),
        );
    }
    crate::gauge::gauge_svg(id, style, def, value, width, height)
}

/// The sparkline leaf's SVG (D018 / CE3, docs/FORMAT.md §Sparkline): the points
/// aggregate over the row source through the shared chart walk.
fn visual_sparkline_svg(
    ir: &rpt_core::ProjectIr,
    data: &Value,
    def: &rpt_core::v2::SparklineDef,
    frame: VisualBox<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> String {
    let VisualBox {
        id,
        style,
        width,
        height,
    } = frame;
    let head = def
        .category_path
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let source = crate::crosstab::def_row_source(ir, &head);
    let missing = match &source {
        None => true,
        Some(source) => !matches!(
            crate::eval::collection_rows(data, &source.collection_path),
            Some(rows) if !rows.is_empty()
        ),
    };
    if missing {
        diagnostics.push(
            Diagnostic::error(
                codes::SPARKLINE_FAILED,
                format!(
                    "sparkline \"{id}\" has no row source at {:?}",
                    def.category_path
                ),
            )
            .at_node(id),
        );
        return crate::sparkline::sparkline_svg(
            id,
            style,
            def,
            &crate::chart::ChartPoints {
                kind: rpt_core::ChartKind::Line,
                categories: Vec::new(),
                series: Vec::new(),
            },
            width,
            height,
        );
    }
    let chart = crate::sparkline::chart_def_for(def);
    let points = crate::chart::chart_points(ir, data, &chart, id, diagnostics);
    crate::sparkline::sparkline_svg(id, style, def, &points, width, height)
}

/// The map leaf's SVG (D018 / CE3, docs/FORMAT.md §Map): the features and their
/// GeoJSON geometry are host data; the walk warns `mapFailed` per bad feature.
fn visual_map_svg(
    ir: &rpt_core::ProjectIr,
    data: &Value,
    def: &rpt_core::v2::MapDef,
    frame: VisualBox<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> String {
    let VisualBox {
        id,
        style,
        width,
        height,
    } = frame;
    let regions = crate::map::map_regions(ir, data, def, id, diagnostics);
    crate::map::map_svg(id, style, def, &regions, width, height)
}

/// The `src` of an image leaf (D014 / WP9 + D018 / CE3): a static asset id
/// resolves through the asset map; a data-bound image (the legacy-adapter
/// sentinel) resolves its path against the placement scopes and data.
pub(crate) fn image_uri(
    node: &ResolvedNode,
    data: &Value,
    scopes: &[Scope<'_>],
    assets: &std::collections::HashMap<String, String>,
) -> Option<String> {
    let asset = rpt_export_core::resolve::node_asset_id(node)?;
    if let Some(path) = asset.strip_prefix(rpt_core::v2::IMAGE_DATA_PATH_PREFIX) {
        let value = crate::eval::resolve_path(path, scopes, data)?;
        return crate::images::image_src_from_value(value);
    }
    assets.get(asset).cloned()
}

/// The CE3 visual kinds (D018): the frozen v1 node model has no gauge/
/// sparkline/map payload slot, so the template carries the v2 nodes and the
/// resolved tree substitutes them by id (frame/style/role/visibility stay the
/// adapted node's).
pub(crate) fn apply_special_kinds(
    node: &mut ResolvedNode,
    special: &std::collections::HashMap<String, rpt_core::v2::Node>,
) {
    if let Some(v2node) = special.get(rpt_export_core::resolve::node_id(node)) {
        let frame = rpt_export_core::resolve::node_frame(node).cloned();
        let style_hints = rpt_export_core::resolve::node_style_hints(node).cloned();
        let visibility = rpt_export_core::resolve::node_visibility(node).cloned();
        let role = match node {
            ResolvedNode::Section { role, .. } => *role,
            _ => None,
        };
        let id = rpt_export_core::resolve::node_id(node).to_string();
        *node = match v2node.kind {
            rpt_core::NodeKind::Gauge => ResolvedNode::Gauge {
                def: v2node.gauge.clone().unwrap_or(rpt_core::v2::GaugeDef {
                    kind: rpt_core::v2::GaugeKind::Arc,
                    value_path: String::new(),
                    min: 0.0,
                    max: 100.0,
                    bands: Vec::new(),
                    label: None,
                }),
                id,
                style_hints,
                frame,
                role,
                visibility,
                style_when: Vec::new(),
            },
            rpt_core::NodeKind::Sparkline => ResolvedNode::Sparkline {
                def: v2node
                    .sparkline
                    .clone()
                    .unwrap_or(rpt_core::v2::SparklineDef {
                        kind: rpt_core::v2::SparklineKind::Line,
                        category_path: String::new(),
                        value_path: String::new(),
                        agg: rpt_core::TotalKind::Sum,
                        markers: None,
                    }),
                id,
                style_hints,
                frame,
                role,
                visibility,
                style_when: Vec::new(),
            },
            rpt_core::NodeKind::Map => ResolvedNode::Map {
                def: v2node.map.clone().unwrap_or(rpt_core::v2::MapDef {
                    regions_path: String::new(),
                    name_path: String::new(),
                    value_path: String::new(),
                    geometry_path: String::new(),
                    palette: Vec::new(),
                    legend: None,
                }),
                id,
                style_hints,
                frame,
                role,
                visibility,
                style_when: Vec::new(),
            },
            _ => return,
        };
    }
    match node {
        ResolvedNode::Section { children, .. }
        | ResolvedNode::Repeat { children, .. }
        | ResolvedNode::Conditional { children, .. } => {
            for child in children {
                apply_special_kinds(child, special);
            }
        }
        ResolvedNode::Table { table, .. } => {
            for row in &mut table.rows {
                for cell in &mut row.cells {
                    for child in &mut cell.children {
                        apply_special_kinds(child, special);
                    }
                }
            }
        }
        _ => {}
    }
}

/// The conditional-style registry of a v2 document (`node.styleWhen[]`, PR5):
/// the runtime executes the adapted v1 model, so the rules ride a side map
/// keyed by node id (like `special`) and are attached to the resolved tree
/// before rendering.
pub(crate) fn apply_style_when(
    node: &mut ResolvedNode,
    map: &std::collections::HashMap<String, Vec<rpt_core::v2::StyleWhenRule>>,
) {
    if let Some(rules) = map.get(node_id(node)) {
        set_style_when(node, rules.clone());
    }
    match node {
        ResolvedNode::Section { children, .. }
        | ResolvedNode::Repeat { children, .. }
        | ResolvedNode::Conditional { children, .. } => {
            for child in children {
                apply_style_when(child, map);
            }
        }
        ResolvedNode::Table { table, .. } => {
            for row in &mut table.rows {
                for cell in &mut row.cells {
                    for child in &mut cell.children {
                        apply_style_when(child, map);
                    }
                }
            }
        }
        _ => {}
    }
    if let ResolvedNode::Repeat { groups, .. } = node {
        for group in groups {
            if let Some(band) = &mut group.header {
                apply_style_when(band, map);
            }
            if let Some(band) = &mut group.footer {
                apply_style_when(band, map);
            }
        }
    }
}

fn set_style_when(node: &mut ResolvedNode, rules: Vec<rpt_core::v2::StyleWhenRule>) {
    match node {
        ResolvedNode::Section { style_when, .. }
        | ResolvedNode::Text { style_when, .. }
        | ResolvedNode::Field { style_when, .. }
        | ResolvedNode::Repeat { style_when, .. }
        | ResolvedNode::Conditional { style_when, .. }
        | ResolvedNode::Image { style_when, .. }
        | ResolvedNode::Table { style_when, .. }
        | ResolvedNode::Checkbox { style_when, .. }
        | ResolvedNode::Barcode { style_when, .. }
        | ResolvedNode::Crosstab { style_when, .. }
        | ResolvedNode::Chart { style_when, .. }
        | ResolvedNode::Gauge { style_when, .. }
        | ResolvedNode::Sparkline { style_when, .. }
        | ResolvedNode::Map { style_when, .. } => *style_when = rules,
    }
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
    /// Binding paths the data model declares required (D019).
    required: &'a std::collections::HashSet<String>,
    diagnostics: Vec<Diagnostic>,
    lines: Vec<String>,
}

impl<'a> Renderer<'a> {
    fn resolve(&self, path: &str) -> Option<&'a Value> {
        resolve_path(path, &self.scopes, self.data)
    }

    /// The flow renderer's runs with inline dynamic runs resolved (PR2,
    /// docs/FORMAT.md §Runs): the field/expr binding rules are the node-level
    /// ones, evaluated on the same engine with the same row scopes.
    fn resolved_runs(
        &mut self,
        node_id: &str,
        runs: &[rpt_core::TextRun],
    ) -> Vec<rpt_core::TextRun> {
        let fields = self.fields;
        let data = self.data;
        let scopes = &self.scopes;
        let rows = self.rows;
        let row_index = self.row_index;
        let engine = self.engine;
        let exprs = &mut self.exprs;
        let required = self.required;
        let diagnostics = &mut self.diagnostics;
        resolve_runs(runs, None, |run| {
            let path_value = run
                .field_path
                .as_deref()
                .and_then(|path| resolve_path(path, scopes, data));
            let expr_value = run.expr.as_ref().map(|expr| {
                let input = ExprInput {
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
            run_value(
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

    fn error(&mut self, node_id: &str, code: &str, message: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::error(code, message).at_node(node_id));
    }

    fn render(&mut self, node: &ResolvedNode, depth: usize) {
        let pad = "  ".repeat(depth);
        let id = node_id(node);
        let effective = {
            let input = ExprInput {
                scopes: &self.scopes,
                rows: self.rows,
                row_index: self.row_index,
                page: None,
                total_pages: None,
                groups: &[],
                row: None,
            };
            crate::exprs::effective_style_hints(
                node,
                self.exprs,
                self.engine,
                input,
                &mut self.diagnostics,
            )
        };
        let style = style_attr(effective.as_ref());
        // Visibility guard (D014 / WP7 + D018 / CE5, docs/FORMAT.md
        // §Visibility): the node renders where the guard script is falsy —
        // evaluated on the same engine at the node's placement (row scopes
        // active). A failed guard is a structured error; the render fails as a
        // whole, so nothing is emitted for the node.
        if let Some(visibility) = node_visibility(node) {
            let input = ExprInput {
                scopes: &self.scopes,
                rows: self.rows,
                row_index: self.row_index,
                page: None,
                total_pages: None,
                groups: &[],
                row: None,
            };
            let outcome = crate::exprs::visibility_outcome(
                id,
                Some(visibility),
                self.exprs,
                self.engine,
                input,
                &mut self.diagnostics,
            );
            match outcome {
                crate::exprs::GuardOutcome::Render => {}
                crate::exprs::GuardOutcome::Hidden => return,
                crate::exprs::GuardOutcome::HiddenDegraded => return,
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
                    // Rich runs (D014 / WP9 + PR2, docs/FORMAT.md §Runs): the
                    // shared generator — spans carry the run's declarations,
                    // inline dynamic runs resolve here and render in flow.
                    Some(runs) => {
                        let resolved = self.resolved_runs(id, runs);
                        rpt_export_core::css::runs_to_html(&resolved)
                    }
                    None => escape_html(text.as_str()),
                };
                self.lines.push(format!(
                    "{pad}<p class=\"rs-text\" data-node-id=\"{}\"{style}>{body}</p>",
                    escape_html(id)
                ));
            }
            ResolvedNode::Image { .. } => {
                // D014 / WP9 + D018 / CE5 (docs/FORMAT.md §Images): the data
                // URI embeds the media; an unresolvable image is an error.
                let uri = image_uri(node, self.data, &self.scopes, self.assets);
                if uri.is_none() {
                    let asset_ref = rpt_export_core::resolve::node_asset_id(node);
                    match asset_ref {
                        None => self.diagnostics.push(
                            Diagnostic::warning(
                                codes::VALUE_MISSING,
                                format!("image \"{id}\" carries no image source; the empty value renders"),
                            )
                            .at_node(id),
                        ),
                        Some(asset) => {
                            let data_bound =
                                asset.starts_with(rpt_core::v2::IMAGE_DATA_PATH_PREFIX);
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
                }
                self.lines.push(format!(
                    "{pad}{}",
                    rpt_export_core::tables::image_html(
                        id,
                        uri.as_deref(),
                        &rpt_export_core::css::style_hints_to_css(effective.as_ref())
                    )
                ));
            }
            ResolvedNode::Table { table, .. } => {
                // D014 / WP9 (docs/FORMAT.md §Tables): the grid renders through
                // the shared builder; cell leaves evaluate like body leaves.
                let style_css = rpt_export_core::css::style_hints_to_css(effective.as_ref());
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
                            self.diagnostics
                                .push(Diagnostic::error(codes::TOTAL_FAILED, message).at_node(id));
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
                        groups: &[],
                        row: None,
                    };
                    match self.exprs.eval(source, self.engine, input) {
                        Ok(value) => {
                            if value.is_null() {
                                self.diagnostics.push(missing_expr_diagnostic(id));
                            }
                            self.lines.push(format!(
                                "{pad}<span class=\"rs-field\" data-node-id=\"{}\"{style}>{}</span>",
                                escape_html(id),
                                escape_html(&value_to_string(&value))
                            ));
                        }
                        Err(message) => self.diagnostics.push(
                            Diagnostic::error(
                                codes::EXPR_FAILED,
                                format!("expression of field \"{id}\" failed: {message}"),
                            )
                            .at_node(id),
                        ),
                    }
                    return;
                }
                match path {
                    Some(path) => {
                        let value = self.resolve(path).filter(|value| !value.is_null());
                        if value.is_none() {
                            self.diagnostics.push(missing_value_diagnostic(
                                id,
                                path,
                                self.required,
                            ));
                        }
                        // Flow body `{page}`/`{pages}` tokens stay literal: the
                        // margin boxes are the supported page-token surface in
                        // flow documents (docs/FORMAT.md). An absent optional
                        // value renders the explicit empty value.
                        let text = value
                            .map(|value| format_or_raw(format.as_ref(), value))
                            .unwrap_or_default();
                        self.lines.push(format!(
                            "{pad}<span class=\"rs-field\" data-node-id=\"{}\"{style}>{}</span>",
                            escape_html(id),
                            escape_html(&text)
                        ));
                    }
                    None => self.diagnostics.push(
                        Diagnostic::error(
                            codes::FIELD_UNBOUND,
                            format!("field \"{id}\" has no binding (no fieldPath, no expression)"),
                        )
                        .at_node(id),
                    ),
                }
            }
            ResolvedNode::Checkbox { path, expr, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Checkbox): the native input;
                // the value resolves like a field's (expr → engine, path →
                // data) and must be a JSON boolean — anything else renders
                // unchecked behind the warning.
                let checked = self.checkbox_value(id, path.as_deref(), expr.as_deref());
                let slot = if checked { " checked" } else { "" };
                self.lines.push(format!(
                    "{pad}{}",
                    rpt_export_core::checkbox::checkbox_html(
                        id,
                        &rpt_export_core::css::style_hints_to_css(effective.as_ref()),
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
                    BarcodeState {
                        data: self.data,
                        scopes: &self.scopes,
                        rows: self.rows,
                        row_index: self.row_index,
                        page: None,
                        total_pages: None,
                        engine: self.engine,
                        exprs: &mut *self.exprs,
                        diagnostics: &mut self.diagnostics,
                    },
                );
                let style_css = rpt_export_core::css::style_hints_to_css(effective.as_ref());
                if let Some(m) = matrix {
                    self.lines.push(format!(
                        "{pad}{}",
                        crate::barcode::barcode_svg_natural(id, "rs-barcode", &style_css, &m)
                    ));
                }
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
                    &mut self.diagnostics,
                );
                let render = crate::crosstab::crosstab_render(
                    &matrix,
                    rpt_core::field_format_for(self.fields, &def.measure_path),
                );
                let html = crate::crosstab::crosstab_table_html(
                    id,
                    &rpt_export_core::css::style_hints_to_css(effective.as_ref()),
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
                    crate::chart::chart_points(self.ir, self.data, def, id, &mut self.diagnostics);
                let shapes = crate::chart::chart_shapes(
                    &points,
                    content_width_mm(self.ir),
                    crate::chart::CHART_FLOW_HEIGHT_MM,
                );
                let svg = crate::chart::chart_svg(
                    id,
                    &rpt_export_core::css::style_hints_to_css(effective.as_ref()),
                    &shapes,
                    Some(content_width_mm(self.ir)),
                );
                self.lines.push(format!("{pad}{svg}"));
            }
            ResolvedNode::Gauge { def, .. } => {
                let value = crate::eval::resolve_path(&def.value_path, &self.scopes, self.data);
                let svg = visual_gauge_svg(
                    self.ir,
                    def,
                    value,
                    VisualBox {
                        id,
                        style: &rpt_export_core::css::style_hints_to_css(effective.as_ref()),
                        width: content_width_mm(self.ir),
                        height: crate::gauge::GAUGE_FLOW_HEIGHT_MM,
                    },
                    &mut self.diagnostics,
                );
                self.lines.push(format!("{pad}{svg}"));
            }
            ResolvedNode::Sparkline { def, .. } => {
                let svg = visual_sparkline_svg(
                    self.ir,
                    self.data,
                    def,
                    VisualBox {
                        id,
                        style: &rpt_export_core::css::style_hints_to_css(effective.as_ref()),
                        width: content_width_mm(self.ir),
                        height: crate::sparkline::SPARKLINE_FLOW_HEIGHT_MM,
                    },
                    &mut self.diagnostics,
                );
                self.lines.push(format!("{pad}{svg}"));
            }
            ResolvedNode::Map { def, .. } => {
                let svg = visual_map_svg(
                    self.ir,
                    self.data,
                    def,
                    VisualBox {
                        id,
                        style: &rpt_export_core::css::style_hints_to_css(effective.as_ref()),
                        width: content_width_mm(self.ir),
                        height: crate::map::MAP_FLOW_HEIGHT_MM,
                    },
                    &mut self.diagnostics,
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
                    self.error(
                        raw_id,
                        codes::REPEAT_COLLECTION,
                        format!("repeat \"{raw_id}\" has no collectionPath"),
                    );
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
                                &mut self.diagnostics,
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
                    // Missing or non-array collection: the repeat's source is
                    // required — a structured error, never a placeholder.
                    _ => {
                        self.error(
                            raw_id,
                            codes::REPEAT_SOURCE,
                            format!(
                                "repeat \"{raw_id}\" collection {collection_path:?} is missing or not an array in the data"
                            ),
                        );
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
                    self.error(
                        raw_id,
                        match condition {
                            None => codes::CONDITION_UNBOUND,
                            Some(_) => codes::CONDITION_OPERATOR,
                        },
                        unbound_condition_message(raw_id, condition.as_ref()),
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
                    // validate() rejects comparisons without a scalar value;
                    // an invalid producer is a structured error, never a panic.
                    (ConditionOperator::Equals | ConditionOperator::NotEquals, None) => {
                        self.error(
                            raw_id,
                            codes::CONDITION_OPERATOR,
                            format!("condition \"{raw_id}\" compares without a scalar value"),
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

    /// The boolean verdict of a checkbox node's value (D014 / WP10 + D018 /
    /// CE5, docs/FORMAT.md §Checkbox): expr → engine with the active scopes,
    /// path → data lookup. Every unresolvable or non-boolean case is a
    /// structured error — the truth state is never guessed.
    fn checkbox_value(&mut self, id: &str, path: Option<&str>, expr: Option<&str>) -> bool {
        if let Some(source) = expr {
            let input = ExprInput {
                scopes: &self.scopes,
                rows: self.rows,
                row_index: self.row_index,
                page: None,
                total_pages: None,
                groups: &[],
                row: None,
            };
            return match self.exprs.eval(source, self.engine, input) {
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
                        .push(missing_value_diagnostic(id, path, self.required));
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
                groups: &[],
                row: None,
            };
            let outcome = crate::exprs::visibility_outcome(
                &id,
                Some(visibility),
                self.exprs,
                self.engine,
                input,
                &mut self.diagnostics,
            );
            match outcome {
                crate::exprs::GuardOutcome::Render => {}
                crate::exprs::GuardOutcome::Hidden => return,
                // The guard failure is already a structured error.
                crate::exprs::GuardOutcome::HiddenDegraded => return,
            }
        }
        match node {
            ResolvedNode::Text { text, runs, .. } => out.push(match runs {
                Some(runs) => {
                    let resolved = self.resolved_runs(&id, runs);
                    rpt_export_core::css::runs_to_html(&resolved)
                }
                None => escape_html(text.as_str()),
            }),
            ResolvedNode::Image { .. } => {
                let uri = image_uri(node, self.data, &self.scopes, self.assets);
                if uri.is_none() {
                    match rpt_export_core::resolve::node_asset_id(node) {
                        None => self.diagnostics.push(
                            Diagnostic::warning(
                                codes::VALUE_MISSING,
                                format!("image \"{id}\" carries no image source; the empty value renders"),
                            )
                            .at_node(id.clone()),
                        ),
                        Some(asset) => {
                            let data_bound =
                                asset.starts_with(rpt_core::v2::IMAGE_DATA_PATH_PREFIX);
                            self.error(
                                &id,
                                if data_bound {
                                    codes::IMAGE_DATA
                                } else {
                                    codes::IMAGE_ASSET
                                },
                                format!("image \"{id}\" carries no resolvable image data"),
                            );
                        }
                    }
                }
                out.push(rpt_export_core::tables::image_html(&id, uri.as_deref(), ""));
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
                    &mut self.diagnostics,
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
                    crate::chart::chart_points(self.ir, self.data, def, &id, &mut self.diagnostics);
                let shapes = crate::chart::chart_shapes(
                    &points,
                    content_width_mm(self.ir),
                    crate::chart::CHART_FLOW_HEIGHT_MM,
                );
                out.push(crate::chart::chart_svg(&id, "", &shapes, None));
            }
            ResolvedNode::Gauge { def, .. } => {
                let value = crate::eval::resolve_path(&def.value_path, &self.scopes, self.data);
                out.push(visual_gauge_svg(
                    self.ir,
                    def,
                    value,
                    VisualBox {
                        id: &id,
                        style: "",
                        width: content_width_mm(self.ir),
                        height: crate::gauge::GAUGE_FLOW_HEIGHT_MM,
                    },
                    &mut self.diagnostics,
                ));
            }
            ResolvedNode::Sparkline { def, .. } => {
                out.push(visual_sparkline_svg(
                    self.ir,
                    self.data,
                    def,
                    VisualBox {
                        id: &id,
                        style: "",
                        width: content_width_mm(self.ir),
                        height: crate::sparkline::SPARKLINE_FLOW_HEIGHT_MM,
                    },
                    &mut self.diagnostics,
                ));
            }
            ResolvedNode::Map { def, .. } => {
                out.push(visual_map_svg(
                    self.ir,
                    self.data,
                    def,
                    VisualBox {
                        id: &id,
                        style: "",
                        width: content_width_mm(self.ir),
                        height: crate::map::MAP_FLOW_HEIGHT_MM,
                    },
                    &mut self.diagnostics,
                ));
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
                            self.diagnostics
                                .push(Diagnostic::error(codes::TOTAL_FAILED, message).at_node(&id));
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
                        groups: &[],
                        row: None,
                    };
                    match self.exprs.eval(source, self.engine, input) {
                        Ok(value) => {
                            if value.is_null() {
                                self.diagnostics.push(missing_expr_diagnostic(&id));
                            }
                            out.push(escape_html(&value_to_string(&value)));
                        }
                        Err(message) => {
                            self.diagnostics.push(
                                Diagnostic::error(
                                    codes::EXPR_FAILED,
                                    format!("expression of field \"{id}\" failed: {message}"),
                                )
                                .at_node(&id),
                            );
                        }
                    }
                    return;
                }
                match path {
                    Some(path) => {
                        let value = self.resolve(path).filter(|value| !value.is_null());
                        if value.is_none() {
                            self.diagnostics.push(missing_value_diagnostic(
                                &id,
                                path,
                                self.required,
                            ));
                        }
                        out.push(escape_html(
                            &value
                                .map(|value| format_or_raw(format.as_ref(), value))
                                .unwrap_or_default(),
                        ));
                    }
                    None => {
                        self.diagnostics.push(
                            Diagnostic::error(
                                codes::FIELD_UNBOUND,
                                format!(
                                    "field \"{id}\" has no binding (no fieldPath, no expression)"
                                ),
                            )
                            .at_node(&id),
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
                    BarcodeState {
                        data: self.data,
                        scopes: &self.scopes,
                        rows: self.rows,
                        row_index: self.row_index,
                        page: None,
                        total_pages: None,
                        engine: self.engine,
                        exprs: &mut *self.exprs,
                        diagnostics: &mut self.diagnostics,
                    },
                );
                if let Some(m) = matrix {
                    out.push(crate::barcode::barcode_svg_natural(
                        &id,
                        "rs-barcode",
                        "",
                        &m,
                    ))
                }
            }
            ResolvedNode::Section { children, .. }
            | ResolvedNode::Repeat { children, .. }
            | ResolvedNode::Conditional { children, .. } => {
                // Cells carry leaf content (docs/FORMAT.md §Tables): a
                // container inside a cell is an unsupported construct.
                self.error(
                    &id,
                    codes::TABLE_CELL,
                    format!(
                        "a {} node sits inside a table cell; cells carry leaf content",
                        match node {
                            ResolvedNode::Section { .. } => "section",
                            ResolvedNode::Repeat { .. } => "repeat",
                            _ => "conditional",
                        }
                    ),
                );
                for child in children {
                    self.cell_child(child, out);
                }
            }
        }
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
        None => format!("condition \"{id}\" is unbound (no conditions entry)"),
        Some(c) => format!(
            "condition \"{id}\" uses operator {:?} which this runtime cannot execute",
            c.operator.as_str()
        ),
    }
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
