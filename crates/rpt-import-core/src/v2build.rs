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

use crate::{ImportReport, ImportedProject, LossLedger};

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
/// keeps the legal placement without data (honest empty box at render time).
pub(crate) fn image(id: NodeId, source: Option<String>, frame: Frame) -> Node {
    let node = node(id, NodeKind::Image).with_frame(frame);
    match source {
        Some(source) => node.with_image(ImageSpec {
            source,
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
    pub(crate) fn declare(
        &mut self,
        id_hint: &str,
        kind: &str,
        description: Option<String>,
        query: Option<String>,
    ) {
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
            .map(|q| redact_secrets(&q))
            .filter(|q| !q.trim().is_empty());
        let description = description
            .map(|d| redact_secrets(&d))
            .filter(|d| !d.trim().is_empty());
        self.items.push(DataSource {
            id,
            kind: kind.to_string(),
            description,
            query,
        });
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

/// Removes connection-string secret fragments from inert documentation text.
/// The ledger/file rule (WP11) is absolute: no `Password=`/`Pwd=` fragment ever
/// reaches a serialized surface.
pub(crate) fn redact_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, segment) in text.split(';').enumerate() {
        if index > 0 {
            out.push(';');
        }
        let lower = segment.to_ascii_lowercase();
        let key = lower.trim_start();
        if key.starts_with("password=")
            || key.starts_with("pwd=")
            || key.starts_with("user password=")
        {
            let head = segment.split('=').next().unwrap_or("");
            out.push_str(head);
            out.push_str("=***");
        } else {
            out.push_str(segment);
        }
    }
    out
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

/// Validates the produced v2 document and finishes the import: a validation
/// failure keeps its honest decode row (the same contract as the legacy
/// producer), then the ledger rides `ir.losses`.
pub(crate) fn finish(
    mut ir: ProjectIr,
    mut ledger: LossLedger,
    source_name: &str,
) -> ImportedProject {
    if let Err(errors) = v2::validate_errors(&ir) {
        let first = errors
            .first()
            .map(|finding| finding.message.as_str())
            .unwrap_or("unknown");
        ledger.decode(
            "loss.decode.validation",
            "ir",
            format!("v2 validation: {} error(s); first: {first}", errors.len()),
        );
    }
    ir.losses = ledger.take();
    ImportedProject {
        ir,
        report: ImportReport {
            source: source_name.to_string(),
        },
    }
}

/// A finished import with no ledger entries yet (the importers push into the
/// ledger until the end).
pub(crate) fn project(
    meta: Meta,
    page_setup: PageSetup,
    fields: Vec<Field>,
    document: Node,
    totals: Vec<TotalDef>,
    data_sources: Vec<DataSource>,
    decisions: Vec<rpt_core::LossDecision>,
) -> ProjectIr {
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
        losses: Vec::new(),
        decisions,
    }
}
