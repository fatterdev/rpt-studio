//! Deterministic in-memory migration v0/v1 → v2 (rpts-v2 §10).
//!
//! The migration is lossless: every registry entry moves onto its node
//! (`bindings`→`data`, `repeats`→`repeat`, `conditions`→`condition`,
//! `visibilities`→`hideWhen`, `totals[].nodeIds`→`totalId`), embedded
//! `assets[]` become `image.source` paths plus an in-memory file map, and the
//! node payloads (`runs`, `table`, checkbox/barcode/crosstab/chart, styles)
//! copy 1:1. Nothing is fabricated: `dataSources`, `meta.version/author`,
//! `gridRef`, `behavior` and inert roles appear only when a source provides
//! them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use crate::v2::assets::migrated_asset_path;
use crate::v2::{
    BarcodeDef, BarcodeSymbology, ChartDef, ChartKind, ChartSeries, ConditionSpec, DataSource,
    Field, FieldFormat, FormatKind, GroupDef, ImageFit, ImageSpec, Meta, Node, NodeData, PageSetup,
    ProjectIr, RepeatSpec, SCHEMA_URL, SCHEMA_VERSION, TableCell, TableDef, TableRow, TotalDef,
    validate,
};
use crate::{Binding, Condition, FieldType, Repeat, SectionRole, Visibility};

/// The migration error type.
#[derive(Debug)]
pub enum MigrateError {
    /// The legacy document does not satisfy its own v0/v1 invariants.
    Legacy(crate::IrError),
    DuplicateBinding(String),
    DuplicateRepeat(String),
    DuplicateCondition(String),
    DuplicateVisibility(String),
    DuplicateTotalDisplay(String),
    InvalidAsset {
        id: String,
        message: String,
    },
    /// The migrated document fails a v2 invariant — a migration bug or a
    /// legacy file that is legal in v0/v1 but not representable in v2.
    InvalidV2(Vec<validate::Finding>),
}

/// The result of a successful migration: the v2 document, the external asset
/// bytes keyed by their new `image.source` path, and non-fatal warnings.
#[derive(Debug, Clone, PartialEq)]
pub struct Migrated {
    pub ir: ProjectIr,
    pub assets: BTreeMap<String, Vec<u8>>,
    pub warnings: Vec<validate::Finding>,
}

/// Migrates a validated v0/v1 document into the v2 model.
pub fn migrate(legacy: &crate::ProjectIr) -> Result<Migrated, MigrateError> {
    legacy.validate().map_err(MigrateError::Legacy)?;

    let mut bindings: HashMap<&str, &Binding> = HashMap::new();
    for binding in &legacy.bindings {
        if bindings.insert(binding.node_id.as_str(), binding).is_some() {
            return Err(MigrateError::DuplicateBinding(binding.node_id.to_string()));
        }
    }

    let mut repeats: HashMap<&str, &Repeat> = HashMap::new();
    for repeat in &legacy.repeats {
        if repeats.insert(repeat.node_id.as_str(), repeat).is_some() {
            return Err(MigrateError::DuplicateRepeat(repeat.node_id.to_string()));
        }
    }

    let mut conditions: HashMap<&str, &Condition> = HashMap::new();
    for condition in &legacy.conditions {
        if conditions
            .insert(condition.node_id.as_str(), condition)
            .is_some()
        {
            return Err(MigrateError::DuplicateCondition(
                condition.node_id.to_string(),
            ));
        }
    }

    let mut visibilities: HashMap<&str, &Visibility> = HashMap::new();
    for visibility in &legacy.visibilities {
        if visibilities
            .insert(visibility.node_id.as_str(), visibility)
            .is_some()
        {
            return Err(MigrateError::DuplicateVisibility(
                visibility.node_id.to_string(),
            ));
        }
    }

    let mut total_of: HashMap<&str, &str> = HashMap::new();
    for total in &legacy.totals {
        for node_id in &total.node_ids {
            if total_of.insert(node_id.as_str(), &total.id).is_some() {
                return Err(MigrateError::DuplicateTotalDisplay(node_id.to_string()));
            }
        }
    }

    let mut used_asset_paths = BTreeSet::new();
    let mut asset_paths: HashMap<&str, String> = HashMap::new();
    let mut asset_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for asset in &legacy.assets {
        let bytes = asset.decoded().ok_or_else(|| MigrateError::InvalidAsset {
            id: asset.id.clone(),
            message: "dataBase64 does not decode".to_string(),
        })?;
        if bytes.is_empty() {
            return Err(MigrateError::InvalidAsset {
                id: asset.id.clone(),
                message: "empty media payload".to_string(),
            });
        }
        let path = migrated_asset_path(&asset.id, &asset.media_type, &mut used_asset_paths);
        asset_paths.insert(asset.id.as_str(), path.clone());
        asset_files.insert(path, bytes);
    }

    let context = Context {
        bindings,
        repeats,
        conditions,
        visibilities,
        total_of,
        asset_paths,
    };

    let document = migrate_node(&legacy.document, &context)?;
    let ir = ProjectIr {
        schema: Some(SCHEMA_URL.to_string()),
        schema_version: SCHEMA_VERSION.to_string(),
        layout: legacy.layout,
        meta: Meta {
            name: legacy.meta.name.clone(),
            description: legacy.meta.description.clone(),
            version: None,
            author: None,
            importer: legacy.meta.importer.clone(),
        },
        page_setup: migrate_page_setup(&legacy.page_setup),
        data_sources: Vec::<DataSource>::new(),
        fields: legacy
            .fields
            .iter()
            .map(|field| Field {
                path: field.path.clone(),
                kind: migrate_field_type(field.kind),
                label: field.label.clone(),
                description: None,
                source_id: None,
                model_path: None,
                format: field.format.as_ref().map(|format| FieldFormat {
                    kind: match format.kind {
                        crate::FormatKind::Number => FormatKind::Number,
                        crate::FormatKind::Date => FormatKind::Date,
                        crate::FormatKind::Boolean => FormatKind::Boolean,
                    },
                    pattern: format.pattern.clone(),
                    suppress_if_zero: format.suppress_if_zero,
                    reverse_sign: format.reverse_sign,
                }),
                prompt: field.prompt.clone(),
                default: field.default.clone(),
                multi: field.multi,
            })
            .collect(),
        document,
        totals: legacy
            .totals
            .iter()
            .map(|total| TotalDef {
                id: total.id.clone(),
                kind: total.kind.clone(),
                field_path: total.field_path.clone(),
                scope: total.scope.clone(),
                reset_on: total.reset_on.clone(),
            })
            .collect(),
        variables: Vec::new(),
        losses: legacy.losses.clone(),
        decisions: legacy.decisions.clone(),
    };

    let report = ir.validate_report();
    if !report.errors.is_empty() {
        return Err(MigrateError::InvalidV2(report.errors));
    }

    Ok(Migrated {
        ir,
        assets: asset_files,
        warnings: report.warnings,
    })
}

