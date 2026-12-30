//! rpt-studio client runtime core: `.rpts` template + data → rendered HTML (v1)
//! and PDF (v2, pure-WASM writer).
//!
//! The runtime is the engine for the rpt-studio format itself — it does not emit
//! template sources; it executes the document against the host's data ([docs/RUNTIME.md](../../docs/RUNTIME.md)).
//! v1 renders paginated-ready HTML (`@page` conventions identical to the Paged.js
//! preview); v2 renders PDF bytes directly with the base-14 font strategy.

pub mod afm;
pub mod barcode;
pub mod chart;
pub mod crosstab;
pub mod eval;
pub mod exprs;
pub mod gauge;
pub mod images;
mod layout;
pub mod map;
pub mod pdf;
mod positioned;
pub mod render;
pub mod snapshot;
pub mod sparkline;
pub mod template;
mod totals;

pub use pdf::PageContent;
pub use render::{
    Diagnostic, DiagnosticSeverity, RenderError, RenderOptions, RenderResult,
    SUPPORTED_FORMAT_VERSIONS, codes, render_to_html, supported_format_versions,
};
pub use totals::{ComputeTotalsResult, compute_totals};
// v2 template loading (D015 / WP16): `"0"`/`"1"` migrate in memory, `"2"`
// executes directly; the adapter feeds the same engine, so parity with the
// legacy path is structural.
pub use snapshot::{
    LayoutSnapshot, SnapshotOp, SnapshotPage, decode_winansi, snapshot_from_pages, snapshot_page,
};
pub use template::{
    RuntimeTemplate, compute_template_totals, render_template_to_html, render_template_to_layout,
    render_template_to_pdf,
};
// The expression facade (D014 / WP5): the designer preview calls the same
// engine the runtime renders with — one source of truth, no TS mirror.
pub use exprs::{eval_expr, eval_expr_with_variables};
// The barcode facade (D014 / WP10, docs/FORMAT.md §Barcode): the wasm
// surface and the designer preview call the same encoder the runtime
// renders with — one source of truth, no second symbology implementation.
pub use barcode::{
    BarcodeMatrix, barcode_modules, barcode_svg_fill, barcode_svg_frame, barcode_svg_natural,
    barcode_value_string, symbology_from_str,
};
// The crosstab facade (D014 / WP10, docs/FORMAT.md §Crosstab): the wasm
// surface and the designer preview call the same walk + table emit the
// runtime renders with — one source of truth, no second aggregation.
pub use chart::{
    CHART_FLOW_HEIGHT_MM, ChartPoints, ChartShapes, chart_ops, chart_points, chart_shapes,
    chart_svg,
};
pub use crosstab::{CrosstabMatrix, crosstab_matrix, crosstab_render, crosstab_table_html};
// The CE3 visual-kind facades (D018, docs/FORMAT.md §Gauge/§Sparkline/§Map):
// the wasm surface and the designer preview call the same geometry the
// runtime renders with.
pub use gauge::{GAUGE_FLOW_HEIGHT_MM, gauge_ops, gauge_svg, gauge_value};
pub use map::{MAP_FLOW_HEIGHT_MM, MapRegion, map_ops, map_regions, map_svg};
pub use sparkline::{SPARKLINE_FLOW_HEIGHT_MM, sparkline_ops, sparkline_svg};
// The page geometry (positioned + flow documents share the page setup): the
// wasm facade resolves the even-distribution width from it.
pub use positioned::page_size_mm;

use layout::{Layouter, MARGIN_BOX_COLOR, MARGIN_BOX_SIZE};
use rpt_core::ProjectIr;
use rpt_export_core::resolve::{resolve_document, root_children};
use serde_json::Value;

/// Result of the byte-direct PDF writer (v2): the PDF file bytes plus the same
/// structured diagnostics the HTML pipeline reports (D018 / CE5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfRenderResult {
    /// `false` when a construct error stopped the render; `bytes` is then empty.
    pub ok: bool,
    pub bytes: Vec<u8>,
    pub warnings: Vec<rpt_core::Diagnostic>,
    pub errors: Vec<rpt_core::Diagnostic>,
}

/// One laid-out page: `(x_mm, y_mm, content)` placements, top-based — the
/// shape both the HTML serializer and the PDF writer consume.
pub(crate) type PlacedPages = Vec<(f64, f64, PageContent)>;

/// `layout_to_pages`: pages + diagnostics + the HTML shell header + the
/// section start pages (D020 / WP41).
pub(crate) type PagedLayoutResult = Result<
    (
        PlacedPages,
        Vec<rpt_core::Diagnostic>,
        String,
        Vec<(String, usize)>,
    ),
    RenderError,
