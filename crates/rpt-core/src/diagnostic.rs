//! The shared diagnostic contract (D018 / CE5).
//!
//! One typed shape for every runtime, exporter and designer signal: a stable
//! `code`, a `severity`, the `nodeId` and IR `path` it points at (when known),
//! the binding `fieldPath` (when the signal is about a value), and a message.
//! The same shape serializes over the wasm boundary and the `@rpt-studio/runtime`
//! package, so a host reads one list of diagnostics for every surface.
//!
//! Distinction the contract enforces (D018):
//! - an **unsupported construct** is an `error` — the render/export fails, it
//!   never substitutes a placeholder;
//! - a **missing optional value** is a `warning` (`value.missing`) and renders
//!   an explicit empty value;
//! - a **missing required value** is an `error` (`value.required`).
//!
//! The data model declares requiredness (`dataSources[].model` + `fields[].
//! modelPath`, D019): a non-nullable leaf is required, a `nullable: true` leaf
//! is optional. A binding without a model declaration has no declared
//! requirement and is optional.

use serde::{Deserialize, Serialize};

/// `error` fails the render/export; `warning` is reported and the document
/// still renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

/// One structured runtime/exporter/designer diagnostic (D018 / CE5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    /// Stable diagnostic id (see the code table in `docs/RUNTIME.md`).
    pub code: String,
    pub severity: DiagnosticSeverity,
    /// The IR node the diagnostic points at (empty when not node-scoped;
    /// omitted from the JSON shape).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub node_id: String,
    /// The IR path of the construct, e.g. `/document/children/3/data/fieldPath`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The bindable data path, when the diagnostic is about a value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_path: Option<String>,
    pub message: String,
}

impl Diagnostic {
    /// A construct/evaluation failure: the render or export fails.
    pub fn error(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            severity: DiagnosticSeverity::Error,
            node_id: String::new(),
            path: None,
            field_path: None,
            message: message.into(),
        }
    }

    /// A reported degradation that still renders (missing optional value,
    /// layout overflow, a reader-tolerated additive property).
    pub fn warning(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            severity: DiagnosticSeverity::Warning,
            node_id: String::new(),
            path: None,
            field_path: None,
            message: message.into(),
        }
    }

    /// Attaches the node id.
    pub fn at_node(mut self, node_id: impl Into<String>) -> Self {
        self.node_id = node_id.into();
        self
    }

    /// Attaches the IR path.
    pub fn at_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Attaches the bindable data path.
    pub fn at_field(mut self, field_path: impl Into<String>) -> Self {
        self.field_path = Some(field_path.into());
        self
    }

    pub fn is_error(&self) -> bool {
        self.severity == DiagnosticSeverity::Error
    }

    pub fn is_warning(&self) -> bool {
        self.severity == DiagnosticSeverity::Warning
    }
}

/// The stable diagnostic codes (D018 / CE5). Codes are part of the public
/// contract: hosts match on them, so they never change meaning.
pub mod codes {
    // ---- warnings ---------------------------------------------------------
    /// Optional value absent: the empty value renders.
    pub const VALUE_MISSING: &str = "value.missing";
    /// A reader-tolerated unknown additive property was ignored.
    pub const PROPERTY_UNKNOWN: &str = "property.unknown";
    /// An unknown inert role (provenance metadata) was ignored.
    pub const ROLE_UNKNOWN: &str = "role.unknown";
    /// PDF-only: characters with no WinAnsi byte render as `?`.
    pub const PDF_GLYPHS: &str = "pdf.glyphs";
    /// Positioned content extends past its box/page (real geometry kept).
    pub const LAYOUT_OVERFLOW: &str = "layout.overflow";
    /// A table row/span does not fit one page body (placed whole, clipped).
    pub const TABLE_OVERFLOW: &str = "table.overflow";
    /// `computeTotals` cannot resolve a page/group bucket (engine-call
    /// limitation; the runtime render itself fails such a node).
    pub const TOTAL_UNRESOLVED: &str = "total.unresolved";
    /// The source declared a chart placement with no definition: the node
    /// renders an explicit empty chart (bare axes), never a fabricated one.
    pub const CHART_EMPTY: &str = "chart.empty";

