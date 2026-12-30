//! Structured validation for the v2 model (rpts-v2 §11–§13).
//!
//! `validate_report` returns **all** hard errors and degradation warnings,
//! each with a stable code, a JSON path, the node id when one exists, the
//! expected/actual values where useful, and a fix hint. `validate` is the
//! convenience form that fails on hard errors only — additive enum values are
//! warnings, never silent and never fatal (rpts-v2 §3).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::v2::assets::{ImageSource, parse_image_source};
use crate::v2::grid::{
    cell_padding_um, expected_grid_frame_um, node_content_width_um, page_content_height_um,
    page_content_width_um, um_text,
};
use crate::v2::types::{check_field_format, is_model_name, is_name_id, is_table_leaf_kind};
use crate::v2::{
    Behavior, ChartDef, ConditionSpec, DataModel, ImageSpec, MODEL_MAX_DEPTH, MODEL_VERSION,
    ModelKind, ModelNode, Node, NodeData, Overflow, ProjectIr, RepeatSpec, TableDef,
};
use crate::{
    ConditionOperator, Expr, Layout, Mm, MmSigned, NodeKind, NodeStyle, PageSize, SortDir,
    TotalKind, TotalScope, loss_occurrence_id, units,
};

/// The severity of a [`Finding`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// One validation finding (rpts-v2 §13: actionable, structured).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub severity: Severity,
    /// Stable machine code (`node.duplicate-id`, `grid.coherence`, …).
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// The complete validation result: hard errors and degradation warnings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationReport {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Finding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Finding>,
}

impl ValidationReport {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

fn finding(
    severity: Severity,
    code: &'static str,
    path: impl Into<String>,
    node_id: Option<&str>,
    message: impl Into<String>,
) -> Finding {
    Finding {
        severity,
        code: code.to_string(),
        message: message.into(),
        path: Some(path.into()),
        node_id: node_id.map(str::to_string),
        expected: None,
        actual: None,
        hint: None,
    }
}

fn error(
    report: &mut ValidationReport,
    code: &'static str,
    path: impl Into<String>,
    node_id: Option<&str>,
    message: impl Into<String>,
) {
    report
        .errors
        .push(finding(Severity::Error, code, path, node_id, message));
}

/// The optional structured detail of an error finding: what was expected, what
/// was found, and how to fix it.
struct Detail {
    expected: String,
    actual: String,
    hint: String,
}

impl Detail {
    fn new(
        expected: impl Into<String>,
        actual: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            expected: expected.into(),
            actual: actual.into(),
            hint: hint.into(),
        }
    }
}

fn error_detail(
    report: &mut ValidationReport,
    code: &'static str,
    path: impl Into<String>,
    node_id: Option<&str>,
    message: impl Into<String>,
    detail: Detail,
) {
    let mut entry = finding(Severity::Error, code, path, node_id, message);
    entry.expected = Some(detail.expected);
    entry.actual = Some(detail.actual);
    entry.hint = Some(detail.hint);
    report.errors.push(entry);
}

fn warning(
    report: &mut ValidationReport,
    code: &'static str,
    path: impl Into<String>,
    node_id: Option<&str>,
    message: impl Into<String>,
) {
    report
        .warnings
        .push(finding(Severity::Warning, code, path, node_id, message));
}

struct Validator {
    report: ValidationReport,
    total_ids: HashSet<String>,
    data_source_ids: HashSet<String>,
    node_ids: HashSet<String>,
    /// The document layout: the PR3 style tokens are positioned-only.
    layout: Layout,
    /// Lowercase path -> the first casing seen. The same exact path may be
    /// referenced by multiple nodes (one file, many placements); a different
    /// casing of an existing path is ambiguous on case-insensitive filesystems.
    image_paths: HashMap<String, String>,
}

impl Validator {
    fn new() -> Self {
        Self {
            report: ValidationReport::default(),
            total_ids: HashSet::new(),
            data_source_ids: HashSet::new(),
            node_ids: HashSet::new(),
            layout: Layout::Flow,
            image_paths: HashMap::new(),
        }
    }

    fn run(mut self, ir: &ProjectIr) -> ValidationReport {
        self.layout = ir.layout;
        if ir.schema_version != crate::v2::SCHEMA_VERSION {
            error(
                &mut self.report,
                "schema.version",
                "/schemaVersion",
                None,
                format!(
                    "schemaVersion {:?} is not the v2 model version {:?}",
                    ir.schema_version,
                    crate::v2::SCHEMA_VERSION
                ),
            );
        }
        self.check_page_setup(ir);
        self.check_data_sources(ir);
        self.check_fields(ir);
        self.check_totals(ir);
        self.check_variables(ir);
        self.check_losses(ir);

        let root_width = Some(page_content_width_um(&ir.page_setup));
        self.walk_node(ir, &ir.document, "/document", root_width, false);
        self.report
    }

    fn check_page_setup(&mut self, ir: &ProjectIr) {
        let page = &ir.page_setup;
        let m = &page.margins;
        self.check_mm(&m.top, "/pageSetup/margins/top", None);
        self.check_mm(&m.right, "/pageSetup/margins/right", None);
        self.check_mm(&m.bottom, "/pageSetup/margins/bottom", None);
        self.check_mm(&m.left, "/pageSetup/margins/left", None);
        if let PageSize::Custom(size) = &page.size {
            self.check_mm(&size.width, "/pageSetup/size/width", None);
            self.check_mm(&size.height, "/pageSetup/size/height", None);
        }
        if let Some(columns) = page.columns {
            if ir.layout != Layout::Positioned {
                error(
                    &mut self.report,
                    "page.columns-outside-positioned",
                    "/pageSetup/columns",
                    None,
                    "pageSetup.columns is positioned-only",
                );
            }
            if columns == 0 {
                error_detail(
                    &mut self.report,
                    "page.columns",
                    "/pageSetup/columns",
                    None,
                    "pageSetup.columns must be at least 1",
                    Detail::new(">= 1", "0", "set the paginator column count"),
                );
            }
        }
        if let Some(grid) = &page.grid {
            if ir.layout != Layout::Positioned {
                error(
                    &mut self.report,
                    "page.grid-outside-positioned",
                    "/pageSetup/grid",
                    None,
                    "pageSetup.grid is positioned-only",
                );
            }
            if grid.columns == 0 {
                error_detail(
                    &mut self.report,
                    "page.grid-columns",
                    "/pageSetup/grid/columns",
                    None,
                    "pageSetup.grid.columns must be at least 1",
                    Detail::new(
                        ">= 1",
                        "0",
                        "choose the grid column count (12 is recommended)",
                    ),
                );
            }
        }
        let width = page_content_width_um(page);
        let height = page_content_height_um(page);
        if width < 0 {
            error_detail(
                &mut self.report,
                "page.content-width",
                "/pageSetup/margins",
                None,
                "the horizontal margins exceed the page width",
                Detail::new(
                    "page width - left - right >= 0",
                    um_text(width),
                    "reduce the left/right margins or use a wider page",
                ),
            );
        }
        if height < 0 {
            error_detail(
                &mut self.report,
                "page.content-height",
                "/pageSetup/margins",
                None,
                "the vertical margins exceed the page height",
                Detail::new(
                    "page height - top - bottom >= 0",
                    um_text(height),
                    "reduce the top/bottom margins or use a taller page",
                ),
            );
        }
    }

    fn check_data_sources(&mut self, ir: &ProjectIr) {
        for (index, source) in ir.data_sources.iter().enumerate() {
            let path = format!("/dataSources/{index}");
            if !is_name_id(&source.id) {
                error_detail(
                    &mut self.report,
                    "dataSource.id",
                    format!("{path}/id"),
                    None,
                    "data source id must match ^[A-Za-z0-9_-]+$",
                    Detail::new("^[A-Za-z0-9_-]+$", source.id.clone(), "use a kebab-case id"),
                );
            } else if !self.data_source_ids.insert(source.id.clone()) {
                error(
                    &mut self.report,
                    "dataSource.duplicate-id",
                    format!("{path}/id"),
                    None,
                    format!("duplicate data source id {:?}", source.id),
                );
            }
            if source.kind.trim().is_empty() {
                error(
                    &mut self.report,
                    "dataSource.kind",
                    format!("{path}/kind"),
                    None,
                    "data source kind must not be empty",
                );
            }
            if let Some(model_ref) = &source.model_ref {
                if !is_name_id(model_ref) {
                    error_detail(
                        &mut self.report,
                        "model.refInvalid",
                        format!("{path}/modelRef"),
                        None,
                        "modelRef must be a model id matching ^[A-Za-z0-9_-]+$",
                        Detail::new(
                            "^[A-Za-z0-9_-]+$",
                            model_ref.clone(),
                            "use the model id (the <id>.model.json file stem under the project model_dir)",
                        ),
                    );
                }
                if source.model.is_some() {
                    error(
                        &mut self.report,
                        "model.refInlineConflict",
                        format!("{path}/modelRef"),
                        None,
                        "a data source carries either an inline model or a project modelRef, never both",
                    );
                }
            }
            if let Some(model) = &source.model {
                self.check_model(model, &format!("{path}/model"));
            }
        }
    }

    /// Validates one `dataSources[].model` (D019, rpts-v2 §9.1): contract
    /// version, node shape and the closed name grammar, top-down.
    fn check_model(&mut self, model: &DataModel, path: &str) {
        if model.version != MODEL_VERSION {
            error_detail(
                &mut self.report,
                "model.version",
                format!("{path}/version"),
                None,
                "the model contract version is not the one this reader supports",
                Detail::new(
                    MODEL_VERSION.to_string(),
                    model.version.to_string(),
                    "write the supported model version (this reader speaks version 1)",
                ),
            );
        }
        self.check_model_node(&model.root, &format!("{path}/root"), 1);
    }

