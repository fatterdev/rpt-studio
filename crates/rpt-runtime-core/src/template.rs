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
//! the caller's `path -> bytes` map, and a missing file degrades to the honest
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

use crate::render::{RenderError, RenderOptions, RenderResult, RuntimeWarning, WarningCode};
use crate::{ComputeTotalsResult, PdfRenderResult};

/// A runtime-ready template: the v1-shaped execution document adapted from the
/// loaded v0/v1/v2 source, plus the non-fatal reader findings the render
/// surfaces (unknown additive properties/enums, never silent).
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeTemplate {
    ir: ProjectIr,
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
            warnings: Vec::new(),
        }
    }

    /// The v1-shaped execution document the render engine consumes.
    pub fn ir(&self) -> &ProjectIr {
        &self.ir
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
        Self {
            ir,
            warnings: loaded.warnings,
        }
    }
}

/// Renders a loaded template to HTML (`renderToHtml` for `"0"`, `"1"` and
/// `"2"` sources). Load warnings ride first, then the evaluation warnings.
pub fn render_template_to_html(
    template: &RuntimeTemplate,
    data: &Value,
    options: &RenderOptions,
) -> Result<RenderResult, RenderError> {
    let mut result = crate::render::render_to_html(&template.ir, data, options)?;
    let mut warnings = load_warnings(template);
    warnings.append(&mut result.warnings);
    result.warnings = warnings;
    Ok(result)
}

/// Renders a loaded template to byte-direct PDF (same evaluation contract and
/// warnings as [`render_template_to_html`]).
pub fn render_template_to_pdf(
    template: &RuntimeTemplate,
    data: &Value,
    options: &RenderOptions,
) -> Result<PdfRenderResult, RenderError> {
    let mut result = crate::render_to_pdf(&template.ir, data, options)?;
    let mut warnings = load_warnings(template);
    warnings.append(&mut result.warnings);
    result.warnings = warnings;
    Ok(result)
}

/// Report-scope totals over the loaded template (same map the exporter engine
/// calls resolve against). Load warnings ride first, like the render surfaces.
pub fn compute_template_totals(template: &RuntimeTemplate, data: &Value) -> ComputeTotalsResult {
    let mut result = crate::compute_totals(&template.ir, data);
    let mut warnings = load_warnings(template);
    warnings.append(&mut result.warnings);
    result.warnings = warnings;
    result
}

fn load_warnings(template: &RuntimeTemplate) -> Vec<RuntimeWarning> {
    template
        .warnings
        .iter()
        .map(|finding| RuntimeWarning {
            node_id: finding.node_id.clone().unwrap_or_default(),
            code: if finding.code == "property.unknown" {
                WarningCode::UnknownProperty
            } else {
                WarningCode::UnsupportedValue
            },
            message: match &finding.path {
                Some(path) => format!("{}: {} ({path})", finding.code, finding.message),
                None => format!("{}: {}", finding.code, finding.message),
            },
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
        fields: ir.fields.iter().map(adapt_field).collect(),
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
                // Inert provenance roles have no evaluation semantics.
                core_v2::Role::ReportHeader
                | core_v2::Role::ReportFooter
                | core_v2::Role::GroupHeader
                | core_v2::Role::GroupFooter
                | core_v2::Role::Detail
                | core_v2::Role::Other(_) => None,
            }),
        };
        if let Some(image) = &node.image {
            out.asset_id = self.image(&image.source);
        }
        // An unknown additive symbology is warned by the reader; the value is
        // not bound so the closed v1 renderer draws the honest empty box
        // (`barcodeFailed`) instead of guessing Code 128.
        let unsupported_barcode = matches!(
            &node.barcode,
            Some(def) if matches!(def.symbology, core_v2::BarcodeSymbology::Other(_))
        );
        if let Some(data) = &node.data {
            if !unsupported_barcode {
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
                    sort_dir: group.sort_dir.clone(),
                    repeat_header: group.repeat_header,
                    header: group.header.as_ref().map(|band| self.node(band)),
                    footer: group.footer.as_ref().map(|band| self.node(band)),
                })
                .collect(),
            filter: repeat.filter.as_ref().and_then(supported_expr),
        }
    }

    /// Resolves one hybrid `image.source` to an `assets[]` entry (embedded
    /// data URI or external bytes). A missing external file stays `None` — the
    /// renderer emits the honest empty box + `missingAsset`.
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

fn adapt_field(field: &core_v2::Field) -> Field {
    Field {
        path: field.path.clone(),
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
            })
        }),
        prompt: field.prompt.clone(),
        default: field.default.clone(),
        multi: field.multi,
    }
}

fn adapt_chart(chart: &core_v2::ChartDef) -> Option<ChartDef> {
    let kind = match &chart.kind {
        core_v2::ChartKind::Bar => ChartKind::Bar,
        core_v2::ChartKind::Line => ChartKind::Line,
        core_v2::ChartKind::Pie => ChartKind::Pie,
        // Additive kinds are warned by the reader; dropping the def makes the
        // closed v1 renderer draw its honest empty placeholder + `chartFailed`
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