>;

/// Layout a document into pages (top-based coordinates) without serializing —
/// shared by `render_to_pdf` and tests.
pub(crate) fn layout_to_pages(
    ir: &ProjectIr,
    data: &Value,
    variables: &[rpt_core::v2::VariableDef],
    special: &std::collections::HashMap<String, rpt_core::v2::Node>,
    required: &std::collections::HashSet<String>,
    style_when: &std::collections::HashMap<String, Vec<rpt_core::v2::StyleWhenRule>>,
) -> PagedLayoutResult {
    if !render::LEGACY_EXECUTION_VERSIONS.contains(&ir.schema_version.as_str()) {
        return Err(RenderError::UnsupportedFormatVersion(
            ir.schema_version.clone(),
        ));
    }
    let name = render::report_name(ir, data);
    let (mut pages, diagnostics, bookmarks) = match ir.layout {
        rpt_core::Layout::Positioned => {
            // The positioned paginator owns pagination (docs/FORMAT.md
            // §Positioned layout); the flow layouter is never involved.
            layout::positioned_pages(ir, data, variables, special, required, style_when)?
        }
        rpt_core::Layout::Flow => {
            let mut resolved = resolve_document(ir);
            crate::render::apply_special_kinds(&mut resolved, special);
            crate::render::apply_style_when(&mut resolved, style_when);
            let kids = root_children(&resolved);
            let mut layouter = Layouter::new(ir, data, variables, required);
            let base = layout::Style::default();
            layouter.flow_document(&kids, &base);
            let bookmarks = layouter.bookmarks().to_vec();
            let (mut flow_pages, diagnostics) = layouter.into_result();
            // Body `{page}`/`{pages}` tokens resolve after layout (D014 / WP14):
            // the flow layouter must not wrap against page numbers, so the
            // substitution is a post-pass on the laid-out bytes. Flow-only — the
            // positioned pipeline substitutes at value-render time (WP6).
            layout::substitute_flow_page_tokens(&mut flow_pages);
            let (page_w, page_h) = page_size_pt(ir);
            (
                flow_pages
                    .into_iter()
                    .map(|p| (page_w, page_h, p))
                    .collect(),
                diagnostics,
                bookmarks,
            )
        }
    };
    // Running header/footer + page counter (the `@page` margin boxes, drawn by
    // the layout engine's conventions: 9pt, #444, {{reportName}} resolved).
    draw_margin_boxes(ir, &name, &mut pages);
    Ok((pages, diagnostics, name, bookmarks))
}

/// The outline title of one section (D020 / WP41): the v2 label map wins, then
/// the section's first text, then the inert role. Page-header/footer sections
/// are stamps, not bookmarks.
fn outline_title(
    ir: &ProjectIr,
    labels: Option<&std::collections::BTreeMap<String, String>>,
    id: &str,
) -> Option<String> {
    if let Some(title) = labels.and_then(|map| map.get(id))
        && !title.trim().is_empty()
    {
        return Some(title.clone());
    }
    let node = find_v1_node(&ir.document, id)?;
    if node.kind != rpt_core::NodeKind::Section || node.role.is_some() {
        return None;
    }
    first_v1_text(node)
}

fn find_v1_node<'a>(node: &'a rpt_core::Node, id: &str) -> Option<&'a rpt_core::Node> {
    if node.id.as_str() == id {
        return Some(node);
    }
    for child in node.children.iter().flatten() {
        if let Some(found) = find_v1_node(child, id) {
            return Some(found);
        }
    }
    if let Some(table) = &node.table {
        for row in &table.rows {
            for cell in &row.cells {
                for child in &cell.children {
                    if let Some(found) = find_v1_node(child, id) {
                        return Some(found);
                    }
                }
            }
        }
    }
    None
}

fn first_v1_text(node: &rpt_core::Node) -> Option<String> {
    if node.kind == rpt_core::NodeKind::Text
        && let Some(text) = node
            .text
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
    {
        return Some(text.to_string());
    }
    for child in node.children.iter().flatten() {
        if let Some(text) = first_v1_text(child) {
            return Some(text);
        }
    }
    if let Some(table) = &node.table {
        for row in &table.rows {
            for cell in &row.cells {
                for child in &cell.children {
                    if let Some(text) = first_v1_text(child) {
                        return Some(text);
                    }
                }
            }
        }
    }
    None
}