    fn check_model_node(&mut self, node: &ModelNode, path: &str, depth: usize) {
        if depth > MODEL_MAX_DEPTH {
            error_detail(
                &mut self.report,
                "model.depth",
                path,
                None,
                "the model nests deeper than the supported depth",
                Detail::new(
                    format!("<= {MODEL_MAX_DEPTH} levels (root = 1)"),
                    depth.to_string(),
                    "flatten the model or split it into separate sources",
                ),
            );
            return;
        }
        if !is_model_name(&node.name) {
            error_detail(
                &mut self.report,
                "model.name",
                format!("{path}/name"),
                None,
                "model node names must be valid segments",
                Detail::new(
                    "^[A-Za-z_@][A-Za-z0-9_@-]*$ (or #text)",
                    node.name.clone(),
                    "use a name without dots; @name and #text are the XML segments",
                ),
            );
        }
        if let Some(source_path) = &node.source_path
            && source_path.trim().is_empty()
        {
            error(
                &mut self.report,
                "model.source-path",
                format!("{path}/sourcePath"),
                None,
                "sourcePath must not be empty when present",
            );
        }
        if node.nullable == Some(true) && !node.kind.is_leaf() {
            error(
                &mut self.report,
                "model.nullable-container",
                format!("{path}/nullable"),
                None,
                "nullable describes a leaf value; object/array nodes carry no nullable flag",
            );
        }
        match node.kind {
            ModelKind::Object => {
                if node.item.is_some() {
                    error(
                        &mut self.report,
                        "model.object-item",
                        format!("{path}/item"),
                        None,
                        "an object node carries children, never an item",
                    );
                }
                match &node.children {
                    None => error(
                        &mut self.report,
                        "model.object-children",
                        path,
                        None,
                        "an object node requires non-empty children",
                    ),
                    Some(children) if children.is_empty() => error(
                        &mut self.report,
                        "model.object-children",
                        format!("{path}/children"),
                        None,
                        "an object node requires non-empty children",
                    ),
                    Some(children) => {
                        let mut names = HashSet::new();
                        for (index, child) in children.iter().enumerate() {
                            if !names.insert(child.name.as_str()) {
                                error(
                                    &mut self.report,
                                    "model.duplicate-sibling",
                                    format!("{path}/children/{index}/name"),
                                    None,
                                    format!("duplicate sibling name {:?}", child.name),
                                );
                            }
                            self.check_model_node(
                                child,
                                &format!("{path}/children/{index}"),
                                depth + 1,
                            );
                        }
                    }
                }
            }
            ModelKind::Array => {
                if node.children.is_some() {
                    error(
                        &mut self.report,
                        "model.array-children",
                        format!("{path}/children"),
                        None,
                        "an array node carries its item, never children",
                    );
                }
                match &node.item {
                    None => error(
                        &mut self.report,
                        "model.array-item",
                        path,
                        None,
                        "an array node requires its item shape",
                    ),
                    Some(item) => {
                        self.check_model_node(item, &format!("{path}/item"), depth + 1);
                    }
                }
            }
            _ => {
                if node.children.is_some() {
                    error(
                        &mut self.report,
                        "model.leaf-children",
                        format!("{path}/children"),
                        None,
                        "a leaf node carries no children",
                    );
                }
                if node.item.is_some() {
                    error(
                        &mut self.report,
                        "model.leaf-item",
                        format!("{path}/item"),
                        None,
                        "a leaf node carries no item",
                    );
                }
            }
        }
    }

    fn check_fields(&mut self, ir: &ProjectIr) {
        let mut paths = HashSet::new();
        for (index, field) in ir.fields.iter().enumerate() {
            let path = format!("/fields/{index}");
            if field.path.trim().is_empty() {
                error(
                    &mut self.report,
                    "field.path",
                    format!("{path}/path"),
                    None,
                    "field path must not be empty",
                );
            } else if !paths.insert(field.path.clone()) {
                error(
                    &mut self.report,
                    "field.duplicate-path",
                    format!("{path}/path"),
                    None,
                    format!("duplicate field path {:?}", field.path),
                );
            }
            if !field.kind.is_known() {
                warning(
                    &mut self.report,
                    "field.unknown-type",
                    format!("{path}/type"),
                    None,
                    format!(
                        "field type {:?} is not known to this version; it degrades to string",
                        field.kind.as_str()
                    ),
                );
            }
            if let Some(source_id) = &field.source_id {
                if !is_name_id(source_id) {
                    error_detail(
                        &mut self.report,
                        "field.source-id",
                        format!("{path}/sourceId"),
                        None,
                        "field sourceId must match ^[A-Za-z0-9_-]+$",
                        Detail::new(
                            "^[A-Za-z0-9_-]+$",
                            source_id.clone(),
                            "reference a declared dataSources[].id",
                        ),
                    );
                } else if !self.data_source_ids.contains(source_id) {
                    error(
                        &mut self.report,
                        "field.unknown-source",
                        format!("{path}/sourceId"),
                        None,
                        format!("field sourceId {source_id:?} does not resolve to a data source"),
                    );
                }
            }
            self.check_model_path(ir, field, index);
            if let Some(format) = &field.format {
                if !format.kind.is_known() {
                    warning(
                        &mut self.report,
                        "field.unknown-format-kind",
                        format!("{path}/format/kind"),
                        None,
                        format!(
                            "format kind {:?} is not known; the raw value renders",
                            format.kind.as_str()
                        ),
                    );
                } else if let Err(issue) = check_field_format(format) {
                    error(
                        &mut self.report,
                        "field.format-pattern",
                        format!("{path}/format/pattern"),
                        None,
                        issue.to_string(),
                    );
                }
            }
            if let Some(prompt) = &field.prompt
                && prompt.trim().is_empty()
            {
                error(
                    &mut self.report,
                    "field.prompt",
                    format!("{path}/prompt"),
                    None,
                    "a parameter prompt must not be empty",
                );
            }
            if let Some(default) = &field.default
                && !is_scalar(default)
            {
                error(
                    &mut self.report,
                    "field.default",
                    format!("{path}/default"),
                    None,
                    "a parameter default must be a scalar (string, number or boolean)",
                );
            }
        }
    }

    /// Validates `fields[].modelPath` (D019, rpts-v2 §9.1): it requires a
    /// resolvable `sourceId` whose model contains the path, and the target must
    /// be a leaf compatible with the field type. Absent `modelPath` is legal —
    /// files without a model are unchanged.
    fn check_model_path(&mut self, ir: &ProjectIr, field: &crate::v2::Field, index: usize) {
        let Some(model_path) = field.model_path.as_deref() else {
            return;
        };
        let path = format!("/fields/{index}/modelPath");
        let Some(source_id) = field.source_id.as_deref() else {
            error(
                &mut self.report,
                "field.model-path-source",
                &path,
                None,
                "modelPath requires sourceId naming the data source whose model it resolves in",
            );
            return;
        };
        let Some(source) = ir.data_sources.iter().find(|source| source.id == source_id) else {
            // `field.unknown-source` already reports the dangling reference.
            return;
        };
        let Some(model) = &source.model else {
            if source.model_ref.is_some() {
                // A project model reference is materialized by the host before
                // validation (D021, invariant 29): the local grammar is checked
                // here, and modelPath is validated on the resolved IR.
                return;
            }
            error(
                &mut self.report,
                "field.model-path-no-model",
                &path,
                None,
                format!(
                    "modelPath {model_path:?} cannot resolve: data source {source_id:?} carries no model"
                ),
            );
            return;
        };
        if model_path.trim().is_empty() {
            error(
                &mut self.report,
                "field.model-path-syntax",
                &path,
                None,
                "modelPath must not be empty",
            );
            return;
        }
        let segments: Vec<&str> = model_path.split('.').collect();
        if segments.iter().any(|segment| segment.is_empty()) {
            error(
                &mut self.report,
                "field.model-path-syntax",
                &path,
                None,
                format!("modelPath {model_path:?} has an empty segment"),
            );
            return;
        }
        if segments[0] != model.root.name {
            error(
                &mut self.report,
                "field.model-path-unknown",
                &path,
                None,
                format!(
                    "modelPath {model_path:?} starts at {:?}, but the model root is {:?}",
                    segments[0], model.root.name
                ),
            );
            return;
        }
        let target = match model_path_target(model, &segments) {
            Ok(target) => target,
            Err(message) => {
                error(
                    &mut self.report,
                    "field.model-path-unknown",
                    &path,
                    None,
                    format!("modelPath {model_path:?}: {message}"),
                );
                return;
            }
        };
        if !target.kind.is_leaf() {
            error(
                &mut self.report,
                "field.model-path-kind",
                &path,
                None,
                format!(
                    "modelPath {model_path:?} resolves to a {:?} node; fields bind leaves \
                     (string|number|date|boolean|mixed)",
                    target.kind.as_str()
                ),
            );
            return;
        }
        if field.kind.is_known() && !target.kind.accepts(&field.kind) {
            error_detail(
                &mut self.report,
                "field.model-path-type",
                &path,
                None,
                format!("modelPath {model_path:?} is not compatible with the field type"),
                Detail::new(
                    format!("a {} leaf (or mixed)", field.kind.as_str()),
                    format!("a {} leaf", target.kind.as_str()),
                    "bind the field to a compatible leaf or change the field type",
                ),
            );
        }
    }

