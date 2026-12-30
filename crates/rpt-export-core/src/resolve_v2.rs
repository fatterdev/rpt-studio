//! v2 document resolver (D015 / WP19).
//!
//! The v2 model inlines the v1 registries on the node. This module builds the
//! engine dictionaries the exporters emit calls for — `data` (rs-expr), inline
//! `runs[]` (rs-run), `hideWhen` (rs-visibility), `repeat.filter` (rs-filter),
//! `totalId` (rs-total), `fields[].format` (rs-format), `barcode` (rs-barcode),
//! `crosstab` (rs-crosstab) and `chart` (rs-chart) — then resolves the document
//! tree into the same [`ResolvedNode`] shape the v1 resolver produces.
//!
//! Nothing here reads a v1 registry: `rpt_core::v2::ProjectIr` has no
//! `bindings`/`repeats`/`conditions`/`visibilities`/`totals[].nodeIds` fields.
//! `gridRef`, `behavior`, inert roles, `label` and `notes` are authoring
//! metadata with no export semantics and are never read.

use std::collections::HashMap;

use rpt_core::v2 as core2;
use rpt_core::{
    BarcodeSymbology, ChartDef, ChartKind, ChartSeries, Condition, CrosstabDef, Expr, FieldFormat,
    FormatKind, Frame, NodeKind, SectionRole, TotalKind, Visibility,
};

use crate::resolve::{
    ResolvedGroup, ResolvedNode, ResolvedTable, ResolvedTableCell, ResolvedTableRow,
};

/// The engine dictionaries of a v2 document, keyed by node id (totals by the
/// display node id). Built once per export; the resolver and the generated
/// model dictionaries read the same maps.
#[derive(Debug, Clone, Default)]
pub struct EngineMaps {
    /// `node.data` for the value-bearing leaves (`field`, `checkbox`, `barcode`).
    pub data: HashMap<String, core2::NodeData>,
    /// `node.repeat` (collection/alias/groups/filter).
    pub repeats: HashMap<String, core2::RepeatSpec>,
    /// `node.condition` of conditional containers.
    pub conditions: HashMap<String, core2::ConditionSpec>,
    /// `node.hideWhen`: `Some(Some(script))` lowered, `Some(None)` unresolved.
    pub visibilities: HashMap<String, Option<Expr>>,
    /// Display node id → the `totals[].id` it renders (`node.totalId`).
    pub totals: HashMap<String, String>,
    /// Display format of a path-bound field node (`fields[].format` lookup).
    pub formats: HashMap<String, FieldFormat>,
    /// Bound barcode nodes: the closed symbology (the value rides `data`).
    pub barcodes: HashMap<String, core2::BarcodeSymbology>,
    /// Crosstab definitions (the def paths are the data source).
    pub crosstabs: HashMap<String, CrosstabDef>,
    /// Chart definitions (the def paths are the data source).
    pub charts: HashMap<String, ChartDef>,
    /// Gauge definitions (D018 / CE3).
    pub gauges: HashMap<String, core2::GaugeDef>,
    /// Sparkline definitions (D018 / CE3).
    pub sparklines: HashMap<String, core2::SparklineDef>,
    /// Map definitions (D018 / CE3).
    pub maps: HashMap<String, core2::MapDef>,
}