struct Context<'a> {
    bindings: HashMap<&'a str, &'a Binding>,
    repeats: HashMap<&'a str, &'a Repeat>,
    conditions: HashMap<&'a str, &'a Condition>,
    visibilities: HashMap<&'a str, &'a Visibility>,
    total_of: HashMap<&'a str, &'a str>,
    asset_paths: HashMap<&'a str, String>,
}

fn migrate_node(node: &crate::Node, context: &Context<'_>) -> Result<Node, MigrateError> {
    let mut out = Node::new(node.id.as_str(), node.kind).map_err(MigrateError::Legacy)?;
    out.text = node.text.clone();
    out.runs = node.runs.clone();
    out.style_hints = node.style_hints.clone();
    out.frame = node.frame.clone();
    out.role = node.role.map(migrate_role);

    out.children = match &node.children {
        Some(children) => Some(
            children
                .iter()
                .map(|child| migrate_node(child, context))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        None => None,
    };
    out.table = match &node.table {
        Some(table) => Some(migrate_table(table, context)?),
        None => None,
    };

    if let Some(binding) = context.bindings.get(node.id.as_str()) {
        out.data = Some(NodeData {
            field_path: if binding.field_path.trim().is_empty() {
                None
            } else {
                Some(binding.field_path.clone())
            },
            expr: binding.expr.clone(),
        });
    }
    if let Some(total_id) = context.total_of.get(node.id.as_str()) {
        out.total_id = Some((*total_id).to_string());
    }
    if let Some(repeat) = context.repeats.get(node.id.as_str()) {
        out.repeat = Some(migrate_repeat(repeat, context)?);
    }
    if let Some(condition) = context.conditions.get(node.id.as_str()) {
        out.condition = Some(ConditionSpec {
            field_path: condition.field_path.clone(),
            operator: condition.operator.clone(),
            value: condition.value.clone(),
        });
    }
    if let Some(visibility) = context.visibilities.get(node.id.as_str()) {
        out.hide_when = Some(visibility.expr.clone());
    }
    if let Some(asset_id) = &node.asset_id {
        let path = context.asset_paths.get(asset_id.as_str()).ok_or_else(|| {
            MigrateError::InvalidAsset {
                id: asset_id.clone(),
                message: "image node references an asset that is not in assets[]".to_string(),
            }
        })?;
        out.image = Some(ImageSpec {
            source: Some(path.clone()),
            path: None,
            fit: Some(ImageFit::Contain),
        });
    }
    if let Some(checkbox) = &node.checkbox {
        out.checkbox = Some(checkbox.clone());
    }
    if let Some(barcode) = &node.barcode {
        out.barcode = Some(BarcodeDef {
            symbology: match barcode.symbology {
                crate::BarcodeSymbology::Code128 => BarcodeSymbology::Code128,
                crate::BarcodeSymbology::Code39 => BarcodeSymbology::Code39,
                crate::BarcodeSymbology::Ean13 => BarcodeSymbology::Ean13,
                crate::BarcodeSymbology::Qr => BarcodeSymbology::Qr,
            },
        });
    }
    if let Some(crosstab) = &node.crosstab {
        out.crosstab = Some(crosstab.clone());
    }
    if let Some(chart) = &node.chart {
        out.chart = Some(ChartDef {
            kind: match chart.kind {
                crate::ChartKind::Bar => ChartKind::Bar,
                crate::ChartKind::Line => ChartKind::Line,
                crate::ChartKind::Pie => ChartKind::Pie,
            },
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
        });
    }
    Ok(out)
}

fn migrate_role(role: SectionRole) -> crate::v2::Role {
    match role {
        SectionRole::PageHeader => crate::v2::Role::PageHeader,
        SectionRole::PageFooter => crate::v2::Role::PageFooter,
        SectionRole::ReportHeader => crate::v2::Role::ReportHeader,
        SectionRole::ReportFooter => crate::v2::Role::ReportFooter,
        SectionRole::GroupHeader => crate::v2::Role::GroupHeader,
        SectionRole::GroupFooter => crate::v2::Role::GroupFooter,
        SectionRole::Detail => crate::v2::Role::Detail,
    }
}

fn migrate_table(table: &crate::TableDef, context: &Context<'_>) -> Result<TableDef, MigrateError> {
    Ok(TableDef {
        columns: table.columns.clone(),
        rows: table
            .rows
            .iter()
            .map(|row| {
                Ok(TableRow {
                    cells: row
                        .cells
                        .iter()
                        .map(|cell| {
                            Ok(TableCell {
                                children: cell
                                    .children
                                    .iter()
                                    .map(|child| migrate_node(child, context))
                                    .collect::<Result<Vec<_>, MigrateError>>()?,
                                col_span: cell.col_span,
                                row_span: cell.row_span,
                                style_hints: cell.style_hints.clone(),
                            })
                        })
                        .collect::<Result<Vec<_>, MigrateError>>()?,
                })
            })
            .collect::<Result<Vec<_>, MigrateError>>()?,
    })
}

fn migrate_repeat(repeat: &Repeat, context: &Context<'_>) -> Result<RepeatSpec, MigrateError> {
    Ok(RepeatSpec {
        collection_path: repeat.collection_path.clone(),
        alias: repeat.alias.clone(),
        groups: repeat
            .groups
            .iter()
            .map(|group| {
                Ok(GroupDef {
                    id: group.id.clone(),
                    key_path: group.key_path.clone(),
                    // The legacy model has no period bucket; v1 files keep the
                    // plain field-value key.
                    period: group.period,
                    sort_dir: group.sort_dir.clone(),
                    repeat_header: group.repeat_header,
                    // The legacy model has no group pagination options; a
                    // migrated document keeps the paginator defaults.
                    keep_together: None,
                    visible_groups_per_page: None,
                    start_new_page: None,
                    union: None,
                    min_height_to_start_new_page: None,
                    reset_page_number: None,
                    header: match &group.header {
                        Some(band) => Some(migrate_node(band, context)?),
                        None => None,
                    },
                    footer: match &group.footer {
                        Some(band) => Some(migrate_node(band, context)?),
                        None => None,
                    },
                })
            })
            .collect::<Result<Vec<_>, MigrateError>>()?,
        filter: repeat.filter.clone(),
    })
}

fn migrate_page_setup(page: &crate::PageSetup) -> PageSetup {
    PageSetup {
        size: page.size.clone(),
        margins: page.margins.clone(),
        columns: page.columns,
        grid: None,
        running_header: page.running_header.clone(),
        running_footer: page.running_footer.clone(),
        show_page_numbers: page.show_page_numbers,
    }
}

fn migrate_field_type(kind: FieldType) -> crate::v2::FieldType {
    match kind {
        FieldType::String => crate::v2::FieldType::String,
        FieldType::Number => crate::v2::FieldType::Number,
        FieldType::Date => crate::v2::FieldType::Date,
        FieldType::Boolean => crate::v2::FieldType::Boolean,
    }
}

impl fmt::Display for MigrateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MigrateError::Legacy(issue) => write!(f, "legacy document is invalid: {issue}"),
            MigrateError::DuplicateBinding(node) => {
                write!(f, "node {node:?} has more than one binding")
            }
            MigrateError::DuplicateRepeat(node) => {
                write!(f, "node {node:?} has more than one repeat entry")
            }
            MigrateError::DuplicateCondition(node) => {
                write!(f, "node {node:?} has more than one condition")
            }
            MigrateError::DuplicateVisibility(node) => {
                write!(f, "node {node:?} has more than one visibility entry")
            }
            MigrateError::DuplicateTotalDisplay(node) => {
                write!(f, "node {node:?} displays more than one total")
            }
            MigrateError::InvalidAsset { id, message } => {
                write!(f, "asset {id:?} cannot migrate: {message}")
            }
            MigrateError::InvalidV2(errors) => {
                write!(
                    f,
                    "the migrated document fails v2 validation ({} error(s)); first: {}",
                    errors.len(),
                    errors
                        .first()
                        .map(|finding| finding.message.as_str())
                        .unwrap_or("unknown")
                )
            }
        }
    }
}

impl std::error::Error for MigrateError {}

impl From<crate::IrError> for MigrateError {
    fn from(issue: crate::IrError) -> Self {
        Self::Legacy(issue)
    }
}