    fn check_totals(&mut self, ir: &ProjectIr) {
        for (index, total) in ir.totals.iter().enumerate() {
            let path = format!("/totals/{index}");
            if !is_name_id(&total.id) {
                error_detail(
                    &mut self.report,
                    "total.id",
                    format!("{path}/id"),
                    None,
                    "total id must match ^[A-Za-z0-9_-]+$",
                    Detail::new("^[A-Za-z0-9_-]+$", total.id.clone(), "use a kebab-case id"),
                );
            } else if !self.total_ids.insert(total.id.clone()) {
                error(
                    &mut self.report,
                    "total.duplicate-id",
                    format!("{path}/id"),
                    None,
                    format!("duplicate total id {:?}", total.id),
                );
            }
            if !total_kind_known(&total.kind) {
                warning(
                    &mut self.report,
                    "total.unknown-kind",
                    format!("{path}/kind"),
                    None,
                    format!(
                        "aggregate {:?} is not known to this version; the reader reports `enum.unsupported` and the render fails",
                        total.kind.as_str()
                    ),
                );
            }
            if total.field_path.trim().is_empty() && total_needs_field(&total.kind) {
                error_detail(
                    &mut self.report,
                    "total.field-path",
                    format!("{path}/fieldPath"),
                    None,
                    format!("aggregate {:?} needs a fieldPath", total.kind.as_str()),
                    Detail::new(
                        "a non-empty field path",
                        "\"\"",
                        "name the aggregated field (empty is legal only for count/rowNumber)",
                    ),
                );
            }
            match &total.scope {
                TotalScope::Group => match &total.reset_on {
                    Some(key) if !key.trim().is_empty() => {}
                    _ => error_detail(
                        &mut self.report,
                        "total.reset-on",
                        format!("{path}/resetOn"),
                        None,
                        "group-scope totals require resetOn",
                        Detail::new(
                            "a non-empty group key path",
                            "absent",
                            "set resetOn to the group key that resets the bucket",
                        ),
                    ),
                },
                TotalScope::Report | TotalScope::Page => {
                    if total.reset_on.is_some() {
                        error(
                            &mut self.report,
                            "total.reset-on-unexpected",
                            format!("{path}/resetOn"),
                            None,
                            format!(
                                "resetOn is group-scope only; this total is {:?}",
                                total.scope.as_str()
                            ),
                        );
                    }
                }
                TotalScope::Other(_) => warning(
                    &mut self.report,
                    "total.unknown-scope",
                    format!("{path}/scope"),
                    None,
                    format!(
                        "scope {:?} is not known to this version; the total degrades to the placeholder",
                        total.scope.as_str()
                    ),
                ),
            }
        }
    }

    fn check_losses(&mut self, ir: &ProjectIr) {
        let mut occurrences = HashSet::new();
        for (index, loss) in ir.losses.iter().enumerate() {
            let path = format!("/losses/{index}");
            if loss.catalog_id.trim().is_empty()
                || loss.source_ref.trim().is_empty()
                || loss.occurrence_id.trim().is_empty()
            {
                error(
                    &mut self.report,
                    "loss.incomplete",
                    &path,
                    None,
                    "loss entries require catalogId, sourceRef and occurrenceId",
                );
                continue;
            }
            let expected = loss_occurrence_id(&loss.catalog_id, &loss.source_ref);
            if loss.occurrence_id != expected {
                error_detail(
                    &mut self.report,
                    "loss.occurrence-id",
                    format!("{path}/occurrenceId"),
                    None,
                    "occurrenceId is not sha256(catalogId + NUL + sourceRef)[0..16]",
                    Detail::new(
                        expected,
                        loss.occurrence_id.clone(),
                        "recompute the occurrence id; never mint it by hand",
                    ),
                );
            }
            if !occurrences.insert(loss.occurrence_id.clone()) {
                error(
                    &mut self.report,
                    "loss.duplicate-occurrence",
                    format!("{path}/occurrenceId"),
                    None,
                    format!("duplicate loss occurrence {:?}", loss.occurrence_id),
                );
            }
        }
        for (index, decision) in ir.decisions.iter().enumerate() {
            let path = format!("/decisions/{index}");
            if decision.occurrence_id.trim().is_empty()
                || decision.catalog_id.trim().is_empty()
                || decision.source_ref.trim().is_empty()
            {
                error(
                    &mut self.report,
                    "decision.incomplete",
                    &path,
                    None,
                    "decisions require occurrenceId, catalogId and sourceRef",
                );
            } else if !is_occurrence_id(&decision.occurrence_id) {
                error_detail(
                    &mut self.report,
                    "decision.occurrence-id",
                    format!("{path}/occurrenceId"),
                    None,
                    "decision occurrenceId must be 16 lowercase hex characters",
                    Detail::new(
                        "^[0-9a-f]{16}$",
                        decision.occurrence_id.clone(),
                        "keep the occurrenceId of the loss row the decision resolves",
                    ),
                );
            }
        }
    }

    fn walk_node(
        &mut self,
        ir: &ProjectIr,
        node: &Node,
        path: &str,
        parent_width_um: Option<i64>,
        in_band: bool,
    ) {
        self.check_node(ir, node, path, parent_width_um, in_band);

        let content_width = node_content_width_um(node);
        if let Some(children) = &node.children {
            for (index, child) in children.iter().enumerate() {
                self.walk_node(
                    ir,
                    child,
                    &format!("{path}/children/{index}"),
                    content_width,
                    in_band,
                );
            }
        }
        if let Some(table) = &node.table {
            let cell_widths = self.check_table(table, path);
            for (row_index, row) in table.rows.iter().enumerate() {
                for (cell_index, cell) in row.cells.iter().enumerate() {
                    let width = cell_widths
                        .get(row_index)
                        .and_then(|row| row.get(cell_index))
                        .copied()
                        .flatten();
                    for (child_index, child) in cell.children.iter().enumerate() {
                        self.walk_node(
                            ir,
                            child,
                            &format!(
                                "{path}/table/rows/{row_index}/cells/{cell_index}/children/{child_index}"
                            ),
                            width,
                            in_band,
                        );
                    }
                }
            }
        }
        if let Some(repeat) = &node.repeat {
            for (group_index, group) in repeat.groups.iter().enumerate() {
                for (label, band) in [("header", &group.header), ("footer", &group.footer)] {
                    if let Some(band) = band {
                        self.walk_node(
                            ir,
                            band,
                            &format!("{path}/repeat/groups/{group_index}/{label}"),
                            content_width,
                            true,
                        );
                    }
                }
            }
        }
    }

    fn check_node(
        &mut self,
        ir: &ProjectIr,
        node: &Node,
        path: &str,
        parent_width_um: Option<i64>,
        in_band: bool,
    ) {
        let node_id = node.id.as_str();
        if !self.node_ids.insert(node.id.to_string()) {
            error(
                &mut self.report,
                "node.duplicate-id",
                format!("{path}/id"),
                Some(node_id),
                format!("duplicate node id {:?}", node.id),
            );
        }

        self.check_style(
            Some(node.kind),
            node.style_hints.as_ref(),
            path,
            Some(node_id),
        );

        if node.text.is_some() && node.kind != NodeKind::Text {
            error(
                &mut self.report,
                "node.text-outside-text",
                format!("{path}/text"),
                Some(node_id),
                "only a text node carries text",
            );
        }
        if node.runs.is_some() && node.kind != NodeKind::Text {
            error(
                &mut self.report,
                "node.runs-outside-text",
                format!("{path}/runs"),
                Some(node_id),
                "only a text node carries rich runs",
            );
        }
        if node.kind == NodeKind::Text {
            match (&node.text, &node.runs) {
                (Some(_), Some(_)) => error(
                    &mut self.report,
                    "node.text-runs-both",
                    path,
                    Some(node_id),
                    "a text node carries exactly one of text/runs, never both",
                ),
                (None, None) => error(
                    &mut self.report,
                    "node.text-missing",
                    path,
                    Some(node_id),
                    "a text node carries text or runs",
                ),
                (_, Some(runs)) => {
                    if runs.is_empty() {
                        error(
                            &mut self.report,
                            "node.runs-empty",
                            format!("{path}/runs"),
                            Some(node_id),
                            "runs must not be empty",
                        );
                    }
                    for (index, run) in runs.iter().enumerate() {
                        // PR2 (docs/FORMAT.md §Runs): literal xor dynamic; a
                        // dynamic run carries fieldPath xor expr; paragraph
                        // attributes start a paragraph and never ride a break.
                        if let Err(reason) = run.validate() {
                            let code =
                                if !run.is_break() && !run.is_dynamic() && run.text.is_empty() {
                                    "node.run-text-empty"
                                } else {
                                    "node.run-invalid"
                                };
                            error(
                                &mut self.report,
                                code,
                                format!("{path}/runs/{index}"),
                                Some(node_id),
                                reason,
                            );
                        }
                    }
                }
                _ => {}
            }
        }

        let container = matches!(
            node.kind,
            NodeKind::Section | NodeKind::Repeat | NodeKind::Conditional
        );
        if node.children.is_some() && !container {
            error(
                &mut self.report,
                "node.children-outside-container",
                format!("{path}/children"),
                Some(node_id),
                "only section/repeat/conditional carry children",
            );
        }

        match ir.layout {
            Layout::Positioned => {
                if node.frame.is_none() {
                    error_detail(
                        &mut self.report,
                        "layout.frame-missing",
                        path,
                        Some(node_id),
                        "every positioned node carries a frame",
                        Detail::new(
                            "a frame {x, y, width, height}",
                            "absent",
                            "add the placement box (mm)",
                        ),
                    );
                }
            }
            Layout::Flow => {
                if node.frame.is_some() {
                    error(
                        &mut self.report,
                        "layout.frame-outside-positioned",
                        format!("{path}/frame"),
                        Some(node_id),
                        "flow documents carry no frames",
                    );
                }
                if node.grid_ref.is_some() {
                    error(
                        &mut self.report,
                        "layout.grid-ref-outside-positioned",
                        format!("{path}/gridRef"),
                        Some(node_id),
                        "gridRef is positioned-only",
                    );
                }
                if node.behavior.is_some() {
                    error(
                        &mut self.report,
                        "layout.behavior-outside-positioned",
                        format!("{path}/behavior"),
                        Some(node_id),
                        "behavior is positioned-only",
                    );
                }
            }
        }
        if let Some(frame) = &node.frame {
            self.check_mm_signed(&frame.x, &format!("{path}/frame/x"), Some(node_id));
            self.check_mm_signed(&frame.y, &format!("{path}/frame/y"), Some(node_id));
            self.check_mm(&frame.width, &format!("{path}/frame/width"), Some(node_id));
            self.check_mm(
                &frame.height,
                &format!("{path}/frame/height"),
                Some(node_id),
            );
        }

        if let Some(role) = &node.role {
            if node.kind != NodeKind::Section {
                error(
                    &mut self.report,
                    "node.role-outside-section",
                    format!("{path}/role"),
                    Some(node_id),
                    "roles live on sections only",
                );
            }
            if ir.layout != Layout::Positioned {
                error(
                    &mut self.report,
                    "node.role-outside-positioned",
                    format!("{path}/role"),
                    Some(node_id),
                    "roles are positioned-only",
                );
            }
            if in_band {
                error(
                    &mut self.report,
                    "node.role-inside-group-band",
                    format!("{path}/role"),
                    Some(node_id),
                    "group bands never carry a role",
                );
            }
            if !role.is_known() {
                warning(
                    &mut self.report,
                    "node.unknown-role",
                    format!("{path}/role"),
                    Some(node_id),
                    format!(
                        "role {:?} is not known to this version; it stays inert",
                        role.as_str()
                    ),
                );
            }
        }

        if let Some(behavior) = &node.behavior {
            self.check_behavior(behavior, path, node_id);
            if node.style_hints.as_ref().is_some_and(NodeStyle::can_grow)
                && behavior.overflow() == Overflow::Truncate
            {
                error(
                    &mut self.report,
                    "style.can-grow-overflow",
                    format!("{path}/styleHints/canGrow"),
                    Some(node_id),
                    "grow-to-fit and overflow truncate contradict each other; \
                     canGrow grows the frame, truncate clips at the authored height",
                );
            }
        }

        self.check_grid_ref(ir, node, path, parent_width_um);

        if let Some(Some(expr)) = &node.hide_when {
            self.check_expr(expr, &format!("{path}/hideWhen"), Some(node_id));
        }

        for (index, rule) in node.style_when.iter().enumerate() {
            let rule_path = format!("{path}/styleWhen/{index}");
            self.check_expr(
                &rule.condition,
                &format!("{rule_path}/condition"),
                Some(node_id),
            );
            if rule.style.is_empty() {
                error(
                    &mut self.report,
                    "style-when.empty",
                    format!("{rule_path}/style"),
                    Some(node_id),
                    "a styleWhen rule must declare at least one style property",
                );
            }
            self.check_style(
                Some(node.kind),
                Some(&rule.style),
                &rule_path,
                Some(node_id),
            );
        }

        self.check_data(node, path, node_id);
        self.check_repeat(ir, node, path, node_id);
        self.check_condition(node, path, node_id);
        self.check_kind_payloads(node, path, node_id);
    }

