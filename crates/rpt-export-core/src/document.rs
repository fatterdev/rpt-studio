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
    /// Absolute model path when the document declares a neutral data model
    /// (D019). Exporters are case-sensitive: this exact path is matched
    /// structurally against template bindings (never case-folded).
    pub model_path: Option<String>,
    pub kind: FieldType,
    pub label: Option<String>,
}

impl ExportField {
    /// `true` for a non-bindable formula catalog entry (`@Name`): Crystal
    /// formulas lower to script bindings (`rs-expr`) and are never data keys
    /// or model properties. Parameter declarations (`?Name`) stay bindable.
    pub fn is_formula(&self) -> bool {
        self.path.starts_with('@')
    }
}

/// Splits a first-row access path (`orders[0].qty`) into its collection prefix
/// and the item-relative rest (`orders`, `qty`). Returns `None` for ordinary
/// dotted paths.
pub(crate) fn split_first_row_path(path: &str) -> Option<(&str, &str)> {
    let index = path.find("[0].")?;
    let prefix = &path[..index];
    let rest = &path[index + 4..];
    (!prefix.is_empty() && !rest.is_empty()).then_some((prefix, rest))
}

pub(crate) fn path_after_prefix<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        return None;
    }
    let rest = path.strip_prefix(prefix)?.strip_prefix('.')?;
    (!rest.is_empty()).then_some(rest)
}

/// D022: a root-scope binding into a repeated collection (`Collection.Column`)
/// becomes an explicit first-row access (`Collection[0].Column`) so Handlebars,
/// Liquid, Razor, Vue and the list-typed model agree. Bindings inside a repeat
/// stay authored/alias-relative and are never rewritten.
fn first_row_path(path: &str, repeats: &[ExportRepeat]) -> Option<String> {
    for repeat in repeats {
        for prefix in [&repeat.collection_path, &repeat.alias] {
            if let Some(rest) = path_after_prefix(path, prefix) {
                return Some(format!("{prefix}[0].{rest}"));
            }
        }
    }
    None
}

fn rewrite_first_row_node(node: &mut ResolvedNode, repeats: &[ExportRepeat], inside_repeat: bool) {
    let rewrite = |path: &mut Option<String>| {
        if inside_repeat {
            return;
        }
        if let Some(value) = path.as_deref()
            && let Some(rewritten) = first_row_path(value, repeats)
        {
            *path = Some(rewritten);
        }
    };
    match node {
        ResolvedNode::Section { children, .. } => {
            for child in children {
                rewrite_first_row_node(child, repeats, inside_repeat);
            }
        }
        ResolvedNode::Conditional {
            condition,
            children,
            ..
        } => {
            if let Some(condition) = condition
                && !inside_repeat
                && let Some(rewritten) = first_row_path(&condition.field_path, repeats)
            {
                condition.field_path = rewritten;
            }
            for child in children {
                rewrite_first_row_node(child, repeats, inside_repeat);
            }
        }
        ResolvedNode::Table { table, .. } => {
            for row in &mut table.rows {
                for cell in &mut row.cells {
                    for child in &mut cell.children {
                        rewrite_first_row_node(child, repeats, inside_repeat);
                    }
                }
            }
        }
        ResolvedNode::Field { path, .. }
        | ResolvedNode::Checkbox { path, .. }
        | ResolvedNode::Barcode { path, .. } => rewrite(path),
        ResolvedNode::Repeat {
            groups, children, ..
        } => {
            for group in groups {
                if let Some(band) = &mut group.header {
                    rewrite_first_row_node(band, repeats, true);
                }
                if let Some(band) = &mut group.footer {
                    rewrite_first_row_node(band, repeats, true);
                }
            }
            for child in children {
                rewrite_first_row_node(child, repeats, true);
            }
        }
        ResolvedNode::Text { .. }
        | ResolvedNode::Image { .. }
        | ResolvedNode::Crosstab { .. }
        | ResolvedNode::Chart { .. }
        | ResolvedNode::Gauge { .. }
        | ResolvedNode::Sparkline { .. }
        | ResolvedNode::Map { .. } => {}
    }
}

