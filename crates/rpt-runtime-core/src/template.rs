//! Template loading for the runtime: `"0"`/`"1"` documents migrate in memory,
//! `"2"` documents execute directly (D015 / WP16, docs/formats/rpts-v2.md §10).
//!
//! The rendering engine keeps its v1 execution model (`bindings[]`, `repeats[]`,
//! …): the v2 reader inlines those registries on the nodes, so this module
//! **adapts** a validated v2 document back onto the engine's node shape. The
//! v2 path never reads a v1 registry from the file — it reads the inline
//! `data`/`repeat`/`condition`/`hideWhen`/`totalId`/`image` fields and builds
//! the execution registries in memory. Parity with the legacy path is then a
//! property of the migration, not of a second renderer.
//!
//! The v2 asset model is hybrid (`image.source` = reportset-relative path or
//! `data:` URI): embedded sources stay inline, external sources resolve from
//! the caller's `path -> bytes` map, and a missing file degrades to the typed
//! empty box + `missingAsset` warning (never a broken render).
//!
//! v2 metadata without evaluation semantics in this WP stays out of the
//! execution model: `gridRef` is checked metadata (the `frame` remains the
//! rendering truth), `behavior` executes the v1 defaults (`wrap`/`float`), and
//! inert roles (`reportHeader`…`detail`) never become page stamps. The reader
//! validates those fields; the runtime does not turn them into geometry.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rpt_core::v2::assets::{ImageSource, media_type_for_bytes, parse_image_source};
use rpt_core::v2::{self as core_v2, Finding};
use rpt_core::{
    Asset, Binding, ChartDef, ChartKind, ChartSeries, Condition, Field, FieldFormat, FieldType,
    FormatKind, GroupDef, Layout, Meta, Node, NodeId, PageSetup, ProjectIr, Repeat, SectionRole,
    TotalDef, Visibility,
};
use serde_json::Value;

use crate::render::{
    Diagnostic, RenderError, RenderOptions, RenderResult, codes, split_diagnostics,
};
use crate::{ComputeTotalsResult, PdfRenderResult};

/// A runtime-ready template: the v1-shaped execution document adapted from the
/// loaded v0/v1/v2 source, plus the non-fatal reader findings the render
/// surfaces (unknown additive properties/enums, never silent).
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeTemplate {
    ir: ProjectIr,
    /// First-class variables of the v2 source (D018 / CE3); the legacy
    /// adapter has no slot for them, so the template keeps them here.
    variables: Vec<core_v2::VariableDef>,
    /// The CE3 visual kinds (gauge/sparkline/map) of the v2 source: the
    /// frozen v1 node model has no payload slot, so the render substitutes
    /// them into the resolved tree by node id.
    special_kinds: std::collections::HashMap<String, core_v2::Node>,
    /// The binding paths the data model declares required (D019): an absent
    /// required value fails the render, an absent optional value renders the
    /// explicit empty value with a `value.missing` warning (D018 / CE5).
    required: std::collections::HashSet<String>,
    /// Conditional-style rules (PR5, docs/FORMAT.md §Conditional styles) of
    /// the v2 source keyed by node id: the adapted v1 model has no slot for
    /// them, so the render attaches them to the resolved tree.
    style_when: std::collections::HashMap<String, Vec<core_v2::StyleWhenRule>>,
    /// Section id → outline title (v2 label, first text or role; D020 / WP41).
    labels: BTreeMap<String, String>,
    /// `meta.author` of the v2 source (PDF `/Author`).
    author: Option<String>,
    warnings: Vec<Finding>,
}