    fn check_style(
        &mut self,
        kind: Option<NodeKind>,
        style: Option<&NodeStyle>,
        path: &str,
        node_id: Option<&str>,
    ) {
        let Some(style) = style else { return };
        if let Some(size) = style.font_size
            && size < 0.0
        {
            error_detail(
                &mut self.report,
                "style.font-size",
                format!("{path}/styleHints/fontSize"),
                node_id,
                "font size must not be negative",
                Detail::new(">= 0 pt", size.to_string(), "use a positive point size"),
            );
        }
        if let Some(padding) = &style.padding {
            for (side, value) in [
                ("top", padding.top),
                ("right", padding.right),
                ("bottom", padding.bottom),
                ("left", padding.left),
            ] {
                if let Some(value) = value {
                    self.check_mm_f64(value, &format!("{path}/styleHints/padding/{side}"), node_id);
                }
            }
        }
        if let Some(spacing) = style.letter_spacing {
            self.check_mm_f64(
                spacing,
                &format!("{path}/styleHints/letterSpacing"),
                node_id,
            );
        }
        for (side, border) in [
            ("borderTop", &style.border_top),
            ("borderRight", &style.border_right),
            ("borderBottom", &style.border_bottom),
            ("borderLeft", &style.border_left),
        ] {
            if let Some(border) = border
                && let Some(width) = border.width
                && width < 0.0
            {
                error_detail(
                    &mut self.report,
                    "style.border-width",
                    format!("{path}/styleHints/{side}/width"),
                    node_id,
                    "border width must not be negative",
                    Detail::new(">= 0 pt", width.to_string(), "use a positive border width"),
                );
            }
        }
        // PR3 layout behavior tokens (docs/FORMAT.md §Layout behavior tokens):
        // the four tokens execute on the positioned surfaces only, so a flow
        // document carrying one is a hard error (never a silent drop).
        let positioned_only = style.can_grow.is_some()
            || style.text_rotation.is_some()
            || style.drop_shadow.is_some()
            || style.corner_radius.is_some();
        if positioned_only && self.layout != Layout::Positioned {
            error(
                &mut self.report,
                "style.positioned-only",
                format!("{path}/styleHints"),
                node_id,
                "canGrow/textRotation/dropShadow/cornerRadius are positioned-layout tokens",
            );
        }
        if style.can_grow.is_some() {
            let supported = matches!(
                kind,
                Some(
                    NodeKind::Text
                        | NodeKind::Field
                        | NodeKind::Image
                        | NodeKind::Section
                        | NodeKind::Repeat
                        | NodeKind::Conditional
                )
            );
            if !supported {
                error(
                    &mut self.report,
                    "style.can-grow-kind",
                    format!("{path}/styleHints/canGrow"),
                    node_id,
                    "grow-to-fit measures text/field content, image intrinsic size or container children; \
                     this node kind has no content height",
                );
            }
            if style.text_rotation_deg() == 90 || style.text_rotation_deg() == 270 {
                error(
                    &mut self.report,
                    "style.can-grow-rotation",
                    format!("{path}/styleHints/canGrow"),
                    node_id,
                    "grow-to-fit and a 90/270 text rotation change each other's wrap width; \
                     combine canGrow with rotation 0 or 180 only",
                );
            }
        }
        if let Some(rotation) = style.text_rotation {
            if !matches!(rotation, 0 | 90 | 180 | 270) {
                error(
                    &mut self.report,
                    "style.text-rotation",
                    format!("{path}/styleHints/textRotation"),
                    node_id,
                    format!("textRotation {rotation} is outside the closed set 0|90|180|270"),
                );
            }
            if !matches!(kind, Some(NodeKind::Text | NodeKind::Field)) {
                error(
                    &mut self.report,
                    "style.text-rotation-kind",
                    format!("{path}/styleHints/textRotation"),
                    node_id,
                    "text rotation applies to text/field leaves (the nodes that carry words)",
                );
            }
        }
        if let Some(radius) = style
            .corner_radius
            .filter(|radius| !radius.is_finite() || *radius < 0.0)
        {
            error_detail(
                &mut self.report,
                "style.corner-radius",
                format!("{path}/styleHints/cornerRadius"),
                node_id,
                "corner radius must be a finite non-negative length",
                Detail::new(
                    ">= 0 mm",
                    radius.to_string(),
                    "use a positive radius in millimetres",
                ),
            );
        }
    }

    fn check_behavior(&mut self, behavior: &Behavior, path: &str, node_id: &str) {
        if let Some(overflow) = &behavior.overflow
            && !overflow.is_known()
        {
            warning(
                &mut self.report,
                "behavior.unknown-overflow",
                format!("{path}/behavior/overflow"),
                Some(node_id),
                format!(
                    "overflow {:?} is not known to this version; consumers apply \"wrap\"",
                    overflow.as_str()
                ),
            );
        }
        if let Some(anchor) = &behavior.anchor
            && !anchor.is_known()
        {
            warning(
                &mut self.report,
                "behavior.unknown-anchor",
                format!("{path}/behavior/anchor"),
                Some(node_id),
                format!(
                    "anchor {:?} is not known to this version; consumers apply \"float\"",
                    anchor.as_str()
                ),
            );
        }
    }

    fn check_grid_ref(
        &mut self,
        ir: &ProjectIr,
        node: &Node,
        path: &str,
        parent_width_um: Option<i64>,
    ) {
        let Some(grid_ref) = &node.grid_ref else {
            return;
        };
        if ir.layout != Layout::Positioned {
            return; // reported by check_node
        }
        let Some(grid) = &ir.page_setup.grid else {
            error_detail(
                &mut self.report,
                "grid.missing",
                format!("{path}/gridRef"),
                Some(node.id.as_str()),
                "a node carries gridRef but the document declares no pageSetup.grid",
                Detail::new(
                    "pageSetup.grid {columns}",
                    "absent",
                    "declare the grid or drop the gridRef",
                ),
            );
            return;
        };
        if grid.columns == 0 {
            return; // reported by check_page_setup
        }
        if grid_ref.span == 0 {
            error_detail(
                &mut self.report,
                "grid.span",
                format!("{path}/gridRef/span"),
                Some(node.id.as_str()),
                "gridRef.span must be at least 1",
                Detail::new(">= 1", "0", "a node spans at least one grid column"),
            );
            return;
        }
        if u64::from(grid_ref.col) + u64::from(grid_ref.span) > u64::from(grid.columns) {
            error_detail(
                &mut self.report,
                "grid.bounds",
                format!("{path}/gridRef"),
                Some(node.id.as_str()),
                "gridRef extends past the declared grid",
                Detail::new(
                    format!("col + span <= {}", grid.columns),
                    format!("col {} + span {}", grid_ref.col, grid_ref.span),
                    "keep the node inside the grid or widen pageSetup.grid.columns",
                ),
            );
        }
        let Some(frame) = &node.frame else {
            return; // reported by check_node
        };
        let Some(parent_width) = parent_width_um else {
            error(
                &mut self.report,
                "grid.parent-width",
                format!("{path}/gridRef"),
                Some(node.id.as_str()),
                "grid coherence needs the parent content box; the parent has no frame",
            );
            return;
        };
        if parent_width < 0 {
            error_detail(
                &mut self.report,
                "grid.parent-width-negative",
                format!("{path}/gridRef"),
                Some(node.id.as_str()),
                "the parent content box is negative; the grid cannot derive a frame",
                Detail::new(
                    ">= 0",
                    um_text(parent_width),
                    "reduce the parent padding or widen its frame",
                ),
            );
            return;
        }
        let (expected_x, expected_width) =
            expected_grid_frame_um(parent_width, grid_ref, grid.columns);
        let actual_x = units::mm_to_um(frame.x.as_f64());
        let actual_width = units::mm_to_um(frame.width.as_f64());
        if actual_x != expected_x {
            error_detail(
                &mut self.report,
                "grid.x",
                format!("{path}/frame/x"),
                Some(node.id.as_str()),
                "frame.x is not the grid-derived value",
                Detail::new(
                    um_text(expected_x),
                    um_text(actual_x),
                    "recompute frame.x from gridRef (the grid is the authoring intent)",
                ),
            );
        }
        if actual_width != expected_width {
            error_detail(
                &mut self.report,
                "grid.width",
                format!("{path}/frame/width"),
                Some(node.id.as_str()),
                "frame.width is not the grid-derived value",
                Detail::new(
                    um_text(expected_width),
                    um_text(actual_width),
                    "recompute frame.width from gridRef (the grid is the authoring intent)",
                ),
            );
        }
    }

