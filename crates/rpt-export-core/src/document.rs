//! Schema-neutral export input (D015 / WP19).
//!
//! The four exporters consume one resolved document shape, independent of the
//! file schema version:
//!
//! - [`ExportDocument::from_v1`] reads the v0/v1 registries (`bindings`,
//!   `repeats`, `conditions`, `visibilities`, `totals[].nodeIds`, `assets[]`)
//!   — the legacy path, kept for parity checks and the pre-v2 callers.
//! - [`ExportDocument::from_v2`] reads the inline v2 model (`data`, `repeat`,
//!   `condition`, `hideWhen`, `totalId`, `image.source`). It never touches the
//!   v1 registries: those fields do not exist on `rpt_core::v2::ProjectIr`.
//!
//! Both paths build the same engine dictionaries the templates call
//! (`rs-expr`, `rs-run`, `rs-visibility`, `rs-filter`, `rs-total`, `rs-format`,
//! `rs-barcode`, `rs-crosstab`, `rs-chart`) through [`crate::resolve`] and
//! [`crate::resolve_v2`]. `gridRef`, `behavior`, inert roles, `label` and
//! `notes` carry no export semantics: they are not read here, so they cannot
//! produce output.

use std::collections::{BTreeMap, HashMap};

use rpt_core::v2 as core2;
use rpt_core::{FieldType, Layout, PageSetup, ProjectIr};

use crate::resolve::ResolvedNode;

/// One declared data path, in exporter terms (`fields[]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportField {
    pub path: String,
    pub kind: FieldType,
    pub label: Option<String>,
}

/// One iteration source, in exporter terms (`repeats[]` in v1, `node.repeat`
/// in v2). Only the collection path and loop alias feed the sample data and the
/// Razor/Vue models; groups/filters ride the resolved tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportRepeat {
    pub collection_path: String,
    pub alias: String,
}

/// Everything the exporters need from a report document.
#[derive(Debug, Clone)]
pub struct ExportDocument {
    pub meta_name: String,
    pub layout: Layout,
    pub page_setup: PageSetup,
    pub fields: Vec<ExportField>,
    pub repeats: Vec<ExportRepeat>,
    /// The resolved document tree (visibility guards, conditions, totals and
    /// image keys already attached).
    pub root: ResolvedNode,
    /// Display node id → the `totals[]` id it renders.
    pub totals_by_node: HashMap<String, String>,
    /// Image key (v1 asset id / v2 node id) → the `src` value the templates
    /// embed (a data URI when the bytes are available, the reportset-relative
    /// path otherwise).
    pub assets: HashMap<String, String>,
    // Engine-dictionary presence: the generated Razor/Vue models declare a
    // dictionary/prop only when the document calls the corresponding engine.
    pub has_totals: bool,
    pub has_expressions: bool,
    /// Inline dynamic runs (PR2): the host fills the `runs`/`Runs` dictionary
    /// keyed by `<textNodeId>#<runIndex>`.
    pub has_runs: bool,
    pub has_visibilities: bool,
    /// Conditional styles (PR5, docs/FORMAT.md §Conditional styles): the node
    /// ids whose `styleWhen` rules make the template call the target's
    /// `rs-style-when`/`StyleWhen`/`styleWhen` engine.
    pub style_when_nodes: std::collections::HashSet<String>,
    pub has_groups: bool,
    pub has_filters: bool,
    pub has_barcodes: bool,
    pub has_crosstabs: bool,
    pub has_charts: bool,
    pub has_gauges: bool,
    pub has_sparklines: bool,
    pub has_maps: bool,
    pub has_formats: bool,
    /// Strict pre-validation diagnostics (D018 / CE5): unknown enum values
    /// from a newer producer and other document-level construct errors the
    /// exporters must not degrade into placeholders.
    pub diagnostics: Vec<rpt_core::Diagnostic>,
}

impl ExportDocument {
    /// Builds the exporter input from a legacy v0/v1 document (registries).
    pub fn from_v1(ir: &ProjectIr) -> Self {
        let root = crate::resolve::resolve_document(ir);
        let totals_by_node = crate::positioned::total_by_node(ir);
        let assets = crate::tables::asset_data_uris(ir);
        let has_expressions = ir.bindings.iter().any(|binding| binding.expr.is_some());
        let has_visibilities = !ir.visibilities.is_empty();
        let has_groups = ir.repeats.iter().any(|repeat| !repeat.groups.is_empty());
        let has_filters = ir.repeats.iter().any(|repeat| repeat.filter.is_some());
        let has_formats = resolved_has_format(&root);
        let has_runs = resolved_has_dynamic_runs(&root);
        let mut style_when_nodes = std::collections::HashSet::new();
        crate::resolve::collect_style_when_ids(&root, &mut style_when_nodes);
        Self {
            meta_name: ir.meta.name.clone(),
            layout: ir.layout,
            page_setup: ir.page_setup.clone(),
            fields: ir
                .fields
                .iter()
                .map(|field| ExportField {
                    path: field.path.clone(),
                    kind: field.kind,
                    label: field.label.clone(),
                })
                .collect(),
            repeats: ir
                .repeats
                .iter()
                .filter(|repeat| !repeat.collection_path.is_empty() && !repeat.alias.is_empty())
                .map(|repeat| ExportRepeat {
                    collection_path: repeat.collection_path.clone(),
                    alias: repeat.alias.clone(),
                })
                .collect(),
            root,
            totals_by_node,
            assets,
            has_totals: !ir.totals.is_empty(),
            has_expressions,
            has_runs,
            has_visibilities,
            style_when_nodes,
            has_groups,
            has_filters,
            has_barcodes: ir.has_barcode_bindings(),
            has_crosstabs: ir.has_crosstabs(),
            has_charts: ir.has_charts(),
            has_gauges: false,
            has_sparklines: false,
            has_maps: false,
            has_formats,
            diagnostics: Vec::new(),
        }
    }