impl RuntimeTemplate {
    /// Loads a `.rpts` document from JSON text.
    ///
    /// - `"0"`/`"1"` migrate in memory through [`rpt_core::v2::from_json_str`].
    /// - `"2"` executes directly (validated by the v2 reader).
    /// - Any other version is refused loudly.
    ///
    /// `assets` maps every external `image.source` path to its bytes; embedded
    /// `data:` sources need no entry. A missing entry is a render-time
    /// degradation (`missingAsset`), not a load error.
    pub fn from_json_str(
        text: &str,
        assets: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, RenderError> {
        let loaded =
            core_v2::from_json_str(text).map_err(|err| RenderError::Template(err.to_string()))?;
        Ok(Self::from_loaded(loaded, assets))
    }

    /// Reads an already-parsed JSON value (same contract as
    /// [`Self::from_json_str`]).
    pub fn from_json_value(
        value: Value,
        assets: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, RenderError> {
        let loaded = core_v2::from_json_value(value)
            .map_err(|err| RenderError::Template(err.to_string()))?;
        Ok(Self::from_loaded(loaded, assets))
    }

    /// Wraps a legacy v1 document the caller already holds (no migration
    /// warnings, no external assets — v1 images live in `assets[]`).
    pub fn from_v1(ir: ProjectIr) -> Self {
        Self {
            ir,
            variables: Vec::new(),
            special_kinds: std::collections::HashMap::new(),
            required: std::collections::HashSet::new(),
            style_when: std::collections::HashMap::new(),
            labels: BTreeMap::new(),
            author: None,
            warnings: Vec::new(),
        }
    }

    /// The v1-shaped execution document the render engine consumes.
    pub fn ir(&self) -> &ProjectIr {
        &self.ir
    }

    /// The v2 first-class variables (D018 / CE3).
    pub fn variables(&self) -> &[core_v2::VariableDef] {
        &self.variables
    }

    /// The v2 CE3 visual kinds (gauge/sparkline/map) keyed by node id.
    pub fn special_kinds(&self) -> &std::collections::HashMap<String, core_v2::Node> {
        &self.special_kinds
    }

    /// The binding paths the data model declares required (D019).
    pub fn required(&self) -> &std::collections::HashSet<String> {
        &self.required
    }

    /// The v2 conditional-style rules (PR5) keyed by node id.
    pub fn style_when(&self) -> &std::collections::HashMap<String, Vec<core_v2::StyleWhenRule>> {
        &self.style_when
    }

    /// The section id → outline title map (D020 / WP41).
    pub fn labels(&self) -> &BTreeMap<String, String> {
        &self.labels
    }

    /// The v2 `meta.author` (PDF `/Author`).
    pub fn author(&self) -> Option<&str> {
        self.author.as_deref()
    }

    /// Non-fatal findings from the v2 reader (unknown additive properties and
    /// enum values). The render prepends them to its own warnings.
    pub fn load_warnings(&self) -> &[Finding] {
        &self.warnings
    }

    fn from_loaded(loaded: core_v2::Loaded, external: &BTreeMap<String, Vec<u8>>) -> Self {
        // The migration carries the bytes of legacy `assets[]`; the caller
        // supplies files for v2 path sources. Migration bytes win on a shared
        // path (they are the document's own content).
        let mut assets = loaded.assets;
        for (path, bytes) in external {
            assets.entry(path.clone()).or_insert_with(|| bytes.clone());
        }
        let ir = adapt(&loaded.ir, &assets);
        let mut labels = BTreeMap::new();
        collect_section_labels(&loaded.ir.document, &mut labels);
        let mut special_kinds = std::collections::HashMap::new();
        let mut style_when = std::collections::HashMap::new();
        loaded.ir.document.for_each_node(&mut |node| {
            if matches!(
                node.kind,
                rpt_core::NodeKind::Gauge | rpt_core::NodeKind::Sparkline | rpt_core::NodeKind::Map
            ) {
                special_kinds.insert(node.id.to_string(), node.clone());
            }
            if !node.style_when.is_empty() {
                style_when.insert(node.id.to_string(), node.style_when.clone());
            }
        });
        Self {
            ir,
            variables: loaded.ir.variables.clone(),
            special_kinds,
            required: core_v2::required_field_paths(&loaded.ir),
            style_when,
            labels,
            author: loaded.ir.meta.author.clone(),
            warnings: loaded.warnings,
        }
    }
}

/// Renders a loaded template to HTML (`renderToHtml` for `"0"`, `"1"` and
/// `"2"` sources). Load diagnostics ride first, then the evaluation ones; a
/// load-time construct error (unknown enum from a newer producer) fails the
/// render (D018 / CE5).
pub fn render_template_to_html(
    template: &RuntimeTemplate,
    data: &Value,
    options: &RenderOptions,
) -> Result<RenderResult, RenderError> {
    let mut result = crate::render::render_to_html_with_kinds_and_styles(
        &template.ir,
        data,
        options,
        template.variables(),
        template.special_kinds(),
        template.required(),
        template.style_when(),
    )?;
    let mut diagnostics = load_diagnostics(template);
    diagnostics.append(&mut result.warnings);
    diagnostics.append(&mut result.errors);
    let (warnings, errors) = split_diagnostics(diagnostics);
    result.ok = errors.is_empty();
    result.html = if result.ok {
        result.html
    } else {
        String::new()
    };
    result.warnings = warnings;
    result.errors = errors;
    Ok(result)
}

/// Renders a loaded template to byte-direct PDF (same evaluation contract and
/// diagnostics as [`render_template_to_html`]).
pub fn render_template_to_pdf(
    template: &RuntimeTemplate,
    data: &Value,
    options: &RenderOptions,
) -> Result<PdfRenderResult, RenderError> {
    let mut result = crate::render_to_pdf_with_kinds_and_styles(
        &template.ir,
        data,
        options,
        template.variables(),
        template.special_kinds(),
        template.required(),
        template.style_when(),
        Some(template.labels()),
        template.author(),
    )?;
    let mut diagnostics = load_diagnostics(template);
    diagnostics.append(&mut result.warnings);
    diagnostics.append(&mut result.errors);
    let (warnings, errors) = split_diagnostics(diagnostics);
    result.ok = errors.is_empty();
    if !result.ok {
        result.bytes.clear();
    }
    result.warnings = warnings;
    result.errors = errors;
    Ok(result)
}

/// Lays a loaded template out into the backend-neutral layout snapshot
/// (`crate::snapshot`): page geometry, draw operations in page-absolute
/// millimetres, and the same structured diagnostics as the HTML/PDF renders.
/// The layout parity harness and the AI-assisted import flow consume this
/// surface; it is a projection of the single layout pipeline, never a second
/// renderer.
pub fn render_template_to_layout(
    template: &RuntimeTemplate,
    data: &Value,
    _options: &RenderOptions,
) -> Result<crate::LayoutSnapshot, RenderError> {
    let (pages, diagnostics, _name, _bookmarks) = crate::layout_to_pages(
        &template.ir,
        data,
        template.variables(),
        template.special_kinds(),
        template.required(),
        template.style_when(),
    )?;
    let mut all = load_diagnostics(template);
    all.extend(diagnostics);
    let (warnings, errors) = split_diagnostics(all);
    Ok(crate::snapshot::snapshot_from_pages(
        &pages, warnings, errors,
    ))
}

/// Report-scope totals over the loaded template (same map the exporter engine
/// calls resolve against). Load warnings ride first, like the render surfaces.
pub fn compute_template_totals(template: &RuntimeTemplate, data: &Value) -> ComputeTotalsResult {
    let mut result = crate::compute_totals(&template.ir, data);
    let mut warnings = load_diagnostics(template)
        .into_iter()
        .filter(Diagnostic::is_warning)
        .collect::<Vec<_>>();
    warnings.append(&mut result.warnings);
    result.warnings = warnings;
    result
}

/// Section id → outline title: the v2 label, the first text or the inert role
/// (D020 / WP41). Page-header/footer sections are stamps, not bookmarks.
fn collect_section_labels(node: &core_v2::Node, out: &mut BTreeMap<String, String>) {
    if node.kind == rpt_core::NodeKind::Section {
        let title = node
            .label
            .as_deref()
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .map(str::to_string)
            .or_else(|| first_text_v2(node))
            .or_else(|| node.role.as_ref().map(role_label).map(str::to_string));
        if let Some(title) = title {
            out.insert(node.id.to_string(), title);
        }
    }
    for child in node.children.iter().flatten() {
        collect_section_labels(child, out);
    }
    if let Some(table) = &node.table {
        for row in &table.rows {
            for cell in &row.cells {
                for child in &cell.children {
                    collect_section_labels(child, out);
                }
            }
        }
    }
}

fn first_text_v2(node: &core_v2::Node) -> Option<String> {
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
        if let Some(text) = first_text_v2(child) {
            return Some(text);
        }
    }
    if let Some(table) = &node.table {
        for row in &table.rows {
            for cell in &row.cells {
                for child in &cell.children {
                    if let Some(text) = first_text_v2(child) {
                        return Some(text);
                    }
                }
            }
        }
    }
    None
}

fn role_label(role: &core_v2::Role) -> &'static str {
    match role {
        core_v2::Role::PageHeader => "Page header",
        core_v2::Role::PageFooter => "Page footer",
        core_v2::Role::ReportHeader => "Report header",
        core_v2::Role::ReportFooter => "Report footer",
        core_v2::Role::GroupHeader => "Group header",
        core_v2::Role::GroupFooter => "Group footer",
        core_v2::Role::Detail => "Detail",
        core_v2::Role::Other(_) => "Section",
    }
}