/// Collects every engine dictionary of a v2 document in one walk over the
/// document tree, table cell subtrees and group bands.
pub fn engine_maps(ir: &core2::ProjectIr) -> EngineMaps {
    let mut maps = EngineMaps::default();
    ir.document.for_each_node(&mut |node| {
        let id = node.id.to_string();
        if let Some(data) = &node.data {
            maps.data.insert(id.clone(), data.clone());
            if let (Some(path), None) = (&data.field_path, &data.expr)
                && !path.is_empty()
                && let Some(format) = format_for(&ir.fields, path)
            {
                maps.formats.insert(id.clone(), format);
            }
        }
        if let Some(total_id) = &node.total_id {
            maps.totals.insert(id.clone(), total_id.clone());
        }
        if let Some(repeat) = &node.repeat {
            maps.repeats.insert(id.clone(), repeat.clone());
        }
        if let Some(condition) = &node.condition {
            maps.conditions.insert(id.clone(), condition.clone());
        }
        if let Some(guard) = &node.hide_when {
            maps.visibilities.insert(id.clone(), guard.clone());
        }
        if node.kind == NodeKind::Barcode && node.data.is_some() {
            // An unbound barcode emits no engine call (comment): the
            // dictionary exists only for nodes the template actually calls.
            // The symbology defaults defensively for lenient programmatic
            // input; validation guarantees the def on real documents.
            maps.barcodes.insert(
                id.clone(),
                node.barcode
                    .as_ref()
                    .map(|barcode| barcode.symbology.clone())
                    .unwrap_or(core2::BarcodeSymbology::Code128),
            );
        }
        if let Some(crosstab) = &node.crosstab {
            maps.crosstabs.insert(id.clone(), crosstab.clone());
        }
        if let Some(chart) = &node.chart {
            maps.charts.insert(id.clone(), export_chart(chart));
        }
        if let Some(gauge) = &node.gauge {
            maps.gauges.insert(id.clone(), gauge.clone());
        }
        if let Some(sparkline) = &node.sparkline {
            maps.sparklines.insert(id.clone(), sparkline.clone());
        }
        if let Some(map) = &node.map {
            maps.maps.insert(id.clone(), map.clone());
        }
    });
    maps
}

/// Resolves the document tree of a v2 document into the exporter node shape.
pub fn resolve_document(ir: &core2::ProjectIr, maps: &EngineMaps) -> ResolvedNode {
    walk(&ir.document, maps)
}