fn page_size_pt(ir: &ProjectIr) -> (f64, f64) {
    let (w_mm, h_mm) = match &ir.page_setup.size {
        rpt_core::PageSize::Preset(preset) => match preset {
            rpt_core::PresetSize::A4 => (210.0, 297.0),
            rpt_core::PresetSize::A5 => (148.0, 210.0),
            rpt_core::PresetSize::Letter => (215.9, 279.4),
            rpt_core::PresetSize::Legal => (215.9, 355.6),
        },
        rpt_core::PageSize::Custom(custom) => (custom.width.as_f64(), custom.height.as_f64()),
    };
    (w_mm * pdf::PT_PER_MM, h_mm * pdf::PT_PER_MM)
}

fn draw_margin_boxes(ir: &ProjectIr, name: &str, pages: &mut [(f64, f64, PageContent)]) {
    let setup = &ir.page_setup;
    let center_x =
        |page_w: f64, m_left: f64, m_right: f64| m_left + (page_w - m_left - m_right) / 2.0;
    let m_left = setup.margins.left.as_f64() * pdf::PT_PER_MM;
    let m_right = setup.margins.right.as_f64() * pdf::PT_PER_MM;
    let m_top = setup.margins.top.as_f64() * pdf::PT_PER_MM;
    let m_bottom = setup.margins.bottom.as_f64() * pdf::PT_PER_MM;
    let header = setup
        .running_header
        .as_ref()
        .map(|h| h.replace("{{reportName}}", name));
    let footer = setup
        .running_footer
        .as_ref()
        .map(|f| f.replace("{{reportName}}", name));
    let show_numbers = setup.show_page_numbers == Some(true);
    let total = pages.len();
    for (index, entry) in pages.iter_mut().enumerate() {
        let (page_w, page_h) = (entry.0, entry.1);
        let page = &mut entry.2;
        // The `{page}`/`{pages}` templates resolve against the paginator's
        // cursor — this loop knows both numbers (docs/FORMAT.md).
        if let Some(text) = &header {
            let text = text
                .replace("{pages}", &total.to_string())
                .replace("{page}", &(index + 1).to_string());
            draw_margin_text(
                page,
                &text,
                center_x(page_w, m_left, m_right),
                margin_box_baseline(m_top),
            );
        }
        if let Some(text) = &footer {
            let text = text
                .replace("{pages}", &total.to_string())
                .replace("{page}", &(index + 1).to_string());
            let area_top = page_h - m_bottom;
            draw_margin_text(
                page,
                &text,
                center_x(page_w, m_left, m_right),
                area_top + margin_box_baseline(m_bottom),
            );
        }
        if show_numbers {
            let label = format!("{} / {total}", index + 1);
            let enc = pdf::encode_winansi(&label);
            let width = afm::string_width(pdf::Face::TimesRoman, &enc.bytes, MARGIN_BOX_SIZE, 0.0);
            let area_top = page_h - m_bottom;
            page.foreground.push(pdf::Op::Text {
                face: pdf::Face::TimesRoman,
                size: MARGIN_BOX_SIZE,
                x: page_w - m_right - width,
                y: area_top + margin_box_baseline(m_bottom),
                bytes: enc.bytes,
                color: MARGIN_BOX_COLOR,
                letter_spacing: 0.0,
            });
        }
    }
}

/// Vertical centering of a 9pt line inside a margin area (baseline from the
/// top of the area, CSS margin-box behavior).
fn margin_box_baseline(area_height: f64) -> f64 {
    let line_h = MARGIN_BOX_SIZE * 1.2;
    let top = ((area_height - line_h) / 2.0).max(0.0);
    let ascent = pdf::Face::TimesRoman.ascent() * MARGIN_BOX_SIZE;
    let descent = pdf::Face::TimesRoman.descent() * MARGIN_BOX_SIZE;
    top + (line_h - (ascent + descent)) / 2.0 + ascent
}

fn draw_margin_text(page: &mut PageContent, text: &str, x: f64, baseline: f64) {
    let enc = pdf::encode_winansi(text);
    let width = afm::string_width(pdf::Face::TimesRoman, &enc.bytes, MARGIN_BOX_SIZE, 0.0);
    page.foreground.push(pdf::Op::Text {
        face: pdf::Face::TimesRoman,
        size: MARGIN_BOX_SIZE,
        x: x - width / 2.0,
        y: baseline,
        bytes: enc.bytes,
        color: MARGIN_BOX_COLOR,
        letter_spacing: 0.0,
    });
}

/// Render `.rpts` + data → PDF bytes (v2, byte-direct).
pub fn render_to_pdf(
    ir: &ProjectIr,
    data: &Value,
    options: &RenderOptions,
) -> Result<PdfRenderResult, RenderError> {
    render_to_pdf_with_variables(ir, data, options, &[])
}