    /// Builds the exporter input from a v2 document. `asset_bytes` carries the
    /// external image bytes keyed by `image.source` (the migration map or the
    /// host's reportset files); missing bytes leave the relative path as the
    /// `src` value — never a guessed data URI.
    pub fn from_v2(ir: &core2::ProjectIr, asset_bytes: &BTreeMap<String, Vec<u8>>) -> Self {
        let maps = crate::resolve_v2::engine_maps(ir);
        let root = crate::resolve_v2::resolve_document(ir, &maps);
        let assets = v2_image_sources(ir, asset_bytes);
        // Repeat order is the document order (v2 has no registry): the sample
        // data and the generated models read the loop sources in that order.
        let mut repeats = Vec::new();
        ir.document.for_each_node(&mut |node| {
            if let Some(repeat) = &node.repeat {
                repeats.push(ExportRepeat {
                    collection_path: repeat.collection_path.clone(),
                    alias: repeat.alias.clone(),
                });
            }
        });
        let has_formats = resolved_has_format(&root);
        let has_runs = resolved_has_dynamic_runs(&root);
        let mut style_when_nodes = std::collections::HashSet::new();
        crate::resolve::collect_style_when_ids(&root, &mut style_when_nodes);
        Self {
            meta_name: ir.meta.name.clone(),
            layout: ir.layout,
            page_setup: export_page_setup(&ir.page_setup),
            fields: ir
                .fields
                .iter()
                .map(|field| ExportField {
                    path: field.path.clone(),
                    kind: export_field_type(&field.kind),
                    label: field.label.clone(),
                })
                .collect(),
            repeats,
            root,
            totals_by_node: maps.totals,
            assets,
            has_totals: !ir.totals.is_empty(),
            has_expressions: maps.data.values().any(|data| data.expr.is_some()),
            has_runs,
            has_visibilities: !maps.visibilities.is_empty(),
            style_when_nodes,
            has_groups: maps
                .repeats
                .values()
                .any(|repeat| !repeat.groups.is_empty()),
            has_filters: maps.repeats.values().any(|repeat| repeat.filter.is_some()),
            has_barcodes: !maps.barcodes.is_empty(),
            has_crosstabs: !maps.crosstabs.is_empty(),
            has_charts: !maps.charts.is_empty(),
            has_gauges: !maps.gauges.is_empty(),
            has_sparklines: !maps.sparklines.is_empty(),
            has_maps: !maps.maps.is_empty(),
            has_formats,
            diagnostics: v2_diagnostics(ir),
        }
    }
}

/// Maps the v2 validation report to the export diagnostic contract (D018 /
/// CE5): unknown enum values that drive export semantics are
/// `enum.unsupported` errors, inert provenance stays a warning, and hard
/// validation errors (a caller bypassed the reader) are `template.invalid`.
fn v2_diagnostics(ir: &core2::ProjectIr) -> Vec<rpt_core::Diagnostic> {
    let report = ir.validate_report();
    let errors = report.errors.iter().map(|finding| {
        let diagnostic = rpt_core::Diagnostic::error(
            rpt_core::diagnostic::codes::TEMPLATE_INVALID,
            finding.message.clone(),
        );
        match &finding.path {
            Some(path) => diagnostic.at_path(path.clone()),
            None => diagnostic,
        }
    });
    let warnings = report.warnings.iter().map(|finding| {
        let diagnostic =
            if finding.code == "node.unknown-role" || finding.code.starts_with("behavior.") {
                rpt_core::Diagnostic::warning(
                    rpt_core::diagnostic::codes::ROLE_UNKNOWN,
                    finding.message.clone(),
                )
            } else {
                rpt_core::Diagnostic::error(
                    rpt_core::diagnostic::codes::ENUM_UNSUPPORTED,
                    format!("{}: {}", finding.code, finding.message),
                )
            };
        match &finding.node_id {
            Some(node_id) => diagnostic.at_node(node_id.clone()),
            None => diagnostic,
        }
    });
    errors.chain(warnings).collect()
}