    // ---- errors -----------------------------------------------------------
    /// The template could not be loaded.
    pub const TEMPLATE_INVALID: &str = "template.invalid";
    /// The template's `schemaVersion` is not supported.
    pub const TEMPLATE_VERSION: &str = "template.version";
    /// An unknown enum value from a newer producer drives execution.
    pub const ENUM_UNSUPPORTED: &str = "enum.unsupported";
    /// A field node carries no binding (no fieldPath, no expression).
    pub const FIELD_UNBOUND: &str = "field.unbound";
    /// The exporter cannot map a field path to the target's expression.
    pub const FIELD_UNMAPPED: &str = "field.unmapped";
    /// A required value (declared by the data model) is absent.
    pub const VALUE_REQUIRED: &str = "value.required";
    /// A conditional node carries no `conditions` entry.
    pub const CONDITION_UNBOUND: &str = "condition.unbound";
    /// A conditional uses an operator this consumer cannot execute.
    pub const CONDITION_OPERATOR: &str = "condition.operator";
    /// A repeat carries no collection path.
    pub const REPEAT_COLLECTION: &str = "repeat.collection";
    /// The repeat's collection is absent or not an array.
    pub const REPEAT_SOURCE: &str = "repeat.source";
    /// Checkbox binding/evaluation/value failure.
    pub const CHECKBOX_FAILED: &str = "checkbox.failed";
    /// Barcode binding/evaluation/encoding failure.
    pub const BARCODE_FAILED: &str = "barcode.failed";
    /// Crosstab row-source/aggregation failure.
    pub const CROSSTAB_FAILED: &str = "crosstab.failed";
    /// Chart row-source/aggregation failure.
    pub const CHART_FAILED: &str = "chart.failed";
    /// Gauge value failure.
    pub const GAUGE_FAILED: &str = "gauge.failed";
    /// Sparkline row-source/aggregation failure.
    pub const SPARKLINE_FAILED: &str = "sparkline.failed";
    /// Map feature/geometry failure.
    pub const MAP_FAILED: &str = "map.failed";
    /// Image asset unresolvable (no asset reference, missing bytes).
    pub const IMAGE_ASSET: &str = "image.asset";
    /// Image encoding not renderable on the surface (PDF writer boundary).
    pub const IMAGE_ENCODING: &str = "image.encoding";
    /// Data-bound image resolved to no renderable payload.
    pub const IMAGE_DATA: &str = "image.data";
    /// A visibility guard could not be evaluated.
    pub const VISIBILITY_FAILED: &str = "visibility.failed";
    /// A conditional-style rule could not be evaluated (PR5): the rule is
    /// skipped (the next one is tried, the base style stays).
    pub const STYLE_WHEN_FAILED: &str = "styleWhen.failed";
    /// A period group's key value is not an ISO date (PR5): the row keeps the
    /// raw key and the warning names the group.
    pub const GROUP_PERIOD: &str = "group.period";
    /// An expression script failed to compile/evaluate.
    pub const EXPR_FAILED: &str = "expr.failed";
    /// A row filter script failed to evaluate.
    pub const FILTER_FAILED: &str = "filter.failed";
    /// A first-class variable script failed or never resolved.
    pub const VARIABLE_FAILED: &str = "variable.failed";
    /// A total display node could not resolve its bucket.
    pub const TOTAL_FAILED: &str = "total.failed";
    /// Groups reach a consumer that cannot execute them (nested repeat).
    pub const GROUPS_UNSUPPORTED: &str = "groups.unsupported";
    /// A container child sits inside a table cell (cells carry leaf content).
    pub const TABLE_CELL: &str = "table.cell";
    /// The exporter id is unknown.
    pub const EXPORT_UNKNOWN: &str = "export.unknown";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_serialize_camel_case_and_skip_absent_fields() {
        let diagnostic = Diagnostic::error(codes::VALUE_REQUIRED, "missing")
            .at_node("line-qty")
            .at_path("/document/children/1/data/fieldPath")
            .at_field("item.qty");
        let json = serde_json::to_value(&diagnostic).expect("serializable");
        assert_eq!(json["code"], "value.required");
        assert_eq!(json["severity"], "error");
        assert_eq!(json["nodeId"], "line-qty");
        assert_eq!(json["path"], "/document/children/1/data/fieldPath");
        assert_eq!(json["fieldPath"], "item.qty");

        let warning = Diagnostic::warning(codes::VALUE_MISSING, "absent");
        let json = serde_json::to_value(&warning).expect("serializable");
        assert_eq!(json["severity"], "warning");
        assert!(json.get("nodeId").is_none());
        assert!(json.get("fieldPath").is_none());
    }
}