    fn check_data(&mut self, node: &Node, path: &str, node_id: &str) {
        if node.data.is_some()
            && !matches!(
                node.kind,
                NodeKind::Field | NodeKind::Checkbox | NodeKind::Barcode
            )
        {
            error(
                &mut self.report,
                "node.data-outside-value-leaf",
                format!("{path}/data"),
                Some(node_id),
                "data lives on field/checkbox/barcode nodes only",
            );
        }
        if let Some(data) = &node.data {
            self.check_data_source(data, path, node_id);
        }
        if node.total_id.is_some() && node.kind != NodeKind::Field {
            error(
                &mut self.report,
                "node.total-id-outside-field",
                format!("{path}/totalId"),
                Some(node_id),
                "totalId lives on field nodes only",
            );
        }
        if node.total_id.is_some() && node.data.is_some() {
            error(
                &mut self.report,
                "node.total-id-with-data",
                format!("{path}/totalId"),
                Some(node_id),
                "a total display node carries no data (the total is its source)",
            );
        }
        if let Some(total_id) = &node.total_id {
            if !is_name_id(total_id) {
                error_detail(
                    &mut self.report,
                    "node.total-id",
                    format!("{path}/totalId"),
                    Some(node_id),
                    "totalId must match ^[A-Za-z0-9_-]+$",
                    Detail::new(
                        "^[A-Za-z0-9_-]+$",
                        total_id.clone(),
                        "reference a declared totals[].id",
                    ),
                );
            } else if !self.total_ids.contains(total_id) {
                error(
                    &mut self.report,
                    "node.unknown-total",
                    format!("{path}/totalId"),
                    Some(node_id),
                    format!("totalId {total_id:?} does not resolve to a total"),
                );
            }
        }
    }

    fn check_data_source(&mut self, data: &NodeData, path: &str, node_id: &str) {
        match (&data.field_path, &data.expr) {
            (Some(field_path), None) => {
                if field_path.trim().is_empty() {
                    error(
                        &mut self.report,
                        "node.data-field-path",
                        format!("{path}/data/fieldPath"),
                        Some(node_id),
                        "data.fieldPath must not be empty",
                    );
                }
            }
            (None, Some(expr)) => {
                self.check_expr(expr, &format!("{path}/data/expr"), Some(node_id));
            }
            (Some(_), Some(_)) => error(
                &mut self.report,
                "node.data-both",
                format!("{path}/data"),
                Some(node_id),
                "data carries fieldPath xor expr, never both",
            ),
            (None, None) => error(
                &mut self.report,
                "node.data-empty",
                format!("{path}/data"),
                Some(node_id),
                "data needs a fieldPath or an expr",
            ),
        }
    }

    fn check_repeat(&mut self, ir: &ProjectIr, node: &Node, path: &str, node_id: &str) {
        if node.repeat.is_some() && node.kind != NodeKind::Repeat {
            error(
                &mut self.report,
                "node.repeat-outside-repeat",
                format!("{path}/repeat"),
                Some(node_id),
                "repeat lives on repeat nodes only",
            );
        }
        let Some(repeat) = &node.repeat else {
            return;
        };
        self.check_repeat_spec(ir, repeat, path, node_id);
    }

    fn check_repeat_spec(
        &mut self,
        ir: &ProjectIr,
        repeat: &RepeatSpec,
        path: &str,
        node_id: &str,
    ) {
        if repeat.collection_path.trim().is_empty() {
            error(
                &mut self.report,
                "repeat.collection-path",
                format!("{path}/repeat/collectionPath"),
                Some(node_id),
                "repeat.collectionPath must not be empty",
            );
        }
        if repeat.alias.trim().is_empty() {
            error(
                &mut self.report,
                "repeat.alias",
                format!("{path}/repeat/alias"),
                Some(node_id),
                "repeat.alias must not be empty",
            );
        }
        if !repeat.groups.is_empty() && ir.layout != Layout::Positioned {
            error(
                &mut self.report,
                "repeat.groups-outside-positioned",
                format!("{path}/repeat/groups"),
                Some(node_id),
                "groups are positioned-only (the flow chunker cannot break on key change)",
            );
        }
        let mut group_ids = HashSet::new();
        for (index, group) in repeat.groups.iter().enumerate() {
            let group_path = format!("{path}/repeat/groups/{index}");
            if !is_name_id(&group.id) {
                error_detail(
                    &mut self.report,
                    "group.id",
                    format!("{group_path}/id"),
                    Some(node_id),
                    "group id must match ^[A-Za-z0-9_-]+$",
                    Detail::new(
                        "^[A-Za-z0-9_-]+$",
                        group.id.clone(),
                        "use a kebab-case group id",
                    ),
                );
            } else if !group_ids.insert(group.id.clone()) {
                error(
                    &mut self.report,
                    "group.duplicate-id",
                    format!("{group_path}/id"),
                    Some(node_id),
                    format!("duplicate group id {:?} in this repeat", group.id),
                );
            }
            if group.key_path.trim().is_empty() {
                error(
                    &mut self.report,
                    "group.key-path",
                    format!("{group_path}/keyPath"),
                    Some(node_id),
                    "group.keyPath must not be empty",
                );
            }
            if !matches!(group.sort_dir, SortDir::Asc | SortDir::Desc | SortDir::None) {
                warning(
                    &mut self.report,
                    "group.unknown-sort-dir",
                    format!("{group_path}/sortDir"),
                    Some(node_id),
                    format!(
                        "sortDir {:?} is not known to this version; the rows keep the data order",
                        group.sort_dir.as_str()
                    ),
                );
            }
            if group.visible_groups_per_page == Some(0) {
                error_detail(
                    &mut self.report,
                    "group.visible-groups-per-page",
                    format!("{group_path}/visibleGroupsPerPage"),
                    Some(node_id),
                    "a visible-groups-per-page cap is at least 1; absent means unlimited",
                    Detail::new(
                        "a positive cap or no key",
                        "0",
                        "omit the option for unlimited groups per page",
                    ),
                );
            }
            if let Some(min) = &group.min_height_to_start_new_page {
                self.check_mm(
                    min,
                    &format!("{group_path}/minHeightToStartNewPage"),
                    Some(node_id),
                );
            }
            for (label, band) in [("header", &group.header), ("footer", &group.footer)] {
                if let Some(band) = band
                    && band.kind != NodeKind::Section
                {
                    error(
                        &mut self.report,
                        "group.band-kind",
                        format!("{group_path}/{label}"),
                        Some(node_id),
                        "group bands are section nodes",
                    );
                }
            }
        }
        if let Some(filter) = &repeat.filter {
            self.check_expr(filter, &format!("{path}/repeat/filter"), Some(node_id));
        }
    }

    fn check_condition(&mut self, node: &Node, path: &str, node_id: &str) {
        if node.condition.is_some() && node.kind != NodeKind::Conditional {
            error(
                &mut self.report,
                "node.condition-outside-conditional",
                format!("{path}/condition"),
                Some(node_id),
                "condition lives on conditional nodes only",
            );
        }
        let Some(condition) = &node.condition else {
            return;
        };
        self.check_condition_spec(condition, path, node_id);
    }

    fn check_condition_spec(&mut self, condition: &ConditionSpec, path: &str, node_id: &str) {
        if condition.field_path.trim().is_empty() {
            error(
                &mut self.report,
                "condition.field-path",
                format!("{path}/condition/fieldPath"),
                Some(node_id),
                "condition.fieldPath must not be empty",
            );
        }
        let scalar = condition.value.as_ref().is_some_and(is_scalar);
        if condition.value.is_some() && !scalar {
            error(
                &mut self.report,
                "condition.value-not-scalar",
                format!("{path}/condition/value"),
                Some(node_id),
                "condition.value must be a scalar (string, number or boolean)",
            );
        }
        match &condition.operator {
            ConditionOperator::Equals | ConditionOperator::NotEquals => {
                if condition.value.is_none() {
                    error(
                        &mut self.report,
                        "condition.value-missing",
                        format!("{path}/condition/value"),
                        Some(node_id),
                        "equals/notEquals require a scalar value",
                    );
                }
            }
            ConditionOperator::Truthy | ConditionOperator::Falsy => {
                if condition.value.is_some() {
                    error(
                        &mut self.report,
                        "condition.value-unexpected",
                        format!("{path}/condition/value"),
                        Some(node_id),
                        "truthy/falsy carry no value",
                    );
                }
            }
            ConditionOperator::Other(operator) => warning(
                &mut self.report,
                "condition.unknown-operator",
                format!("{path}/condition/operator"),
                Some(node_id),
                format!(
                    "operator {operator:?} is not known to this version; the children render once behind a placeholder"
                ),
            ),
        }
    }