/// Collects the exact data paths referenced by the resolved document tree
/// (field/checkbox/barcode bindings, conditions, runs and visual definitions).
/// Paths are kept verbatim: exporters are case-sensitive and never canonicalize
/// authored bindings.
fn collect_resolved_paths(node: &ResolvedNode, out: &mut Vec<String>) {
    fn push(out: &mut Vec<String>, path: &str) {
        if !path.is_empty() && !out.iter().any(|existing| existing == path) {
            out.push(path.to_string());
        }
    }
    match node {
        ResolvedNode::Section { children, .. } => {
            for child in children {
                collect_resolved_paths(child, out);
            }
        }
        ResolvedNode::Conditional {
            condition,
            children,
            ..
        } => {
            if let Some(condition) = condition {
                push(out, &condition.field_path);
            }
            for child in children {
                collect_resolved_paths(child, out);
            }
        }
        ResolvedNode::Text { runs, .. } => {
            if let Some(runs) = runs {
                for run in runs {
                    if let Some(path) = &run.field_path {
                        push(out, path);
                    }
                }
            }
        }
        ResolvedNode::Image { data_path, .. } => {
            if let Some(path) = data_path {
                push(out, path);
            }
        }
        ResolvedNode::Table { table, .. } => {
            for row in &table.rows {
                for cell in &row.cells {
                    for child in &cell.children {
                        collect_resolved_paths(child, out);
                    }
                }
            }
        }
        ResolvedNode::Field { path, .. }
        | ResolvedNode::Checkbox { path, .. }
        | ResolvedNode::Barcode { path, .. } => {
            if let Some(path) = path {
                push(out, path);
            }
        }
        ResolvedNode::Crosstab { def, .. } => {
            push(out, &def.row_key_path);
            push(out, &def.col_key_path);
            push(out, &def.measure_path);
        }
        ResolvedNode::Chart { def, .. } => {
            push(out, &def.category_path);
            for series in &def.series {
                push(out, &series.path);
            }
        }
        ResolvedNode::Gauge { def, .. } => push(out, &def.value_path),
        ResolvedNode::Sparkline { def, .. } => {
            push(out, &def.category_path);
            push(out, &def.value_path);
        }
        ResolvedNode::Map { def, .. } => {
            push(out, &def.regions_path);
            push(out, &def.name_path);
            push(out, &def.value_path);
            push(out, &def.geometry_path);
        }
        ResolvedNode::Repeat {
            groups, children, ..
        } => {
            for group in groups {
                if let Some(band) = &group.header {
                    collect_resolved_paths(band, out);
                }
                if let Some(band) = &group.footer {
                    collect_resolved_paths(band, out);
                }
            }
            for child in children {
                collect_resolved_paths(child, out);
            }
        }
    }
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
        let mut document = Self {
            meta_name: ir.meta.name.clone(),
            layout: ir.layout,
            page_setup: ir.page_setup.clone(),
            fields: ir
                .fields
                .iter()
                .map(|field| ExportField {
                    path: field.path.clone(),
                    model_path: None,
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
        };
        document.apply_first_row_bindings();
        document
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
        let mut document = Self {
            meta_name: ir.meta.name.clone(),
            layout: ir.layout,
            page_setup: export_page_setup(&ir.page_setup),
            fields: ir
                .fields
                .iter()
                .map(|field| ExportField {
                    path: field.path.clone(),
                    model_path: field.model_path.clone(),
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
        };
        document.apply_first_row_bindings();
        document
    }

    /// D022: rewrites root-scope bindings over a repeated collection to
    /// explicit first-row access (`Collection[0].Column`). Repeat-scoped
    /// bindings (inside a repeat node or group band) stay authored/alias
    /// relative.
    fn apply_first_row_bindings(&mut self) {
        rewrite_first_row_node(&mut self.root, &self.repeats, false);
    }

    /// The exact data paths referenced by the resolved document tree, in
    /// document order. The model and sample-data generators use these to match
    /// template bindings verbatim (case-sensitive; no canonicalization).
    pub(crate) fn resolved_binding_paths(&self) -> Vec<String> {
        let mut out = Vec::new();
        collect_resolved_paths(&self.root, &mut out);
        out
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