fn walk(node: &core2::Node, maps: &EngineMaps) -> ResolvedNode {
    let id = node.id.to_string();
    let frame: Option<Frame> = node.frame.clone();
    let role = node.role.as_ref().and_then(export_role);
    let visibility = maps.visibilities.get(&id).map(|expr| Visibility {
        node_id: node.id.clone(),
        expr: expr.clone(),
    });
    let children = || {
        node.children
            .iter()
            .flatten()
            .map(|child| walk(child, maps))
            .collect::<Vec<_>>()
    };
    match node.kind {
        NodeKind::Section => ResolvedNode::Section {
            id,
            style_hints: node.style_hints.clone(),
            children: children(),
            frame,
            role,
            visibility,
            style_when: node.style_when.clone(),
        },
        NodeKind::Text => ResolvedNode::Text {
            id,
            text: node.text.clone().unwrap_or_default(),
            runs: node.runs.clone(),
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
            style_when: node.style_when.clone(),
        },
        NodeKind::Image => ResolvedNode::Image {
            // The image key is the node id: `document::v2_image_sources` keys
            // the resolved `src` value the same way.
            asset_id: node.image.as_ref().and_then(|image| {
                if image.path.is_some() {
                    None
                } else {
                    Some(id.clone())
                }
            }),
            data_path: node.image.as_ref().and_then(|image| image.path.clone()),
            id,
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
            style_when: node.style_when.clone(),
        },
        NodeKind::Table => {
            let table = node.table.as_ref().map(|table| ResolvedTable {
                columns: table.columns.clone(),
                rows: table
                    .rows
                    .iter()
                    .map(|row| ResolvedTableRow {
                        cells: row
                            .cells
                            .iter()
                            .map(|cell| ResolvedTableCell {
                                children: cell
                                    .children
                                    .iter()
                                    .map(|child| walk(child, maps))
                                    .collect(),
                                col_span: cell.col_span,
                                row_span: cell.row_span,
                                style_hints: cell.style_hints.clone(),
                            })
                            .collect(),
                    })
                    .collect(),
            });
            ResolvedNode::Table {
                id,
                table: table.unwrap_or(ResolvedTable {
                    columns: Vec::new(),
                    rows: Vec::new(),
                }),
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
                style_when: node.style_when.clone(),
            }
        }
        NodeKind::Field => {
            let (path, expr) = data_parts(maps.data.get(&id));
            ResolvedNode::Field {
                format: maps.formats.get(&id).cloned(),
                id,
                path,
                expr,
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
                style_when: node.style_when.clone(),
            }
        }
        NodeKind::Checkbox => {
            let (path, expr) = data_parts(maps.data.get(&id));
            ResolvedNode::Checkbox {
                id,
                path,
                expr,
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
                style_when: node.style_when.clone(),
            }
        }
        NodeKind::Barcode => {
            let (path, expr) = data_parts(maps.data.get(&id));
            ResolvedNode::Barcode {
                symbology: maps
                    .barcodes
                    .get(&id)
                    .map(export_symbology)
                    .unwrap_or(BarcodeSymbology::Code128),
                id,
                path,
                expr,
                style_hints: node.style_hints.clone(),
                frame,
                role,
                visibility,
                style_when: node.style_when.clone(),
            }
        }
        NodeKind::Crosstab => ResolvedNode::Crosstab {
            def: maps.crosstabs.get(&id).cloned().unwrap_or(CrosstabDef {
                row_key_path: String::new(),
                col_key_path: String::new(),
                measure_path: String::new(),
                agg: TotalKind::Count,
                totals: None,
                grid: false,
                suppress_empty_rows: false,
                suppress_empty_columns: false,
                row_keys: Vec::new(),
                col_keys: Vec::new(),
            }),
            id,
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
            style_when: node.style_when.clone(),
        },
        NodeKind::Chart => ResolvedNode::Chart {
            def: maps.charts.get(&id).cloned().unwrap_or(ChartDef {
                kind: ChartKind::Bar,
                category_path: String::new(),
                series: Vec::new(),
                empty: false,
            }),
            id,
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
            style_when: node.style_when.clone(),
        },
        NodeKind::Gauge => ResolvedNode::Gauge {
            def: maps.gauges.get(&id).cloned().unwrap_or(core2::GaugeDef {
                kind: core2::GaugeKind::Arc,
                value_path: String::new(),
                min: 0.0,
                max: 100.0,
                bands: Vec::new(),
                label: None,
            }),
            id,
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
            style_when: node.style_when.clone(),
        },
        NodeKind::Sparkline => ResolvedNode::Sparkline {
            def: maps
                .sparklines
                .get(&id)
                .cloned()
                .unwrap_or(core2::SparklineDef {
                    kind: core2::SparklineKind::Line,
                    category_path: String::new(),
                    value_path: String::new(),
                    agg: TotalKind::Sum,
                    markers: None,
                }),
            id,
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
            style_when: node.style_when.clone(),
        },
        NodeKind::Map => ResolvedNode::Map {
            def: maps.maps.get(&id).cloned().unwrap_or(core2::MapDef {
                regions_path: String::new(),
                name_path: String::new(),
                value_path: String::new(),
                geometry_path: String::new(),
                palette: Vec::new(),
                legend: None,
            }),
            id,
            style_hints: node.style_hints.clone(),
            frame,
            role,
            visibility,
            style_when: node.style_when.clone(),
        },
        NodeKind::Repeat => {
            let spec = maps.repeats.get(&id);
            let collection_path = spec
                .map(|repeat| repeat.collection_path.clone())
                .unwrap_or_default();
            let alias = spec.map(|repeat| repeat.alias.clone()).unwrap_or_default();
            let groups = spec
                .map(|repeat| {
                    repeat
                        .groups
                        .iter()
                        .map(|group| ResolvedGroup {
                            id: group.id.clone(),
                            key_path: group.key_path.clone(),
                            period: group.period,
                            sort_dir: group.sort_dir.clone(),
                            repeat_header: group.repeat_header,
                            keep_together: group.keep_together.unwrap_or(false),
                            visible_groups_per_page: group
                                .visible_groups_per_page
                                .filter(|cap| *cap > 0),
                            start_new_page: group.start_new_page.unwrap_or(false),
                            union: group.union.unwrap_or(core2::GroupUnion::None),
                            min_height_to_start_new_page: group
                                .min_height_to_start_new_page
                                .as_ref()
                                .map(|mm| mm.as_f64())
                                .unwrap_or(0.0),
                            reset_page_number: group.reset_page_number.unwrap_or(false),
                            header: group.header.as_ref().map(|band| walk(band, maps)),
                            footer: group.footer.as_ref().map(|band| walk(band, maps)),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let filter = spec
                .and_then(|repeat| repeat.filter.as_ref())
                .map(|expr| expr.source.clone());
            ResolvedNode::Repeat {
                id,
                collection_path,
                alias,
                groups,
                filter,
                style_hints: node.style_hints.clone(),
                children: children(),
                frame,
                role,
                visibility,
                style_when: node.style_when.clone(),
            }
        }
        NodeKind::Conditional => ResolvedNode::Conditional {
            condition: maps.conditions.get(&id).map(|condition| Condition {
                node_id: node.id.clone(),
                field_path: condition.field_path.clone(),
                operator: condition.operator.clone(),
                value: condition.value.clone(),
            }),
            id,
            style_hints: node.style_hints.clone(),
            children: children(),
            frame,
            role,
            visibility,
            style_when: node.style_when.clone(),
        },
    }
}

/// `data.fieldPath` xor `data.expr` (rpts-v2 invariant 4). An empty path is
/// unbound, exactly like an empty v1 `fieldPath`.
fn data_parts(data: Option<&core2::NodeData>) -> (Option<String>, Option<String>) {
    match data {
        Some(data) => {
            if let Some(expr) = &data.expr {
                return (None, Some(expr.source.clone()));
            }
            let path = data
                .field_path
                .as_ref()
                .filter(|path| !path.is_empty())
                .cloned();
            (path, None)
        }
        None => (None, None),
    }
}

/// The declared display format of a path: exact `fields[].path`, then exact
/// `fields[].modelPath`, then the same two checks after stripping the first
/// path segment (loop alias / table qualifier). Exact matches stop even when
/// they declare no format; exporters are case-sensitive (no case folding).
fn format_for(fields: &[core2::Field], path: &str) -> Option<FieldFormat> {
    if let Some(field) = fields.iter().find(|field| field.path == path) {
        return export_format(field.format.as_ref()?);
    }
    if let Some(field) = fields
        .iter()
        .find(|field| field.model_path.as_deref() == Some(path))
    {
        return export_format(field.format.as_ref()?);
    }
    let (_, rest) = path.split_once('.')?;
    if let Some(field) = fields.iter().find(|field| field.path == rest) {
        return export_format(field.format.as_ref()?);
    }
    let field = fields
        .iter()
        .find(|field| field.model_path.as_deref() == Some(rest))?;
    export_format(field.format.as_ref()?)
}

fn export_format(format: &core2::FieldFormat) -> Option<FieldFormat> {
    let kind = match format.kind {
        core2::FormatKind::Number => FormatKind::Number,
        core2::FormatKind::Date => FormatKind::Date,
        core2::FormatKind::Boolean => FormatKind::Boolean,
        // Additive enum: an unknown format class keeps the raw value (explicit
        // degradation; validate reports it as a warning).
        core2::FormatKind::Other(_) => return None,
    };
    Some(FieldFormat {
        kind,
        pattern: format.pattern.clone(),
        suppress_if_zero: format.suppress_if_zero,
        reverse_sign: format.reverse_sign,
    })
}

fn export_symbology(symbology: &core2::BarcodeSymbology) -> BarcodeSymbology {
    match symbology {
        core2::BarcodeSymbology::Code128 => BarcodeSymbology::Code128,
        core2::BarcodeSymbology::Code39 => BarcodeSymbology::Code39,
        core2::BarcodeSymbology::Ean13 => BarcodeSymbology::Ean13,
        core2::BarcodeSymbology::Qr => BarcodeSymbology::Qr,
        // Unknown additive value: the exporters never encode; the host engine
        // reads the node's own def. Keep the general-purpose default.
        core2::BarcodeSymbology::Other(_) => BarcodeSymbology::Code128,
    }
}

fn export_chart(chart: &core2::ChartDef) -> ChartDef {
    ChartDef {
        kind: match chart.kind {
            core2::ChartKind::Bar => ChartKind::Bar,
            core2::ChartKind::Line => ChartKind::Line,
            core2::ChartKind::Pie => ChartKind::Pie,
            // Unknown additive kind: the host engine degrades; the export
            // shape keeps the closed default.
            core2::ChartKind::Other(_) => ChartKind::Bar,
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
    }
}

/// Only the two page stamps have export semantics. Every inert role
/// (`reportHeader`, `groupHeader`, `detail`, …) maps to `None`, so the
/// positioned walker treats the section as body content and emits nothing
/// role-specific (rpts-v2 §6).
fn export_role(role: &core2::Role) -> Option<SectionRole> {
    match role {
        core2::Role::PageHeader => Some(SectionRole::PageHeader),
        core2::Role::PageFooter => Some(SectionRole::PageFooter),
        core2::Role::ReportHeader
        | core2::Role::ReportFooter
        | core2::Role::GroupHeader
        | core2::Role::GroupFooter
        | core2::Role::Detail
        | core2::Role::Other(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::format_for;
    use rpt_core::v2::{Field, FieldFormat, FieldType, FormatKind};

    fn field(path: &str, model_path: Option<&str>, pattern: Option<&str>) -> Field {
        Field {
            path: path.to_string(),
            kind: FieldType::Number,
            label: None,
            description: None,
            source_id: model_path.map(|_| "Source".to_string()),
            model_path: model_path.map(str::to_string),
            format: pattern.map(|pattern| FieldFormat::new(FormatKind::Number, pattern)),
            prompt: None,
            default: None,
            multi: None,
        }
    }

    #[test]
    fn format_lookup_exact_path_then_model_path_then_stripped() {
        let fields = vec![field("qty", None, Some("0.00"))];
        assert_eq!(
            format_for(&fields, "qty").map(|f| f.pattern),
            Some("0.00".to_string())
        );
        assert_eq!(
            format_for(&fields, "orders.qty").map(|f| f.pattern),
            Some("0.00".to_string()),
            "first segment is stripped when no exact match exists"
        );

        let canonical = vec![field(
            "command.Amount",
            Some("Command.Amount"),
            Some("#,##0.00"),
        )];
        assert_eq!(
            format_for(&canonical, "Command.Amount").map(|f| f.pattern),
            Some("#,##0.00".to_string()),
            "exact modelPath matches the canonical root binding"
        );
        assert_eq!(
            format_for(&canonical, "row.Command.Amount").map(|f| f.pattern),
            Some("#,##0.00".to_string()),
            "stripped path matches the exact modelPath too"
        );
        assert!(
            format_for(&canonical, "command.amount").is_none(),
            "case-sensitive"
        );
    }

    #[test]
    fn format_lookup_exact_matches_without_format_stop_fallthrough() {
        let fields = vec![
            field("orders.qty", None, None),
            field("qty", None, Some("0.00")),
        ];
        assert!(format_for(&fields, "orders.qty").is_none());
        let fields = vec![
            field("qty", None, None),
            field("other", Some("orders.qty"), Some("0.0")),
        ];
        assert_eq!(
            format_for(&fields, "orders.qty").map(|f| f.pattern),
            Some("0.0".to_string()),
            "exact modelPath matches before the stripped fallback"
        );
        let fields = vec![
            field("qty", None, Some("0.00")),
            field("other", Some("orders.qty"), None),
        ];
        assert!(
            format_for(&fields, "orders.qty").is_none(),
            "exact modelPath without format stops before the stripped fallback"
        );
        let fields = vec![
            field("orders.qty", None, None),
            field("other", Some("orders.qty"), Some("0.0")),
        ];
        assert!(
            format_for(&fields, "orders.qty").is_none(),
            "exact field.path without format wins and stops before modelPath"
        );
    }
}