/// `true` when any resolved field node carries a display format (WP6). Walks
/// the document tree, table cells and group bands so a formatted field is
/// never exported without the target's `formats` dictionary/prop.
pub fn resolved_has_format(node: &ResolvedNode) -> bool {
    match node {
        ResolvedNode::Field { format, .. } => format.is_some(),
        ResolvedNode::Section { children, .. } | ResolvedNode::Conditional { children, .. } => {
            children.iter().any(resolved_has_format)
        }
        ResolvedNode::Repeat {
            children, groups, ..
        } => {
            children.iter().any(resolved_has_format)
                || groups.iter().any(|group| {
                    group.header.as_ref().is_some_and(resolved_has_format)
                        || group.footer.as_ref().is_some_and(resolved_has_format)
                })
        }
        ResolvedNode::Table { table, .. } => table.rows.iter().any(|row| {
            row.cells
                .iter()
                .any(|cell| cell.children.iter().any(resolved_has_format))
        }),
        _ => false,
    }
}

/// `true` when any resolved text node carries an inline dynamic run (PR2,
/// docs/FORMAT.md §Runs). Walks the document tree, table cells and group bands
/// so the generated models declare the `runs`/`Runs` dictionary exactly when
/// the template calls it.
pub fn resolved_has_dynamic_runs(node: &ResolvedNode) -> bool {
    let runs_dynamic = |runs: &Option<Vec<rpt_core::TextRun>>| {
        runs.as_ref()
            .is_some_and(|runs| runs.iter().any(rpt_core::TextRun::is_dynamic))
    };
    match node {
        ResolvedNode::Text { runs, .. } => runs_dynamic(runs),
        ResolvedNode::Section { children, .. } | ResolvedNode::Conditional { children, .. } => {
            children.iter().any(resolved_has_dynamic_runs)
        }
        ResolvedNode::Repeat {
            children, groups, ..
        } => {
            children.iter().any(resolved_has_dynamic_runs)
                || groups.iter().any(|group| {
                    group.header.as_ref().is_some_and(resolved_has_dynamic_runs)
                        || group.footer.as_ref().is_some_and(resolved_has_dynamic_runs)
                })
        }
        ResolvedNode::Table { table, .. } => table.rows.iter().any(|row| {
            row.cells
                .iter()
                .any(|cell| cell.children.iter().any(resolved_has_dynamic_runs))
        }),
        _ => false,
    }
}

fn export_page_setup(page: &core2::PageSetup) -> PageSetup {
    // `pageSetup.grid` is authoring metadata (rpts-v2 §7): it has no export
    // semantics, so the neutral model drops it here.
    PageSetup {
        size: page.size.clone(),
        margins: page.margins.clone(),
        columns: page.columns,
        running_header: page.running_header.clone(),
        running_footer: page.running_footer.clone(),
        show_page_numbers: page.show_page_numbers,
    }
}

fn export_field_type(kind: &core2::FieldType) -> FieldType {
    match kind {
        core2::FieldType::String => FieldType::String,
        core2::FieldType::Number => FieldType::Number,
        core2::FieldType::Date => FieldType::Date,
        core2::FieldType::Boolean => FieldType::Boolean,
        // Additive enum: unknown types degrade like `string` (rpts-v2 §3).
        core2::FieldType::Other(_) => FieldType::String,
    }
}

/// The `src` value of every image node, keyed by node id.
fn v2_image_sources(
    ir: &core2::ProjectIr,
    asset_bytes: &BTreeMap<String, Vec<u8>>,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    ir.document.for_each_node(&mut |node| {
        if let Some(image) = &node.image
            && let Some(source) = &image.source
        {
            out.insert(node.id.to_string(), image_src(source, asset_bytes));
        }
    });
    out
}

fn image_src(source: &str, asset_bytes: &BTreeMap<String, Vec<u8>>) -> String {
    if source.starts_with("data:") {
        // Embedded source: the template embeds the same bytes (self-contained).
        return source.to_string();
    }
    match asset_bytes.get(source) {
        Some(bytes) if !bytes.is_empty() => {
            // Bytes decide the media type; the extension is the fallback hint.
            // Unrecognized bytes keep the path reference (never a bogus
            // `data:application/octet-stream` that no browser renders).
            match core2::media_type_for_bytes(bytes).or_else(|| media_type_from_extension(source)) {
                Some(media_type) => {
                    format!("data:{media_type};base64,{}", rpt_core::b64::encode(bytes))
                }
                None => source.to_string(),
            }
        }
        // No bytes available: reference the reportset-relative path; the host
        // serves the file beside the manifest. Never a guessed data URI.
        _ => source.to_string(),
    }
}

fn media_type_from_extension(path: &str) -> Option<&'static str> {
    let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "svg" => Some("image/svg+xml"),
        _ => None,
    }
}