    fn check_variables(&mut self, ir: &ProjectIr) {
        if ir.variables.is_empty() {
            return;
        }
        let mut group_keys: HashSet<String> = HashSet::new();
        let mut repeat_aliases: HashSet<String> = HashSet::new();
        ir.document.for_each_node(&mut |node| {
            if let Some(repeat) = &node.repeat {
                if !repeat.alias.is_empty() {
                    repeat_aliases.insert(repeat.alias.clone());
                }
                if let Some(head) = repeat
                    .collection_path
                    .split('.')
                    .next()
                    .filter(|head| !head.is_empty())
                {
                    repeat_aliases.insert(head.to_string());
                }
                for group in &repeat.groups {
                    group_keys.insert(group.key_path.clone());
                }
            }
        });
        let mut ids: HashSet<&str> = HashSet::new();
        let mut names: HashSet<&str> = HashSet::new();
        for (index, variable) in ir.variables.iter().enumerate() {
            let path = format!("/variables/{index}");
            if !is_name_id(&variable.id) {
                error_detail(
                    &mut self.report,
                    "variable.id",
                    format!("{path}/id"),
                    None,
                    "variable id must match ^[A-Za-z0-9_-]+$",
                    Detail::new(
                        "^[A-Za-z0-9_-]+$",
                        variable.id.clone(),
                        "use a kebab-case variable id",
                    ),
                );
            } else if !ids.insert(&variable.id) {
                error(
                    &mut self.report,
                    "variable.duplicate-id",
                    format!("{path}/id"),
                    None,
                    format!("duplicate variable id {:?}", variable.id),
                );
            }
            if variable.name.trim().is_empty() {
                error(
                    &mut self.report,
                    "variable.name",
                    format!("{path}/name"),
                    None,
                    "variable.name must not be empty",
                );
            } else if !names.insert(&variable.name) {
                error(
                    &mut self.report,
                    "variable.duplicate-name",
                    format!("{path}/name"),
                    None,
                    format!("duplicate variable name {:?}", variable.name),
                );
            }
            self.check_expr(&variable.expr, &format!("{path}/expr"), None);
            match variable.scope {
                crate::v2::VariableScope::Report => {
                    if variable.reset_on.is_some() {
                        error(
                            &mut self.report,
                            "variable.reset-on",
                            format!("{path}/resetOn"),
                            None,
                            "a report-scope variable has no reset point; omit resetOn",
                        );
                    }
                }
                crate::v2::VariableScope::Group => match &variable.reset_on {
                    None => error(
                        &mut self.report,
                        "variable.reset-on",
                        format!("{path}/resetOn"),
                        None,
                        "a group-scope variable names the groups[].keyPath it resets on",
                    ),
                    Some(key) if !group_keys.contains(key) => error(
                        &mut self.report,
                        "variable.reset-on",
                        format!("{path}/resetOn"),
                        None,
                        format!(
                            "resetOn {key:?} matches no repeat group keyPath; the variable would never reset"
                        ),
                    ),
                    Some(_) => {}
                },
                crate::v2::VariableScope::Row => match &variable.reset_on {
                    None => error(
                        &mut self.report,
                        "variable.reset-on",
                        format!("{path}/resetOn"),
                        None,
                        "a row-scope variable names the repeat alias (or collection head) it runs over",
                    ),
                    Some(alias) if !repeat_aliases.contains(alias) => error(
                        &mut self.report,
                        "variable.reset-on",
                        format!("{path}/resetOn"),
                        None,
                        format!(
                            "resetOn {alias:?} matches no repeat alias or collection head; the variable would never run"
                        ),
                    ),
                    Some(_) => {}
                },
            }
        }
    }

    fn check_kind_payloads(&mut self, node: &Node, path: &str, node_id: &str) {
        if node.image.is_some() && node.kind != NodeKind::Image {
            error(
                &mut self.report,
                "node.image-outside-image",
                format!("{path}/image"),
                Some(node_id),
                "image lives on image nodes only",
            );
        }
        if node.table.is_some() && node.kind != NodeKind::Table {
            error(
                &mut self.report,
                "node.table-outside-table",
                format!("{path}/table"),
                Some(node_id),
                "table lives on table nodes only",
            );
        }
        if node.checkbox.is_some() && node.kind != NodeKind::Checkbox {
            error(
                &mut self.report,
                "node.checkbox-outside-checkbox",
                format!("{path}/checkbox"),
                Some(node_id),
                "checkbox lives on checkbox nodes only",
            );
        }
        if node.barcode.is_some() && node.kind != NodeKind::Barcode {
            error(
                &mut self.report,
                "node.barcode-outside-barcode",
                format!("{path}/barcode"),
                Some(node_id),
                "barcode lives on barcode nodes only",
            );
        }
        if node.crosstab.is_some() && node.kind != NodeKind::Crosstab {
            error(
                &mut self.report,
                "node.crosstab-outside-crosstab",
                format!("{path}/crosstab"),
                Some(node_id),
                "crosstab lives on crosstab nodes only",
            );
        }
        if node.chart.is_some() && node.kind != NodeKind::Chart {
            error(
                &mut self.report,
                "node.chart-outside-chart",
                format!("{path}/chart"),
                Some(node_id),
                "chart lives on chart nodes only",
            );
        }
        if node.gauge.is_some() && node.kind != NodeKind::Gauge {
            error(
                &mut self.report,
                "node.gauge-outside-gauge",
                format!("{path}/gauge"),
                Some(node_id),
                "gauge lives on gauge nodes only",
            );
        }
        if node.sparkline.is_some() && node.kind != NodeKind::Sparkline {
            error(
                &mut self.report,
                "node.sparkline-outside-sparkline",
                format!("{path}/sparkline"),
                Some(node_id),
                "sparkline lives on sparkline nodes only",
            );
        }
        if node.map.is_some() && node.kind != NodeKind::Map {
            error(
                &mut self.report,
                "node.map-outside-map",
                format!("{path}/map"),
                Some(node_id),
                "map lives on map nodes only",
            );
        }

        match node.kind {
            NodeKind::Image => {
                if let Some(image) = &node.image {
                    self.check_image(image, path, node_id);
                }
            }
            NodeKind::Table => {
                if node.table.is_none() {
                    error(
                        &mut self.report,
                        "node.table-missing",
                        path,
                        Some(node_id),
                        "a table node carries its table definition",
                    );
                }
            }
            NodeKind::Checkbox => {
                if node.checkbox.is_none() {
                    error(
                        &mut self.report,
                        "node.checkbox-missing",
                        path,
                        Some(node_id),
                        "a checkbox node carries its (empty) definition",
                    );
                }
            }
            NodeKind::Barcode => match &node.barcode {
                None => error(
                    &mut self.report,
                    "node.barcode-missing",
                    path,
                    Some(node_id),
                    "a barcode node carries its symbology definition",
                ),
                Some(def) => {
                    if !def.symbology.is_known() {
                        warning(
                            &mut self.report,
                            "barcode.unknown-symbology",
                            format!("{path}/barcode/symbology"),
                            Some(node_id),
                            format!(
                                "symbology {:?} is not known to this version; the reader reports `enum.unsupported` and the render fails",
                                def.symbology.as_str()
                            ),
                        );
                    }
                }
            },
            NodeKind::Crosstab => match &node.crosstab {
                None => error(
                    &mut self.report,
                    "node.crosstab-missing",
                    path,
                    Some(node_id),
                    "a crosstab node carries its pivot definition",
                ),
                Some(def) => self.check_crosstab(def, path, node_id),
            },
            NodeKind::Chart => match &node.chart {
                None => error(
                    &mut self.report,
                    "node.chart-missing",
                    path,
                    Some(node_id),
                    "a chart node carries its chart definition",
                ),
                Some(def) => self.check_chart(def, path, node_id),
            },
            NodeKind::Gauge => match &node.gauge {
                None => error(
                    &mut self.report,
                    "node.gauge-missing",
                    path,
                    Some(node_id),
                    "a gauge node carries its gauge definition",
                ),
                Some(def) => self.check_gauge(def, path, node_id),
            },
            NodeKind::Sparkline => match &node.sparkline {
                None => error(
                    &mut self.report,
                    "node.sparkline-missing",
                    path,
                    Some(node_id),
                    "a sparkline node carries its sparkline definition",
                ),
                Some(def) => self.check_sparkline(def, path, node_id),
            },
            NodeKind::Map => match &node.map {
                None => error(
                    &mut self.report,
                    "node.map-missing",
                    path,
                    Some(node_id),
                    "a map node carries its map definition",
                ),
                Some(def) => self.check_map(def, path, node_id),
            },
            _ => {}
        }
    }

    fn check_image(&mut self, image: &ImageSpec, path: &str, node_id: &str) {
        match (&image.source, &image.path) {
            (Some(source), None) => match parse_image_source(source) {
                Ok(ImageSource::Path(source)) => {
                    let key = source.to_ascii_lowercase();
                    match self.image_paths.get(&key) {
                        Some(existing) if existing != source => {
                            error_detail(
                                &mut self.report,
                                "image.duplicate-path",
                                format!("{path}/image/source"),
                                Some(node_id),
                                "external image paths are ambiguous case-insensitively",
                                Detail::new(
                                    "one casing per reportset-relative path",
                                    source.to_string(),
                                    "rename one of the case variants; reusing the same path is allowed",
                                ),
                            );
                        }
                        Some(_) => {}
                        None => {
                            self.image_paths.insert(key, source.to_string());
                        }
                    }
                }
                Ok(ImageSource::DataUri { .. }) => {}
                Err(issue) => error(
                    &mut self.report,
                    "image.source",
                    format!("{path}/image/source"),
                    Some(node_id),
                    issue.to_string(),
                ),
            },
            (None, Some(data_path)) => {
                if data_path.trim().is_empty() {
                    error(
                        &mut self.report,
                        "image.path",
                        format!("{path}/image/path"),
                        Some(node_id),
                        "image.path must not be empty",
                    );
                }
            }
            (Some(_), Some(_)) => error(
                &mut self.report,
                "image.source",
                format!("{path}/image"),
                Some(node_id),
                "an image carries exactly one of source (static) or path (data-bound)",
            ),
            (None, None) => error(
                &mut self.report,
                "image.source",
                format!("{path}/image"),
                Some(node_id),
                "an image carries a source or a data path",
            ),
        }
        if let Some(fit) = &image.fit
            && !fit.is_known()
        {
            warning(
                &mut self.report,
                "image.unknown-fit",
                format!("{path}/image/fit"),
                Some(node_id),
                format!(
                    "fit {:?} is not known to this version; consumers apply \"contain\"",
                    fit.as_str()
                ),
            );
        }
    }

