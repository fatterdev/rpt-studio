//! Private v2 producer helpers shared by the seven importers (WP18).
//!
//! The importers build `rpt_core::v2::ProjectIr` **directly**: `data`,
//! `repeat`, `condition`, `hideWhen`, `totalId` and `image.source` are inlined
//! on the node at construction time, `dataSources[]` is declared when the
//! source carries one, and the v0/v1 registries (`bindings`, `repeats`,
//! `conditions`, `visibilities`, `assets`, `assetId`) never exist in the
//! producer. This module only holds the shared constructors and the final
//! validation/finish step; it is not a migration layer.

use std::collections::HashSet;

use rpt_core::v2::{
    self, DataSource, Field, FieldFormat, FieldType, FormatKind, ImageSpec, Meta, Node, PageSetup,
    ProjectIr, TotalDef,
};
use rpt_core::{Frame, NodeId, NodeKind};

use crate::{ImportError, ImportReport, ImportedProject, LossLedger};

/// A v2 node with the given id/kind and every optional payload empty.
pub(crate) fn node(id: NodeId, kind: NodeKind) -> Node {
    Node::new(id.as_str(), kind).expect("allocated node id")
}

/// A v2 section with `children` and a positioned `frame`.
pub(crate) fn section(id: NodeId, children: Vec<Node>, frame: Frame) -> Node {
    node(id, NodeKind::Section)
        .with_children(children)
        .with_frame(frame)
}

/// A v2 text node.
pub(crate) fn text(id: NodeId, text: impl Into<String>, frame: Frame) -> Node {
    node(id, NodeKind::Text).with_text(text).with_frame(frame)
}

/// A v2 image node; `source` is a relative path or a `data:` URI. `None`
/// keeps the legal placement without data (empty box at render time).
pub(crate) fn image(id: NodeId, source: Option<String>, frame: Frame) -> Node {
    let node = node(id, NodeKind::Image).with_frame(frame);
    match source {
        Some(source) => node.with_image(ImageSpec {
            source: Some(source),
            path: None,
            fit: Some(v2::ImageFit::Contain),
        }),
        None => node,
    }
}

/// The self-contained `data:` URI for imported image bytes: the importer
/// cannot write companion files, so the bytes ride the document (rpts-v2
/// §5.6). The media type comes from the source/decode sniff.
pub(crate) fn data_uri(bytes: &[u8], media_type: &str) -> String {
    format!("data:{media_type};base64,{}", rpt_core::b64::encode(bytes))
}

/// A `dataSources[]` entry with a unique, grammar-safe id. `query` and
/// `description` are documentation only (never executed, D006/D010); secret
/// fragments (`Password=`, `Pwd=`, …) are redacted before they can reach the
/// file.
#[derive(Default)]
pub(crate) struct DataSources {
    items: Vec<DataSource>,
    ids: HashSet<String>,
}

impl DataSources {
    /// Declares one data source and returns its final (unique) id.
    pub(crate) fn declare(
        &mut self,
        id_hint: &str,
        kind: &str,
        description: Option<String>,
        query: Option<String>,
    ) -> String {
        let base = crate::util::sanitize_id(id_hint);
        let base = if base.is_empty() {
            "source".to_string()
        } else {
            base
        };
        let mut id = base.clone();
        let mut counter = 1usize;
        while !self.ids.insert(id.clone()) {
            counter += 1;
            id = format!("{base}-{counter}");
        }
        let query = query
            .map(|q| rpt_core::redact::redact_secrets(&q))
            .filter(|q| !q.trim().is_empty());
        let description = description
            .map(|d| rpt_core::redact::redact_secrets(&d))
            .filter(|d| !d.trim().is_empty());
        self.items.push(DataSource {
            id: id.clone(),
            kind: kind.to_string(),
            description,
            query,
            model_ref: None,
            model: None,
        });
        id
    }

    /// Attaches the neutral data model of a declared source (D019, §9.1).
    pub(crate) fn attach_model(&mut self, id: &str, model: v2::DataModel) {
        if let Some(source) = self.items.iter_mut().find(|source| source.id == id) {
            source.model = Some(model);
        }
    }

    /// Adopts a finished declaration verbatim (subreport inlining): the id is
    /// kept when free, suffixed deterministically when it collides.
    pub(crate) fn adopt(&mut self, mut source: DataSource) {
        let base = source.id.clone();
        let mut counter = 1usize;
        while !self.ids.insert(source.id.clone()) {
            counter += 1;
            source.id = format!("{base}-{counter}");
        }
        self.items.push(source);
    }