/// Maps the v2 reader findings to the diagnostic contract (D018 / CE5):
/// unknown additive properties stay warnings (forward-compatible read);
/// unknown enum values that drive execution are `enum.unsupported` errors —
/// the render fails instead of applying a placeholder fallback.
fn load_diagnostics(template: &RuntimeTemplate) -> Vec<Diagnostic> {
    template
        .warnings
        .iter()
        .map(|finding| {
            let message = match &finding.path {
                Some(path) => format!("{}: {} ({path})", finding.code, finding.message),
                None => format!("{}: {}", finding.code, finding.message),
            };
            let diagnostic = if finding.code == "property.unknown" {
                Diagnostic::warning(codes::PROPERTY_UNKNOWN, message)
            } else if finding.code == "node.unknown-role" || finding.code.starts_with("behavior.") {
                // Inert provenance/behavior metadata: no execution semantics
                // (the documented default behavior applies).
                Diagnostic::warning(codes::ROLE_UNKNOWN, message)
            } else if finding.code == "chart.empty" {
                // D018 / CE6: the explicit empty chart renders the bare axes;
                // the source gap is a warning, not a construct error.
                Diagnostic::warning(codes::CHART_EMPTY, message)
            } else if finding.severity == core_v2::Severity::Error {
                Diagnostic::error(codes::TEMPLATE_INVALID, message)
            } else {
                // Every other v2 reader warning is an unknown enum value that
                // drives execution (barcode symbology, chart kind, condition
                // operator, field type, format kind, total kind/scope, ...).
                Diagnostic::error(codes::ENUM_UNSUPPORTED, message)
            };
            let diagnostic = match &finding.node_id {
                Some(node_id) => diagnostic.at_node(node_id.clone()),
                None => diagnostic,
            };
            match &finding.path {
                Some(path) => diagnostic.at_path(path.clone()),
                None => diagnostic,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// v2 → execution-model adapter
// ---------------------------------------------------------------------------

fn adapt(ir: &core_v2::ProjectIr, external: &BTreeMap<String, Vec<u8>>) -> ProjectIr {
    let mut adapter = Adapter {
        external,
        assets: Vec::new(),
        asset_ids: HashMap::new(),
        used_asset_ids: BTreeSet::new(),
        bindings: Vec::new(),
        repeats: Vec::new(),
        conditions: Vec::new(),
        visibilities: Vec::new(),
        total_nodes: BTreeMap::new(),
    };
    let document = adapter.node(&ir.document);
    let totals = ir
        .totals
        .iter()
        .map(|total| TotalDef {
            id: total.id.clone(),
            node_ids: adapter
                .total_nodes
                .get(&total.id)
                .cloned()
                .unwrap_or_default(),
            kind: total.kind.clone(),
            field_path: total.field_path.clone(),
            scope: total.scope.clone(),
            reset_on: total.reset_on.clone(),
        })
        .collect();
    ProjectIr {
        // The engine keys on the v0/v1 schema/layout pair; v2 decouples them.
        // The adapted document is internal — producers never see this value.
        schema_version: match ir.layout {
            Layout::Positioned => rpt_core::IR_SCHEMA_VERSION_POSITIONED.to_string(),
            Layout::Flow => rpt_core::IR_SCHEMA_VERSION_FLOW.to_string(),
        },
        meta: Meta {
            name: ir.meta.name.clone(),
            description: ir.meta.description.clone(),
            importer: ir.meta.importer.clone(),
        },
        page_setup: PageSetup {
            size: ir.page_setup.size.clone(),
            margins: ir.page_setup.margins.clone(),
            columns: ir.page_setup.columns,
            running_header: ir.page_setup.running_header.clone(),
            running_footer: ir.page_setup.running_footer.clone(),
            show_page_numbers: ir.page_setup.show_page_numbers,
        },
        fields: ir.fields.iter().flat_map(adapt_fields).collect(),
        document,
        layout: ir.layout,
        bindings: adapter.bindings,
        repeats: adapter.repeats,
        conditions: adapter.conditions,
        visibilities: adapter.visibilities,
        losses: ir.losses.clone(),
        decisions: ir.decisions.clone(),
        totals,
        assets: adapter.assets,
    }
}

struct Adapter<'a> {
    external: &'a BTreeMap<String, Vec<u8>>,
    assets: Vec<Asset>,
    asset_ids: HashMap<String, String>,
    used_asset_ids: BTreeSet<String>,
    bindings: Vec<Binding>,
    repeats: Vec<Repeat>,
    conditions: Vec<Condition>,
    visibilities: Vec<Visibility>,
    total_nodes: BTreeMap<String, Vec<NodeId>>,
}

impl Adapter<'_> {
    fn node(&mut self, node: &core_v2::Node) -> Node {
        let mut out = Node {
            id: node.id.clone(),
            kind: node.kind,
            text: node.text.clone(),
            runs: node.runs.clone(),
            asset_id: None,
            table: node.table.as_ref().map(|table| self.table(table)),
            checkbox: node.checkbox.clone(),
            barcode: node.barcode.as_ref().map(|def| rpt_core::BarcodeDef {
                symbology: match &def.symbology {
                    core_v2::BarcodeSymbology::Code128 => rpt_core::BarcodeSymbology::Code128,
                    core_v2::BarcodeSymbology::Code39 => rpt_core::BarcodeSymbology::Code39,
                    core_v2::BarcodeSymbology::Ean13 => rpt_core::BarcodeSymbology::Ean13,
                    core_v2::BarcodeSymbology::Qr => rpt_core::BarcodeSymbology::Qr,
                    // Additive values are warned by the reader; the v1
                    // execution model has no open symbology slot.
                    core_v2::BarcodeSymbology::Other(_) => rpt_core::BarcodeSymbology::Code128,
                },
            }),
            crosstab: node.crosstab.clone(),
            chart: node.chart.as_ref().and_then(adapt_chart),
            children: node
                .children
                .as_ref()
                .map(|children| children.iter().map(|child| self.node(child)).collect()),
            style_hints: node.style_hints.clone(),
            frame: node.frame.clone(),
            role: node.role.as_ref().and_then(|role| match role {
                core_v2::Role::PageHeader => Some(SectionRole::PageHeader),
                core_v2::Role::PageFooter => Some(SectionRole::PageFooter),
                core_v2::Role::ReportHeader => Some(SectionRole::ReportHeader),
                core_v2::Role::ReportFooter => Some(SectionRole::ReportFooter),
                core_v2::Role::GroupHeader => Some(SectionRole::GroupHeader),
                core_v2::Role::GroupFooter => Some(SectionRole::GroupFooter),
                core_v2::Role::Detail => Some(SectionRole::Detail),
                core_v2::Role::Other(_) => None,
            }),
        };
        if let Some(image) = &node.image {
            out.asset_id = match (&image.source, &image.path) {
                (Some(source), _) => self.image(source),
                (None, Some(path)) => {
                    Some(format!("{}{path}", rpt_core::v2::IMAGE_DATA_PATH_PREFIX))
                }
                (None, None) => None,
            };
            // A declared external source with no bytes keeps a marker so the
            // renderer reports `image.asset` instead of treating it as a
            // placement without a source (D018 / CE5).
            if out.asset_id.is_none()
                && let Some(source) = &image.source
            {
                out.asset_id = Some(format!("missing-asset:{source}"));
            }
        }
        // An unknown additive symbology is warned by the reader; the value is
        // not bound so the closed v1 renderer draws the empty box
        // (`barcodeFailed`) instead of guessing Code 128.
        let unsupported_barcode = matches!(
            &node.barcode,
            Some(def) if matches!(def.symbology, core_v2::BarcodeSymbology::Other(_))
        );
        if let Some(data) = &node.data
            && !unsupported_barcode
        {
            let field_path = data.field_path.clone().unwrap_or_default();
            let expr = data.expr.as_ref().and_then(supported_expr);
            if !field_path.trim().is_empty() || expr.is_some() {
                self.bindings.push(Binding {
                    node_id: out.id.clone(),
                    field_path,
                    expr,
                });
            }
        }
        if let Some(total_id) = &node.total_id {
            self.total_nodes
                .entry(total_id.clone())
                .or_default()
                .push(out.id.clone());
        }
        if let Some(repeat) = &node.repeat {
            let repeat = self.repeat(&out.id, repeat);
            self.repeats.push(repeat);
        }
        if let Some(condition) = &node.condition {
            self.conditions.push(Condition {
                node_id: out.id.clone(),
                field_path: condition.field_path.clone(),
                operator: condition.operator.clone(),
                value: condition.value.clone(),
            });
        }
        if let Some(guard) = &node.hide_when {
            self.visibilities.push(Visibility {
                node_id: out.id.clone(),
                // An unknown engine is not executed as Rhai: the guard stays
                // unresolved (hidden, fail-safe) and the reader warning says
                // why.
                expr: guard.as_ref().and_then(supported_expr),
            });
        }
        out
    }

    fn table(&mut self, table: &core_v2::TableDef) -> rpt_core::TableDef {
        rpt_core::TableDef {
            columns: table.columns.clone(),
            rows: table
                .rows
                .iter()
                .map(|row| rpt_core::TableRow {
                    cells: row
                        .cells
                        .iter()
                        .map(|cell| rpt_core::TableCell {
                            children: cell.children.iter().map(|child| self.node(child)).collect(),
                            col_span: cell.col_span,
                            row_span: cell.row_span,
                            style_hints: cell.style_hints.clone(),
                        })
                        .collect(),
                })
                .collect(),
        }
    }

    fn repeat(&mut self, node_id: &NodeId, repeat: &core_v2::RepeatSpec) -> Repeat {
        Repeat {
            node_id: node_id.clone(),
            collection_path: repeat.collection_path.clone(),
            alias: repeat.alias.clone(),
            groups: repeat
                .groups
                .iter()
                .map(|group| GroupDef {
                    id: group.id.clone(),
                    key_path: group.key_path.clone(),
                    period: group.period,
                    sort_dir: group.sort_dir.clone(),
                    repeat_header: group.repeat_header,
                    keep_together: group.keep_together,
                    visible_groups_per_page: group.visible_groups_per_page,
                    start_new_page: group.start_new_page,
                    union: group.union,
                    min_height_to_start_new_page: group.min_height_to_start_new_page.clone(),
                    reset_page_number: group.reset_page_number,
                    header: group.header.as_ref().map(|band| self.node(band)),
                    footer: group.footer.as_ref().map(|band| self.node(band)),
                })
                .collect(),
            filter: repeat.filter.as_ref().and_then(supported_expr),
        }
    }

    /// Resolves one hybrid `image.source` to an `assets[]` entry (embedded
    /// data URI or external bytes). A missing external file stays `None` — the
    /// renderer emits the empty box + `missingAsset`.
    fn image(&mut self, source: &str) -> Option<String> {
        if let Some(id) = self.asset_ids.get(source) {
            return Some(id.clone());
        }
        let (media_type, bytes) = match parse_image_source(source) {
            Ok(ImageSource::DataUri {
                media_type,
                payload,
            }) => {
                let bytes = rpt_core::b64::decode(payload)?;
                (media_type.to_string(), bytes)
            }
            Ok(ImageSource::Path(path)) => {
                let bytes = self.external.get(path)?;
                if bytes.is_empty() {
                    return None;
                }
                let media_type = media_type_for_bytes(bytes)
                    .map(str::to_string)
                    .or_else(|| media_type_for_extension(path).map(str::to_string))
                    .unwrap_or_else(|| "application/octet-stream".to_string());
                (media_type, bytes.clone())
            }
            // The reader validates the grammar; an unvalidated in-memory
            // document degrades like a missing file.
            Err(_) => return None,
        };
        let hash = rpt_core::sha256_hex(source.as_bytes());
        let mut id = format!("img-{}", &hash[..12]);
        let base = id.clone();
        let mut counter = 2u32;
        while !self.used_asset_ids.insert(id.clone()) {
            id = format!("{base}-{counter}");
            counter += 1;
        }
        self.asset_ids.insert(source.to_string(), id.clone());
        self.assets.push(Asset {
            id: id.clone(),
            media_type,
            data_base64: rpt_core::b64::encode(&bytes),
        });
        Some(id)
    }
}

fn supported_expr(expr: &rpt_core::Expr) -> Option<rpt_core::Expr> {
    // The only engine this producer writes is Rhai; an unknown additive engine
    // must never be executed as Rhai (the reader warns `expr.unknown-lang`).
    (expr.lang == "rhai").then(|| expr.clone())
}

fn adapt_field(field: &core_v2::Field, path: String) -> Field {
    Field {
        path,
        kind: match &field.kind {
            core_v2::FieldType::String => FieldType::String,
            core_v2::FieldType::Number => FieldType::Number,
            core_v2::FieldType::Date => FieldType::Date,
            core_v2::FieldType::Boolean => FieldType::Boolean,
            // Additive types degrade to string (the reader warns).
            core_v2::FieldType::Other(_) => FieldType::String,
        },
        label: field.label.clone(),
        format: field.format.as_ref().and_then(|format| {
            let kind = match &format.kind {
                core_v2::FormatKind::Number => FormatKind::Number,
                core_v2::FormatKind::Date => FormatKind::Date,
                core_v2::FormatKind::Boolean => FormatKind::Boolean,
                // Additive kinds are warned by the reader; the documented
                // fallback is the raw value (no guessed formatting).
                core_v2::FormatKind::Other(_) => return None,
            };
            Some(FieldFormat {
                kind,
                pattern: format.pattern.clone(),
                suppress_if_zero: format.suppress_if_zero,
                reverse_sign: format.reverse_sign,
            })
        }),
        prompt: field.prompt.clone(),
        default: field.default.clone(),
        multi: field.multi,
    }
}

/// The legacy runtime field catalog carries the bindable path; when a v2 field
/// also declares a model path, that exact canonical path is a valid binding
/// form (e.g. Crystal report-scope bindings vs alias-scoped `fields[].path`).
/// Both entries are exact strings: no case folding is introduced.
fn adapt_fields(field: &core_v2::Field) -> Vec<Field> {
    let mut out = vec![adapt_field(field, field.path.clone())];
    if let Some(model_path) = &field.model_path
        && model_path != &field.path
    {
        out.push(adapt_field(field, model_path.clone()));
    }
    out
}

fn adapt_chart(chart: &core_v2::ChartDef) -> Option<ChartDef> {
    let kind = match &chart.kind {
        core_v2::ChartKind::Bar => ChartKind::Bar,
        core_v2::ChartKind::Line => ChartKind::Line,
        core_v2::ChartKind::Pie => ChartKind::Pie,
        // Additive kinds are warned by the reader; dropping the def makes the
        // closed v1 renderer draw its empty placeholder + `chartFailed`
        // instead of guessing a bar chart.
        core_v2::ChartKind::Other(_) => return None,
    };
    Some(ChartDef {
        kind,
        category_path: chart.category_path.clone(),
        series: chart
            .series
            .iter()
            .map(|series| ChartSeries {
                path: series.path.clone(),
                agg: series.agg.clone(),
            })
            .collect(),
        empty: chart.empty,
    })
}

fn media_type_for_extension(path: &str) -> Option<&'static str> {
    let extension = path.rsplit('.').next()?.to_ascii_lowercase();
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