    fn check_crosstab(&mut self, def: &crate::CrosstabDef, path: &str, node_id: &str) {
        if def.row_key_path.trim().is_empty() {
            error(
                &mut self.report,
                "crosstab.row-key",
                format!("{path}/crosstab/rowKeyPath"),
                Some(node_id),
                "crosstab.rowKeyPath must not be empty",
            );
        }
        if def.col_key_path.trim().is_empty() {
            error(
                &mut self.report,
                "crosstab.col-key",
                format!("{path}/crosstab/colKeyPath"),
                Some(node_id),
                "crosstab.colKeyPath must not be empty",
            );
        }
        if !total_kind_known(&def.agg) {
            warning(
                &mut self.report,
                "crosstab.unknown-agg",
                format!("{path}/crosstab/agg"),
                Some(node_id),
                format!(
                    "aggregate {:?} is not known to this version; the matrix degrades to the placeholder",
                    def.agg.as_str()
                ),
            );
            return;
        }
        let row_counting = matches!(def.agg, TotalKind::Count | TotalKind::CountDistinct);
        if def.measure_path.trim().is_empty() && !row_counting {
            error_detail(
                &mut self.report,
                "crosstab.measure-path",
                format!("{path}/crosstab/measurePath"),
                Some(node_id),
                "this crosstab aggregate needs a measure path",
                Detail::new(
                    "a non-empty measure path",
                    "\"\"",
                    "name the aggregated field (empty is legal for count/countDistinct)",
                ),
            );
        }
        if !def.agg.is_final() {
            error(
                &mut self.report,
                "crosstab.agg",
                format!("{path}/crosstab/agg"),
                Some(node_id),
                "running/row-number aggregates never finalize a crosstab cell",
            );
        }
        for (label, single, levels) in [
            ("row", &def.row_key_path, &def.row_keys),
            ("col", &def.col_key_path, &def.col_keys),
        ] {
            if levels.is_empty() {
                continue;
            }
            if levels[0] != *single {
                error_detail(
                    &mut self.report,
                    "crosstab.level-path",
                    format!("{path}/crosstab/{label}Keys"),
                    Some(node_id),
                    "the level list must start with the single key path",
                    Detail::new(
                        format!("{label}Keys[0] == {label}KeyPath"),
                        levels[0].clone(),
                        "keep the first level and the single path in sync",
                    ),
                );
            }
            for (index, level) in levels.iter().enumerate() {
                if level.trim().is_empty() {
                    error(
                        &mut self.report,
                        "crosstab.level-path",
                        format!("{path}/crosstab/{label}Keys/{index}"),
                        Some(node_id),
                        "a crosstab level path must not be empty",
                    );
                }
            }
        }
    }

    fn check_chart(&mut self, def: &ChartDef, path: &str, node_id: &str) {
        if def.empty {
            // D018 / CE6: the explicit empty chart (a source placement with no
            // definition). It renders the bare axes and warns `chart.empty`;
            // the state is a typed warning, never a coverage row. A def that
            // claims `empty` while carrying a shape is a producer lie.
            if !def.category_path.trim().is_empty() || !def.series.is_empty() {
                error(
                    &mut self.report,
                    "chart.empty-with-shape",
                    format!("{path}/chart"),
                    Some(node_id),
                    "an empty chart carries no categoryPath and no series",
                );
            }
            warning(
                &mut self.report,
                "chart.empty",
                format!("{path}/chart"),
                Some(node_id),
                "the source declares a chart placement with no definition; the node renders an explicit empty chart",
            );
            return;
        }
        if !def.kind.is_known() {
            warning(
                &mut self.report,
                "chart.unknown-kind",
                format!("{path}/chart/kind"),
                Some(node_id),
                format!(
                    "chart kind {:?} is not known to this version; the reader reports `enum.unsupported` and the render fails",
                    def.kind.as_str()
                ),
            );
        }
        if def.category_path.trim().is_empty() {
            error(
                &mut self.report,
                "chart.category-path",
                format!("{path}/chart/categoryPath"),
                Some(node_id),
                "chart.categoryPath must not be empty",
            );
        }
        if def.series.is_empty() {
            error(
                &mut self.report,
                "chart.series",
                format!("{path}/chart/series"),
                Some(node_id),
                "a chart carries at least one series",
            );
        }
        for (index, series) in def.series.iter().enumerate() {
            if series.path.trim().is_empty() {
                error(
                    &mut self.report,
                    "chart.series-path",
                    format!("{path}/chart/series/{index}/path"),
                    Some(node_id),
                    "a chart series path must not be empty",
                );
            }
            if !total_kind_known(&series.agg) {
                warning(
                    &mut self.report,
                    "chart.unknown-agg",
                    format!("{path}/chart/series/{index}/agg"),
                    Some(node_id),
                    format!(
                        "aggregate {:?} is not known to this version; the series degrades to the placeholder",
                        series.agg.as_str()
                    ),
                );
            } else if !series.agg.is_final() {
                error(
                    &mut self.report,
                    "chart.series-agg",
                    format!("{path}/chart/series/{index}/agg"),
                    Some(node_id),
                    "running/row-number aggregates never finalize a chart point",
                );
            }
        }
        if def.kind == crate::v2::ChartKind::Pie && def.series.len() != 1 {
            error_detail(
                &mut self.report,
                "chart.pie-series",
                format!("{path}/chart/series"),
                Some(node_id),
                "a pie renders exactly one ring",
                Detail::new(
                    "1 series",
                    format!("{} series", def.series.len()),
                    "keep one series or change the chart kind",
                ),
            );
        }
    }

    fn check_gauge(&mut self, def: &crate::v2::GaugeDef, path: &str, node_id: &str) {
        if def.value_path.trim().is_empty() {
            error(
                &mut self.report,
                "gauge.value-path",
                format!("{path}/gauge/valuePath"),
                Some(node_id),
                "gauge.valuePath must not be empty",
            );
        }
        if !def.min.is_finite() || !def.max.is_finite() {
            error(
                &mut self.report,
                "gauge.scale",
                format!("{path}/gauge"),
                Some(node_id),
                "gauge min/max must be finite numbers",
            );
        } else if def.min >= def.max {
            error_detail(
                &mut self.report,
                "gauge.scale",
                format!("{path}/gauge"),
                Some(node_id),
                "gauge min must be smaller than max",
                Detail::new(
                    "min < max",
                    format!("min={} max={}", def.min, def.max),
                    "swap the bounds or widen the scale",
                ),
            );
        }
        for (index, band) in def.bands.iter().enumerate() {
            let band_path = format!("{path}/gauge/bands/{index}");
            if !band.from.is_finite()
                || !band.to.is_finite()
                || band.from >= band.to
                || band.from < def.min
                || band.to > def.max
            {
                error_detail(
                    &mut self.report,
                    "gauge.band",
                    band_path,
                    Some(node_id),
                    "a gauge band needs finite from < to inside [min, max]",
                    Detail::new(
                        format!("{0} <= from < to <= {1}", def.min, def.max),
                        format!("from={} to={}", band.from, band.to),
                        "clamp the band to the scale",
                    ),
                );
            }
            if band.color.trim().is_empty() {
                error(
                    &mut self.report,
                    "gauge.band-color",
                    format!("{path}/gauge/bands/{index}/color"),
                    Some(node_id),
                    "a gauge band carries a color",
                );
            }
        }
    }

    fn check_sparkline(&mut self, def: &crate::v2::SparklineDef, path: &str, node_id: &str) {
        if def.category_path.trim().is_empty() {
            error(
                &mut self.report,
                "sparkline.category-path",
                format!("{path}/sparkline/categoryPath"),
                Some(node_id),
                "sparkline.categoryPath must not be empty",
            );
        }
        if def.value_path.trim().is_empty() {
            error(
                &mut self.report,
                "sparkline.value-path",
                format!("{path}/sparkline/valuePath"),
                Some(node_id),
                "sparkline.valuePath must not be empty",
            );
        }
        if !total_kind_known(&def.agg) {
            warning(
                &mut self.report,
                "sparkline.unknown-agg",
                format!("{path}/sparkline/agg"),
                Some(node_id),
                format!(
                    "aggregate {:?} is not known to this version; the strip degrades to the placeholder",
                    def.agg.as_str()
                ),
            );
        } else if !def.agg.is_final() {
            error(
                &mut self.report,
                "sparkline.agg",
                format!("{path}/sparkline/agg"),
                Some(node_id),
                "running/row-number aggregates never finalize a sparkline point",
            );
        }
    }

    fn check_map(&mut self, def: &crate::v2::MapDef, path: &str, node_id: &str) {
        for (label, value) in [
            ("regionsPath", &def.regions_path),
            ("namePath", &def.name_path),
            ("valuePath", &def.value_path),
            ("geometryPath", &def.geometry_path),
        ] {
            if value.trim().is_empty() {
                error(
                    &mut self.report,
                    "map.path",
                    format!("{path}/map/{label}"),
                    Some(node_id),
                    format!("map.{label} must not be empty"),
                );
            }
        }
        for (index, color) in def.palette.iter().enumerate() {
            if color.trim().is_empty() {
                error(
                    &mut self.report,
                    "map.palette-color",
                    format!("{path}/map/palette/{index}"),
                    Some(node_id),
                    "a map palette entry carries a color",
                );
            }
        }
    }