    pub(crate) fn into_vec(self) -> Vec<DataSource> {
        self.items
    }
}

/// A v2 repeat spec (groups/filter inline; the early registry is gone).
pub(crate) fn repeat(
    collection_path: String,
    alias: String,
    groups: Vec<v2::GroupDef>,
    filter: Option<rpt_core::Expr>,
) -> v2::RepeatSpec {
    v2::RepeatSpec {
        collection_path,
        alias,
        groups,
        filter,
    }
}

pub(crate) fn barcode(symbology: v2::BarcodeSymbology) -> v2::BarcodeDef {
    v2::BarcodeDef { symbology }
}

pub(crate) fn chart(
    kind: v2::ChartKind,
    category_path: String,
    series: Vec<v2::ChartSeries>,
) -> v2::ChartDef {
    v2::ChartDef {
        kind,
        category_path,
        series,
        empty: false,
    }
}

/// The explicit empty chart (D018 / CE6): the source declared a chart
/// placement with no definition. The renderer draws the bare axes and warns
/// `chart.empty`; importers emit it only for a source element that carries no
/// chart content at all (never to hide a shape outside the closed set).
pub(crate) fn chart_empty() -> v2::ChartDef {
    v2::ChartDef {
        kind: v2::ChartKind::Bar,
        category_path: String::new(),
        series: Vec::new(),
        empty: true,
    }
}

/// A v2 field: the source's type and optional display format translated into
/// the v2 closed enums.
pub(crate) fn field(
    path: String,
    kind: rpt_core::FieldType,
    label: Option<String>,
    format: Option<rpt_core::FieldFormat>,
    prompt: Option<String>,
    default: Option<serde_json::Value>,
    multi: Option<bool>,
) -> Field {
    Field {
        path,
        kind: field_type(kind),
        label,
        description: None,
        source_id: None,
        model_path: None,
        format: format.map(field_format),
        prompt,
        default,
        multi,
    }
}

pub(crate) fn field_type(kind: rpt_core::FieldType) -> FieldType {
    match kind {
        rpt_core::FieldType::String => FieldType::String,
        rpt_core::FieldType::Number => FieldType::Number,
        rpt_core::FieldType::Date => FieldType::Date,
        rpt_core::FieldType::Boolean => FieldType::Boolean,
    }
}

/// The legacy enum bridge used only by the subreport field-catalog merge (the
/// catalog's `by_path` keeps the legacy enum for its source-type logic).
pub(crate) fn legacy_field_type(kind: &FieldType) -> rpt_core::FieldType {
    match kind {
        FieldType::String => rpt_core::FieldType::String,
        FieldType::Number => rpt_core::FieldType::Number,
        FieldType::Date => rpt_core::FieldType::Date,
        FieldType::Boolean => rpt_core::FieldType::Boolean,
        FieldType::Other(_) => rpt_core::FieldType::String,
    }
}

pub(crate) fn field_format(format: rpt_core::FieldFormat) -> FieldFormat {
    FieldFormat {
        kind: match format.kind {
            rpt_core::FormatKind::Number => FormatKind::Number,
            rpt_core::FormatKind::Date => FormatKind::Date,
            rpt_core::FormatKind::Boolean => FormatKind::Boolean,
        },
        pattern: format.pattern,
        suppress_if_zero: format.suppress_if_zero,
        reverse_sign: format.reverse_sign,
    }
}

/// The v2 `meta` block; `version`/`author` are never fabricated.
pub(crate) fn meta(importer: &str, name: String, description: Option<String>) -> Meta {
    Meta {
        name,
        description,
        version: None,
        author: None,
        importer: Some(importer.to_string()),
    }
}

/// Validates the produced v2 document and finishes the import. A validation
/// failure is a hard error (D018 / CE4): the caller receives nothing to write,
/// never a partially-valid document with a decode note. The ledger's typed
/// diagnostics ride [`ImportedProject::diagnostics`].
pub(crate) fn finish(
    mut ir: ProjectIr,
    mut ledger: LossLedger,
    source_name: &str,
) -> Result<ImportedProject, ImportError> {
    if let Err(errors) = v2::validate_errors(&ir) {
        let first = errors
            .first()
            .map(|finding| {
                format!(
                    "{} at {}: {}",
                    finding.code,
                    finding.path.as_deref().unwrap_or("/"),
                    finding.message
                )
            })
            .unwrap_or_else(|| "unknown".to_string());
        return Err(ImportError::new(
            "import.validation",
            "ir",
            format!(
                "produced document failed v2 validation with {} error(s); first: {first}",
                errors.len()
            ),
        ));
    }
    let diagnostics = ledger.take_diagnostics();
    ir.losses = ledger.take();
    Ok(ImportedProject {
        ir,
        report: ImportReport {
            source: source_name.to_string(),
        },
        diagnostics,
    })
}

