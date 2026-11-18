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
pub mod images;
mod layout;
pub mod pdf;
mod positioned;
pub mod render;
pub mod template;
mod totals;

pub use pdf::PageContent;
pub use render::{
    render_to_html, supported_format_versions, RenderError, RenderOptions, RenderResult,
    RuntimeWarning, WarningCode, SUPPORTED_FORMAT_VERSIONS,
};
pub use totals::{compute_totals, ComputeTotalsResult};
// v2 template loading (D015 / WP16): `"0"`/`"1"` migrate in memory, `"2"`
// executes directly; the adapter feeds the same engine, so parity with the
// legacy path is structural.
pub use template::{
    compute_template_totals, render_template_to_html, render_template_to_pdf, RuntimeTemplate,
};
// The expression facade (D014 / WP5): the designer preview calls the same
// engine the runtime renders with — one source of truth, no TS mirror.
pub use exprs::eval_expr;
// The barcode facade (D014 / WP10, docs/FORMAT.md §Barcode): the wasm
// surface and the designer preview call the same encoder the runtime
// renders with — one source of truth, no second symbology implementation.
pub use barcode::{
    barcode_modules, barcode_svg_fill, barcode_svg_frame, barcode_svg_natural,
    barcode_value_string, symbology_from_str, BarcodeMatrix,
};
// The crosstab facade (D014 / WP10, docs/FORMAT.md §Crosstab): the wasm
// surface and the designer preview call the same walk + table emit the
// runtime renders with — one source of truth, no second aggregation.
pub use chart::{
    chart_ops, chart_points, chart_shapes, chart_svg, ChartPoints, ChartShapes,
    CHART_FLOW_HEIGHT_MM,
};
pub use crosstab::{crosstab_matrix, crosstab_render, crosstab_table_html, CrosstabMatrix};
// The page geometry (positioned + flow documents share the page setup): the
// wasm facade resolves the even-distribution width from it.
pub use positioned::page_size_mm;

use layout::{Layouter, MARGIN_BOX_COLOR, MARGIN_BOX_SIZE};
use rpt_core::ProjectIr;
use rpt_export_core::resolve::{resolve_document, root_children};
use serde_json::Value;

/// Result of the byte-direct PDF writer (v2): the PDF file bytes plus the same
/// honest warnings the HTML pipeline reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfRenderResult {
    pub bytes: Vec<u8>,
    pub warnings: Vec<RuntimeWarning>,
}

/// One laid-out page: `(x_mm, y_mm, content)` placements, top-based — the
/// shape both the HTML serializer and the PDF writer consume.
pub(crate) type PlacedPages = Vec<(f64, f64, PageContent)>;

/// `layout_to_pages`: pages + render warnings + the HTML shell header.
pub(crate) type PagedLayoutResult = Result<(PlacedPages, Vec<RuntimeWarning>, String), RenderError>;

/// Layout a document into pages (top-based coordinates) without serializing —
/// shared by `render_to_pdf` and tests.
pub(crate) fn layout_to_pages(ir: &ProjectIr, data: &Value) -> PagedLayoutResult {
    if !render::LEGACY_EXECUTION_VERSIONS.contains(&ir.schema_version.as_str()) {
        return Err(RenderError::UnsupportedFormatVersion(
            ir.schema_version.clone(),
        ));
    }
    let name = render::report_name(ir, data);
    let (mut pages, warnings) = match ir.layout {
        rpt_core::Layout::Positioned => {
            // The positioned paginator owns pagination (docs/FORMAT.md
            // §Positioned layout); the flow layouter is never involved.
            layout::positioned_pages(ir, data)?
        }
        rpt_core::Layout::Flow => {
            let resolved = resolve_document(ir);
            let kids = root_children(&resolved);
            let mut layouter = Layouter::new(ir, data);
            let base = layout::Style::default();
            layouter.flow_document(&kids, &base);
            let (mut flow_pages, warnings) = layouter.into_result();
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
                warnings,
            )
        }
    };
    // Running header/footer + page counter (the `@page` margin boxes, drawn by
    // the layout engine's conventions: 9pt, #444, {{reportName}} resolved).
    draw_margin_boxes(ir, &name, &mut pages);
    Ok((pages, warnings, name))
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
    _options: &RenderOptions,
) -> Result<PdfRenderResult, RenderError> {
    let (pages, warnings, name) = layout_to_pages(ir, data)?;
    // The decoded image map (D014 / WP9, docs/FORMAT.md §Images): the layout
    // emitted `Op::Image` only for decodable assets, so the writer never sees
    // a key this map lacks.
    let mut images = std::collections::BTreeMap::new();
    for asset in &ir.assets {
        if let Ok(image) = crate::images::decode(&asset.decoded().unwrap_or_default()) {
            images.insert(asset.id.clone(), image);
        }
    }
    let bytes = pdf::finish(&name, &pages, &images);
    Ok(PdfRenderResult { bytes, warnings })
}