    /// Validates the grid and returns the content width of every cell in
    /// document order (`None` when the cell's placement is invalid).
    fn check_table(&mut self, table: &TableDef, path: &str) -> Vec<Vec<Option<i64>>> {
        if table.columns.is_empty() {
            error(
                &mut self.report,
                "table.columns",
                format!("{path}/table/columns"),
                None,
                "a table carries at least one column",
            );
        }
        for (index, column) in table.columns.iter().enumerate() {
            self.check_mm(column, &format!("{path}/table/columns/{index}"), None);
            if column.as_f64() <= 0.0 {
                error_detail(
                    &mut self.report,
                    "table.column-width",
                    format!("{path}/table/columns/{index}"),
                    None,
                    "table column widths are positive",
                    Detail::new(
                        "> 0 mm",
                        format!("{} mm", column.as_f64()),
                        "give the column a positive width",
                    ),
                );
            }
        }
        if table.rows.is_empty() {
            error(
                &mut self.report,
                "table.rows",
                format!("{path}/table/rows"),
                None,
                "a table carries at least one row",
            );
        }
        let column_count = table.columns.len();
        let mut occupied: HashSet<(usize, usize)> = HashSet::new();
        let mut widths = Vec::with_capacity(table.rows.len());
        for (row_index, row) in table.rows.iter().enumerate() {
            let row_path = format!("{path}/table/rows/{row_index}");
            if row.cells.is_empty() {
                error(
                    &mut self.report,
                    "table.row-cells",
                    &row_path,
                    None,
                    "a table row carries at least one cell",
                );
            }
            let mut column = 0usize;
            let mut row_widths = Vec::with_capacity(row.cells.len());
            for (cell_index, cell) in row.cells.iter().enumerate() {
                let cell_path = format!("{row_path}/cells/{cell_index}");
                let col_span = cell.col_span.unwrap_or(1) as usize;
                let row_span = cell.row_span.unwrap_or(1) as usize;
                if col_span == 0 {
                    error(
                        &mut self.report,
                        "table.col-span",
                        format!("{cell_path}/colSpan"),
                        None,
                        "colSpan must be at least 1",
                    );
                }
                if row_span == 0 {
                    error(
                        &mut self.report,
                        "table.row-span",
                        format!("{cell_path}/rowSpan"),
                        None,
                        "rowSpan must be at least 1",
                    );
                }
                while occupied.contains(&(row_index, column)) {
                    column += 1;
                }
                let fits = col_span > 0
                    && column
                        .checked_add(col_span)
                        .is_some_and(|end| end <= column_count);
                if !fits {
                    error_detail(
                        &mut self.report,
                        "table.overflow",
                        &cell_path,
                        None,
                        "the cell does not fit in the remaining row columns",
                        Detail::new(
                            format!("a span ending at or before column {column_count}"),
                            format!("start {column}, span {col_span}"),
                            "reduce the span or add columns",
                        ),
                    );
                    row_widths.push(None);
                    continue;
                }
                let cell_width_um: i64 = table.columns[column..column + col_span]
                    .iter()
                    .map(|mm| units::mm_to_um(mm.as_f64()))
                    .sum();
                let (pad_left, pad_right) = cell_padding_um(cell);
                let content_width = cell_width_um - pad_left - pad_right;
                if content_width < 0 {
                    error_detail(
                        &mut self.report,
                        "table.cell-width",
                        &cell_path,
                        None,
                        "the cell padding exceeds the cell width",
                        Detail::new(
                            ">= 0",
                            um_text(content_width),
                            "reduce the padding or widen the columns",
                        ),
                    );
                }
                row_widths.push(Some(content_width));
                self.check_style(None, cell.style_hints.as_ref(), &cell_path, None);
                for (child_index, child) in cell.children.iter().enumerate() {
                    if !is_table_leaf_kind(child.kind) {
                        error(
                            &mut self.report,
                            "table.cell-kind",
                            format!("{cell_path}/children/{child_index}"),
                            Some(child.id.as_str()),
                            "table cells carry leaf content (text/field/image/checkbox/barcode)",
                        );
                    }
                }
                let row_end = row_index.saturating_add(row_span);
                if row_end > table.rows.len() {
                    error_detail(
                        &mut self.report,
                        "table.row-span-overflow",
                        &cell_path,
                        None,
                        "the row span extends past the last table row",
                        Detail::new(
                            format!("row + rowSpan <= {}", table.rows.len()),
                            format!("row {} + rowSpan {row_span}", row_index + 1),
                            "reduce the row span or add rows",
                        ),
                    );
                }
                // Clamp the occupancy walk: an oversized span is already a
                // finding, and a hostile value must not drive the loop.
                let row_limit = row_span.min(table.rows.len().saturating_sub(row_index));
                for delta_row in 0..row_limit {
                    for delta_col in 0..col_span {
                        let position = (row_index + delta_row, column + delta_col);
                        if !occupied.insert(position) {
                            error(
                                &mut self.report,
                                "table.cell-collision",
                                &cell_path,
                                None,
                                "the cell collides with another cell's span",
                            );
                        }
                    }
                }
                column += col_span;
            }
            widths.push(row_widths);
        }
        widths
    }

    fn check_expr(&mut self, expr: &Expr, path: &str, node_id: Option<&str>) {
        if expr.source.trim().is_empty() {
            error(
                &mut self.report,
                "expr.empty",
                format!("{path}/source"),
                node_id,
                "an expression script must not be empty",
            );
        }
        if expr.lang != "rhai" {
            warning(
                &mut self.report,
                "expr.unknown-lang",
                format!("{path}/lang"),
                node_id,
                format!(
                    "expression engine {:?} is not known to this version; the reader reports `enum.unsupported` and the render fails",
                    expr.lang
                ),
            );
        }
    }

    fn check_mm(&mut self, value: &Mm, path: &str, node_id: Option<&str>) {
        self.check_quantum(value.as_number(), path, node_id);
    }

    fn check_mm_signed(&mut self, value: &MmSigned, path: &str, node_id: Option<&str>) {
        self.check_quantum(value.as_number(), path, node_id);
    }

    fn check_mm_f64(&mut self, value: f64, path: &str, node_id: Option<&str>) {
        if value < 0.0 {
            error_detail(
                &mut self.report,
                "mm.negative",
                path,
                node_id,
                "a millimetre length must not be negative",
                Detail::new(">= 0", value.to_string(), "use a non-negative length"),
            );
            return;
        }
        if !micrometre_exact_f64(value) {
            error_detail(
                &mut self.report,
                "mm.precision",
                path,
                node_id,
                "the value is not on the micrometre quantum (3 decimals)",
                Detail::new(
                    "a multiple of 0.001 mm",
                    value.to_string(),
                    "round the value to 3 decimals",
                ),
            );
        }
    }

    fn check_quantum(&mut self, number: &serde_json::Number, path: &str, node_id: Option<&str>) {
        let text = number.to_string();
        if !micrometre_exact(&text) {
            error_detail(
                &mut self.report,
                "mm.precision",
                path,
                node_id,
                "the value is not on the micrometre quantum (3 decimals)",
                Detail::new(
                    "a multiple of 0.001 mm",
                    text,
                    "round the value to 3 decimals",
                ),
            );
        }
    }
}

/// Resolves a `fields[].modelPath` (dot segments, first = root name) to the
/// model leaf it names (D019). Public so the runtime/exporter requiredness
/// rule (D018 / CE5) uses the same resolution the validator does.
pub fn model_path_target<'a>(
    model: &'a DataModel,
    segments: &[&str],
) -> Result<&'a ModelNode, String> {
    let mut current = &model.root;
    for segment in &segments[1..] {
        let next = match current.kind {
            ModelKind::Object => current
                .children
                .iter()
                .flatten()
                .find(|child| child.name == *segment),
            ModelKind::Array => current
                .item
                .as_deref()
                .filter(|item| item.kind == ModelKind::Object)
                .and_then(|item| {
                    item.children
                        .iter()
                        .flatten()
                        .find(|child| child.name == *segment)
                }),
            _ => None,
        };
        match next {
            Some(node) => current = node,
            None => {
                return Err(format!(
                    "segment {segment:?} does not resolve under model node {:?}",
                    current.name
                ));
            }
        }
    }
    Ok(current)
}

fn is_scalar(value: &Value) -> bool {
    matches!(value, Value::String(_) | Value::Number(_) | Value::Bool(_))
}

fn total_kind_known(kind: &TotalKind) -> bool {
    !matches!(kind, TotalKind::Other(_))
}

fn total_needs_field(kind: &TotalKind) -> bool {
    matches!(
        kind,
        TotalKind::Sum
            | TotalKind::CountDistinct
            | TotalKind::Avg
            | TotalKind::Min
            | TotalKind::Max
            | TotalKind::StDev
            | TotalKind::StDevP
            | TotalKind::Var
            | TotalKind::VarP
            | TotalKind::RunningValue
    )
}

fn is_occurrence_id(value: &str) -> bool {
    value.len() == 16
        && value
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn micrometre_exact_f64(value: f64) -> bool {
    let scaled = value * 1000.0;
    (scaled - scaled.round()).abs() <= 1e-6
}

/// `true` when the JSON number text is an exact multiple of 0.001 mm.
///
/// The check works on the decimal text (serde_json `arbitrary_precision`), not
/// on `f64`: `1.2300` is exact, `0.0001` and `1.2e-4` are not.
fn micrometre_exact(text: &str) -> bool {
    let text = text.trim();
    let (mantissa, exponent) = match text.find(['e', 'E']) {
        Some(index) => match text[index + 1..].parse::<i32>() {
            Ok(exponent) => (&text[..index], exponent),
            Err(_) => return false,
        },
        None => (text, 0),
    };
    let mantissa = mantissa.trim_start_matches(['-', '+']);
    let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits: String = format!("{integer}{fraction}")
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        return false;
    }
    let mut exponent = exponent - fraction.len() as i32;
    while digits.ends_with('0') {
        digits.pop();
        exponent += 1;
    }
    if digits.is_empty() {
        return true; // zero
    }
    exponent + 3 >= 0
}

/// Validates the v2 document and returns every error and warning.
pub fn validate(ir: &ProjectIr) -> ValidationReport {
    Validator::new().run(ir)
}

/// The convenience hard-error view over [`validate`].
pub fn validate_errors(ir: &ProjectIr) -> Result<(), Vec<Finding>> {
    let report = validate(ir);
    if report.errors.is_empty() {
        Ok(())
    } else {
        Err(report.errors)
    }
}

#[cfg(test)]
mod tests {
    use super::{micrometre_exact, micrometre_exact_f64};

    #[test]
    fn quantum_text_accepts_exact_values_and_rejects_sub_micrometre() {
        for exact in [
            "0", "1", "1.2", "1.23", "1.230", "1.0000", "0.001", "1e-3", "1.0e3",
        ] {
            assert!(micrometre_exact(exact), "{exact:?} must be exact");
        }
        for inexact in ["0.0001", "1.2345", "1e-4", "1.2e-4", "-0.0001"] {
            assert!(!micrometre_exact(inexact), "{inexact:?} must be rejected");
        }
    }

    #[test]
    fn quantum_f64_tolerates_binary_noise_but_not_real_sub_micrometre() {
        assert!(micrometre_exact_f64(0.1));
        assert!(micrometre_exact_f64(1.23));
        assert!(!micrometre_exact_f64(0.0001));
        assert!(!micrometre_exact_f64(1.2345));
    }
}