/// The variable-aware form of [`render_to_pdf`] (D018 / CE3): the v2 template
/// path passes `variables[]`; the legacy entry point passes none.
pub fn render_to_pdf_with_variables(
    ir: &ProjectIr,
    data: &Value,
    options: &RenderOptions,
    variables: &[rpt_core::v2::VariableDef],
) -> Result<PdfRenderResult, RenderError> {
    render_to_pdf_with_kinds(
        ir,
        data,
        options,
        variables,
        &std::collections::HashMap::new(),
        &std::collections::HashSet::new(),
    )
}

/// The CE3 form of [`render_to_pdf`]: first-class variables plus the gauge/
/// sparkline/map nodes carried outside the frozen v1 model, and the binding
/// paths the data model declares required (D019).
pub fn render_to_pdf_with_kinds(
    ir: &ProjectIr,
    data: &Value,
    options: &RenderOptions,
    variables: &[rpt_core::v2::VariableDef],
    special: &std::collections::HashMap<String, rpt_core::v2::Node>,
    required: &std::collections::HashSet<String>,
) -> Result<PdfRenderResult, RenderError> {
    render_to_pdf_with_kinds_and_styles(
        ir,
        data,
        options,
        variables,
        special,
        required,
        &std::collections::HashMap::new(),
        None,
        None,
    )
}

/// The PR5 form of [`render_to_pdf_with_kinds`]: the v2 template path passes
/// the document's `node.styleWhen[]` rules as a side map keyed by node id, the
/// v2 section labels for the PDF outline (D020 / WP41) and the author metadata.
// The positional form is the crate's public PDF entry point (the wrapper above
// and the v2 template path call it); grouping the v2 maps into a struct would
// change that API for a lint-only reason.
#[allow(clippy::too_many_arguments)]
pub fn render_to_pdf_with_kinds_and_styles(
    ir: &ProjectIr,
    data: &Value,
    _options: &RenderOptions,
    variables: &[rpt_core::v2::VariableDef],
    special: &std::collections::HashMap<String, rpt_core::v2::Node>,
    required: &std::collections::HashSet<String>,
    style_when: &std::collections::HashMap<String, Vec<rpt_core::v2::StyleWhenRule>>,
    labels: Option<&std::collections::BTreeMap<String, String>>,
    author: Option<&str>,
) -> Result<PdfRenderResult, RenderError> {
    let (pages, diagnostics, name, bookmarks) =
        layout_to_pages(ir, data, variables, special, required, style_when)?;
    let (warnings, errors) = render::split_diagnostics(diagnostics);
    if !errors.is_empty() {
        // A construct error stops the PDF render: no bytes are returned.
        return Ok(PdfRenderResult {
            ok: false,
            bytes: Vec::new(),
            warnings,
            errors,
        });
    }
    // The decoded image map (D014 / WP9, docs/FORMAT.md §Images): the layout
    // emitted `Op::Image` only for decodable assets, so the writer never sees
    // a key this map lacks.
    let mut images = std::collections::BTreeMap::new();
    for asset in &ir.assets {
        if let Ok(image) = crate::images::decode(&asset.decoded().unwrap_or_default()) {
            images.insert(asset.id.clone(), image);
        }
    }
    // Data-bound images (D018 / CE3): the layout keyed the op by the resolved
    // `data:` URI (the bytes are not in `ir.assets`), so the writer registers
    // them from the op keys.
    for (_, _, page) in &pages {
        for op in page.foreground.iter().chain(page.background.iter()) {
            if let crate::pdf::Op::Image { image, .. } = op
                && image.starts_with("data:")
                && !images.contains_key(image)
                && let Some(bytes) = crate::images::bytes_from_data_uri(image)
                && let Ok(decoded) = crate::images::decode(&bytes)
            {
                images.insert(image.clone(), decoded);
            }
        }
    }
    let outlines = bookmarks
        .iter()
        .filter_map(|(id, page)| {
            outline_title(ir, labels, id).map(|title| pdf::PdfOutline { title, page: *page })
        })
        .collect();
    let keywords = ir
        .meta
        .importer
        .as_ref()
        .map(|importer| format!("rpt-studio; importer={importer}"))
        .unwrap_or_else(|| "rpt-studio".to_string());
    let meta = pdf::PdfMeta {
        title: name,
        author: author.map(str::to_string),
        subject: ir.meta.description.clone(),
        keywords: Some(keywords),
        outlines,
    };
    let bytes = pdf::finish(&meta, &pages, &images);
    Ok(PdfRenderResult {
        ok: true,
        bytes,
        warnings,
        errors,
    })
}