/// The slots every importer supplies to the single v2 assembly point.
pub(crate) struct ProjectParts {
    pub(crate) meta: Meta,
    pub(crate) page_setup: PageSetup,
    pub(crate) fields: Vec<Field>,
    pub(crate) document: Node,
    pub(crate) totals: Vec<TotalDef>,
    pub(crate) data_sources: Vec<DataSource>,
    pub(crate) variables: Vec<rpt_core::v2::VariableDef>,
    pub(crate) decisions: Vec<rpt_core::LossDecision>,
}

/// A finished import with no ledger entries yet (the importers push into the
/// ledger until the end).
pub(crate) fn project(parts: ProjectParts) -> ProjectIr {
    let ProjectParts {
        meta,
        page_setup,
        fields,
        document,
        totals,
        data_sources,
        variables,
        decisions,
    } = parts;
    ProjectIr {
        schema: Some(v2::SCHEMA_URL.to_string()),
        schema_version: v2::SCHEMA_VERSION.to_string(),
        layout: rpt_core::Layout::Positioned,
        meta,
        page_setup,
        data_sources,
        fields,
        document,
        totals,
        variables,
        losses: Vec::new(),
        decisions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpt_core::{Frame, MmSigned, NodeKind};

    fn blank_ir(document: Node) -> ProjectIr {
        project(ProjectParts {
            meta: meta("test", "t".to_string(), None),
            page_setup: PageSetup {
                size: rpt_core::PageSize::Preset(rpt_core::PresetSize::A4),
                margins: rpt_core::Margins {
                    top: crate::util::mm(0.0),
                    right: crate::util::mm(0.0),
                    bottom: crate::util::mm(0.0),
                    left: crate::util::mm(0.0),
                },
                columns: None,
                running_header: None,
                running_footer: None,
                show_page_numbers: None,
                grid: None,
            },
            fields: Vec::new(),
            document,
            totals: Vec::new(),
            data_sources: Vec::new(),
            variables: Vec::new(),
            decisions: Vec::new(),
        })
    }

    fn empty_frame() -> Frame {
        Frame {
            x: MmSigned::from_f64(0.0).unwrap(),
            y: MmSigned::from_f64(0.0).unwrap(),
            width: crate::util::mm(0.0),
            height: crate::util::mm(0.0),
        }
    }

    /// D018 / CE4: a document that fails validation is a hard `import.validation`
    /// error — the caller receives nothing to write, never a partial project.
    #[test]
    fn invalid_document_fails_with_a_typed_validation_error() {
        let id = NodeId::new("dup").unwrap();
        let duplicate = node(id.clone(), NodeKind::Text)
            .with_text("a")
            .with_frame(empty_frame());
        let duplicate_again = node(id, NodeKind::Text)
            .with_text("b")
            .with_frame(empty_frame());
        let root = section(
            NodeId::new("root").unwrap(),
            vec![duplicate, duplicate_again],
            empty_frame(),
        );
        let error = finish(blank_ir(root), LossLedger::new(), "broken.rpts")
            .expect_err("a duplicate node id fails validation");
        assert_eq!(error.code, "import.validation");
        assert_eq!(error.source_ref, "ir");
        assert!(error.to_string().contains("node.duplicate-id"), "{error}");
    }

    /// A valid document still finishes, and its typed diagnostics ride the
    /// project instead of the coverage ledger.
    #[test]
    fn valid_document_finishes_and_carries_diagnostics() {
        let root = section(
            NodeId::new("root").unwrap(),
            vec![
                node(NodeId::new("t1").unwrap(), NodeKind::Text)
                    .with_text("a")
                    .with_frame(empty_frame()),
            ],
            empty_frame(),
        );
        let mut ledger = LossLedger::new();
        ledger.diagnostic("decode.page-default", "Page", "no page; A4 used");
        let out = finish(blank_ir(root), ledger, "ok.rpts").expect("valid document");
        assert_eq!(out.diagnostics.len(), 1);
        assert_eq!(out.diagnostics[0].code, "decode.page-default");
        assert!(out.ir.losses.is_empty(), "{:?}", out.ir.losses);
    }
}
