//! The v2 document model (`docs/formats/ir-schema-v2.json`).
//!
//! This module is the **canonical** in-memory shape of `schemaVersion "2"`:
//! the semantic reshape of D015 where the v0/v1 registries are inlined on the
//! node (`data`, `repeat`, `condition`, `hideWhen`, `totalId`). The legacy
//! types stay at the crate root for the readers that still speak `"0"`/`"1"`;
//! [`super::migrate`] turns a validated legacy document into this model.
//!
//! Closed structs (style/run grammar, leaf defs) deny unknown keys; the
//! document structs tolerate additive unknown properties with a
//! `property.unknown` reader warning, and the `*_strict` readers reject them.
//! Producers write the schema shape (`additionalProperties: false`) and always
//! emit `$schema`, `layout`, `dataSources`, `totals`, `losses` and `decisions`
//! (rpts-v2 §4).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::{
    ConditionOperator, CustomSize, Expr, Frame, Layout, LossDecision, LossEntry, Margins, Mm,
    NodeId, NodeKind, NodeStyle, PageSize, PresetSize, SortDir, TextRun, TotalKind, TotalScope,
    check_format_pattern,
};

/// The only `schemaVersion` this producer writes (rpts-v2 §3).
pub const SCHEMA_VERSION: &str = "2";
/// Canonical schema URL written by producers (`$schema`, informational).
pub const SCHEMA_URL: &str =
    "https://raw.githubusercontent.com/fatterdev/rpt-studio/main/docs/formats/ir-schema-v2.json";
/// Versions the v2 reader accepts: legacy `"0"`/`"1"` migrate in memory.
pub const SUPPORTED_READ_VERSIONS: [&str; 3] = ["0", "1", "2"];

// ---------------------------------------------------------------------------
// Open enums - additive values degrade to the documented fallback (rpts-v2 §3), so they
// deserialize into `Other` instead of failing the read. Validation reports
// them as warnings; consumers apply the documented fallback.
// ---------------------------------------------------------------------------

macro_rules! open_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$vmeta:meta])*
                $variant:ident => $text:literal
            ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        $vis enum $name {
            $(
                $(#[$vmeta])*
                $variant,
            )+
            /// A value from a newer producer: preserved, degraded to the documented fallback.
            Other(String),
        }

        impl $name {
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $text,)+
                    Self::Other(value) => value,
                }
            }

            /// `false` for a value this version does not know.
            pub fn is_known(&self) -> bool {
                !matches!(self, Self::Other(_))
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = String::deserialize(deserializer)?;
                Ok(match value.as_str() {
                    $($text => Self::$variant,)+
                    other => Self::Other(other.to_string()),
                })
            }
        }
    };
}

open_enum! {
    /// `fields[].type` (rpts-v2 §9). Unknown types degrade like `string`.
    pub enum FieldType {
        String => "string",
        Number => "number",
        Date => "date",
        Boolean => "boolean",
    }
}

open_enum! {
    /// `fields[].format.kind` (the closed token grammar classes).
    pub enum FormatKind {
        Number => "number",
        Date => "date",
        Boolean => "boolean",
    }
}

open_enum! {
    /// Section role (rpts-v2 §6). `pageHeader`/`pageFooter` are behavioral;
    /// every other value is inert provenance. Unknown roles are inert too.
    pub enum Role {
        PageHeader => "pageHeader",
        PageFooter => "pageFooter",
        ReportHeader => "reportHeader",
        ReportFooter => "reportFooter",
        GroupHeader => "groupHeader",
        GroupFooter => "groupFooter",
        Detail => "detail",
    }
}

impl Role {
    /// Only the two page stamps have evaluation semantics.
    pub fn is_behavioral(&self) -> bool {
        matches!(self, Self::PageHeader | Self::PageFooter)
    }
}

open_enum! {
    /// `behavior.overflow` (rpts-v2 §8). Unknown values use `wrap`.
    #[derive(Default)]
    pub enum Overflow {
        #[default]
        Wrap => "wrap",
        Truncate => "truncate",
    }
}

open_enum! {
    /// `behavior.anchor` (rpts-v2 §8). Unknown values use `float`.
    #[derive(Default)]
    pub enum Anchor {
        #[default]
        Float => "float",
        Fixed => "fixed",
    }
}

open_enum! {
    /// `image.fit` — the CSS `object-fit` vocabulary (rpts-v2 §5.6).
    #[derive(Default)]
    pub enum ImageFit {
        #[default]
        Contain => "contain",
        Cover => "cover",
        Fill => "fill",
    }
}

open_enum! {
    /// The closed barcode symbologies (v1 semantics unchanged). Unknown
    /// values that drive execution are rejected by the reader (`enum.unsupported`).
    pub enum BarcodeSymbology {
        Code128 => "code128",
        Code39 => "code39",
        Ean13 => "ean13",
        Qr => "qr",
    }
}

open_enum! {
    /// The closed chart kinds (v1 semantics unchanged). Unknown kinds degrade
    /// to the documented fallback at render time.
    pub enum ChartKind {
        Bar => "bar",
        Line => "line",
        Pie => "pie",
    }
}

// ---------------------------------------------------------------------------
// Top level
// ---------------------------------------------------------------------------

/// A v2 document: the reportset manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIr {
    /// Informational schema URL. Readers ignore the value; writers always emit
    /// one (the stored value when present, the canonical URL otherwise).
    #[serde(rename = "$schema", default, serialize_with = "serialize_schema_url")]
    pub schema: Option<String>,
    #[serde(
        deserialize_with = "deserialize_schema_version",
        serialize_with = "serialize_schema_version"
    )]
    pub schema_version: String,
    /// Explicit placement model (v2 decouples it from `schemaVersion`).
    #[serde(default)]
    pub layout: Layout,
    pub meta: Meta,
    pub page_setup: PageSetup,
    /// Declarative, inert data contract (never executed, D006/D010).
    #[serde(default)]
    pub data_sources: Vec<DataSource>,
    pub fields: Vec<Field>,
    pub document: Node,
    #[serde(default)]
    pub totals: Vec<TotalDef>,
    /// First-class report/group/row variables (D018 / CE3, docs/FORMAT.md
    /// §Variables): every declaration is executable, used or not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<VariableDef>,
    #[serde(default)]
    pub losses: Vec<LossEntry>,
    #[serde(default)]
    pub decisions: Vec<LossDecision>,
}

fn serialize_schema_url<S: Serializer>(
    value: &Option<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(value.as_deref().unwrap_or(SCHEMA_URL))
}

fn deserialize_schema_version<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = String::deserialize(d)?;
    if value != SCHEMA_VERSION {
        return Err(serde::de::Error::custom(format!(
            "unsupported schemaVersion {value:?} for the v2 model; expected \"2\" \
             (legacy \"0\"/\"1\" documents migrate through `v2::from_json_*`)"
        )));
    }
    Ok(value)
}

fn serialize_schema_version<S: Serializer>(
    value: &String,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if value != SCHEMA_VERSION {
        return Err(serde::ser::Error::custom(format!(
            "the v2 model writes schemaVersion {SCHEMA_VERSION:?}, not {value:?}"
        )));
    }
    serializer.serialize_str(value)
}

/// `meta` (rpts-v2 §4): the human/AI-facing report identity. `version`,
/// `author` and `importer` are never fabricated by migration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub importer: Option<String>,
}

/// `pageSetup` (rpts-v2 §4): millimetres everywhere; `columns` and `grid` are
/// positioned-only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageSetup {
    pub size: PageSize,
    pub margins: Margins,
    /// Paginator columns (positioned-only, down-then-across).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<u32>,
    /// The AI-facing X-axis grid (positioned-only, rpts-v2 §7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<Grid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running_header: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running_footer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_page_numbers: Option<bool>,
}

/// `pageSetup.grid` (rpts-v2 §7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grid {
    pub columns: u32,
}

/// The model contract version this producer writes (`model.version`, D019).
pub const MODEL_VERSION: u32 = 1;
/// The legacy-adapter bridge for data-bound images (D018 / CE3): the adapted
/// v1 node carries `asset_id = "<prefix><data path>"` because the frozen v1
/// model has no dynamic image slot. The runtime resolves the remainder per
/// placement; exporters never see it (they read the v2 `image.path`).
pub const IMAGE_DATA_PATH_PREFIX: &str = "data-path:";
/// The maximum model nesting depth; the root sits at depth 1 (rpts-v2 §9.1).
pub const MODEL_MAX_DEPTH: usize = 32;

/// The neutral data model of one source (`dataSources[].model`, D019): the
/// declared shape of the data, never values. It opens no connection and
/// executes no query (D006/D010 unchanged); it is optional and absent by
/// default, so files without a model read and write exactly as before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataModel {
    /// The model contract version (this version writes `1`).
    #[serde(default = "default_model_version")]
    pub version: u32,
    pub root: ModelNode,
}

fn default_model_version() -> u32 {
    MODEL_VERSION
}

/// One node of a [`DataModel`] (rpts-v2 §9.1): a named segment with a closed
/// kind. `object` carries `children`; `array` carries its `item`; leaves
/// (`string`/`number`/`date`/`boolean`/`mixed`) carry neither.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelNode {
    /// The segment name (`^[A-Za-z_@][A-Za-z0-9_@-]*$`, or `#text` for XML
    /// element text). Unique among its siblings; never contains `.`.
    pub name: String,
    pub kind: ModelKind,
    /// Human/AI-facing label (designer trees, field suggestions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The leaf value may be null/absent (leaves only, §9.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nullable: Option<bool>,
    /// Free-form provenance (JSON Pointer or XPath of the source construct).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    /// `object` only: the named members (non-empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<ModelNode>>,
    /// `array` only: the element shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<Box<ModelNode>>,
}

/// The closed model-kind set (rpts-v2 §9.1, model version 1). Unlike the
/// additive enums above, an unknown value is a hard read error: a consumer
/// that guessed the kind would misbind data silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModelKind {
    Object,
    Array,
    String,
    Number,
    Date,
    Boolean,
    Mixed,
}

impl ModelKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Array => "array",
            Self::String => "string",
            Self::Number => "number",
            Self::Date => "date",
            Self::Boolean => "boolean",
            Self::Mixed => "mixed",
        }
    }

    /// A kind a `fields[].modelPath` may bind: every kind except `object` and
    /// `array` (`mixed` accepts any field type).
    pub fn is_leaf(&self) -> bool {
        !matches!(self, Self::Object | Self::Array)
    }

    /// The exact-kind rule of §9.1: `mixed` accepts every field type, every
    /// other leaf kind accepts only the matching `fields[].type`.
    pub fn accepts(&self, field: &FieldType) -> bool {
        match self {
            Self::Mixed => true,
            Self::String => *field == FieldType::String,
            Self::Number => *field == FieldType::Number,
            Self::Date => *field == FieldType::Date,
            Self::Boolean => *field == FieldType::Boolean,
            Self::Object | Self::Array => false,
        }
    }
}

impl Serialize for ModelKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ModelKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "object" => Ok(Self::Object),
            "array" => Ok(Self::Array),
            "string" => Ok(Self::String),
            "number" => Ok(Self::Number),
            "date" => Ok(Self::Date),
            "boolean" => Ok(Self::Boolean),
            "mixed" => Ok(Self::Mixed),
            other => Err(serde::de::Error::custom(format!(
                "unknown model kind {other:?}; expected one of \
                 object|array|string|number|date|boolean|mixed"
            ))),
        }
    }
}

/// `true` for a model segment name: `^[A-Za-z_@][A-Za-z0-9_@-]*$`, or the
/// reserved XML element-text segment `#text` (rpts-v2 §9.1).
pub fn is_model_name(value: &str) -> bool {
    if value == "#text" {
        return true;
    }
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' || first == '@' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '@' || c == '-')
}

/// A declarative data source (`dataSources[]`, rpts-v2 §9): documentation,
/// never executed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSource {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// The neutral, inert data model (D019, §9.1). Absent = no model; old
    /// readers ignore the key (additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<DataModel>,
    /// Project-scoped model reference (D021, §9.1): a model id matching
    /// `^[A-Za-z0-9_-]+$` that resolves to
    /// `<project-root>/<data.model_dir>/<modelRef>.model.json`. Mutually
    /// exclusive with inline `model` (`model.refInlineConflict`); the host
    /// materializes the referenced model before validation. Additive optional
    /// property: absent = no project reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_ref: Option<String>,
}

/// The evaluation scope of a [`VariableDef`] (docs/FORMAT.md §Variables).
/// A closed set: an unknown scope would silently pick an evaluation point,
/// so it is a hard read error (the `ModelKind` rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VariableScope {
    /// One value per render, evaluated before the first placement.
    Report,
    /// One value per group instance; `resetOn` names the group key path.
    Group,
    /// One value per placed row; `resetOn` names the repeat alias/head.
    Row,
}

/// One first-class variable (D018 / CE3, docs/FORMAT.md §Variables): a named,
/// executable value with an explicit instance scope. The expression is a
/// lowered Rhai script; a usage lowers to `variable("id")`, so the definition
/// stays the single evaluation point. Unused definitions still execute.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VariableDef {
    /// `^[A-Za-z0-9_-]+$`, unique across `variables[]`.
    pub id: String,
    /// The source declaration name (informational; non-empty).
    pub name: String,
    /// The lowered value script (`lang: "rhai"`).
    pub expr: Expr,
    pub scope: VariableScope,
    /// Declared fallback when the script fails (never invented).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial: Option<Value>,
    /// `group`: a `groups[].keyPath`; `row`: a repeat alias or collection
    /// head. Required by those scopes, absent for `report`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_on: Option<String>,
}

/// A declared data path (`fields[]`, rpts-v2 §9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub path: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// References `dataSources[].id` (validated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    /// Absolute path of the bound leaf inside the source's model (D019, §9.1):
    /// dot-separated segments (`order.lines.sku`), `@attr`/`#text` included.
    /// Requires `sourceId`; validated only when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FieldFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multi: Option<bool>,
}

/// `fields[].format` (closed token grammar, v1 semantics). The two
/// presentation flags are the PR4 extension: `suppressIfZero` renders the empty
/// string for a zero magnitude, `reverseSign` flips the displayed sign.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldFormat {
    pub kind: FormatKind,
    pub pattern: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub suppress_if_zero: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverse_sign: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl FieldFormat {
    /// A format without presentation flags (the v1-compatible shape).
    pub fn new(kind: FormatKind, pattern: impl Into<String>) -> Self {
        Self {
            kind,
            pattern: pattern.into(),
            suppress_if_zero: false,
            reverse_sign: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Nodes
// ---------------------------------------------------------------------------

/// A v2 document node (rpts-v2 §5). One node = one place to read and patch:
/// the data source, repeat spec, condition, visibility guard and total display
/// are inlined here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    /// Human/AI-facing display name (outlines, semantic views, props panel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Free annotation channel (typically AI-to-AI editing guidance).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<Vec<TextRun>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Node>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_hints: Option<NodeStyle>,
    /// Positioned placement box (required on every positioned node).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
    /// Grid intent, coherent with `frame.x`/`frame.width` (rpts-v2 §7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_ref: Option<GridRef>,
    /// Section role (positioned sections only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Explicit placement behavior (positioned only; defaults = v1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behavior: Option<Behavior>,
    /// Visibility guard with suppress semantics. `Some(None)` is the explicit
    /// `hideWhen: null` marker (unlowered guard → the node stays hidden);
    /// `None` means the property is absent (always visible).
    #[serde(
        default,
        deserialize_with = "deserialize_hide_when",
        skip_serializing_if = "Option::is_none"
    )]
    pub hide_when: Option<Option<Expr>>,
    /// Conditional styles (PR5, docs/FORMAT.md §Conditional styles): ordered
    /// `{ condition, style }` rules; the first rule whose condition evaluates
    /// truthy overlays its style on `styleHints`. Absent = no conditional style.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub style_when: Vec<StyleWhenRule>,
    /// The node's data source (`field`/`checkbox`/`barcode`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<NodeData>,
    /// `field` only: the node displays this total (and carries no `data`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<RepeatSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<ConditionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<TableDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkbox: Option<crate::CheckboxDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub barcode: Option<BarcodeDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crosstab: Option<crate::CrosstabDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<ChartDef>,
    /// Gauge leaf (D018 / CE3, docs/FORMAT.md §Gauge).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gauge: Option<GaugeDef>,
    /// Sparkline leaf (D018 / CE3, docs/FORMAT.md §Sparkline).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sparkline: Option<SparklineDef>,
    /// Map leaf (D018 / CE3, docs/FORMAT.md §Map).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<MapDef>,
}

fn deserialize_hide_when<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<Expr>>, D::Error> {
    // The field is present here (serde's `default` covers absence): JSON null
    // becomes the inner `None`, the explicit unlowered-guard marker.
    Ok(Some(Option::<Expr>::deserialize(deserializer)?))
}

impl Node {
    /// A node with the given kind and no payload.
    pub fn new(id: impl AsRef<str>, kind: NodeKind) -> Result<Self, crate::IrError> {
        Ok(Self {
            id: NodeId::new(id.as_ref())?,
            kind,
            label: None,
            notes: None,
            text: None,
            runs: None,
            children: None,
            style_hints: None,
            frame: None,
            grid_ref: None,
            role: None,
            behavior: None,
            hide_when: None,
            style_when: Vec::new(),
            data: None,
            total_id: None,
            repeat: None,
            condition: None,
            image: None,
            table: None,
            checkbox: None,
            barcode: None,
            crosstab: None,
            chart: None,
            gauge: None,
            sparkline: None,
            map: None,
        })
    }

    pub fn section(id: impl AsRef<str>, children: Vec<Node>) -> Result<Self, crate::IrError> {
        Ok(Self::new(id, NodeKind::Section)?.with_children(children))
    }

    pub fn text(id: impl AsRef<str>, text: impl Into<String>) -> Result<Self, crate::IrError> {
        Ok(Self::new(id, NodeKind::Text)?.with_text(text))
    }

    pub fn field(id: impl AsRef<str>) -> Result<Self, crate::IrError> {
        Self::new(id, NodeKind::Field)
    }

    pub fn repeat(id: impl AsRef<str>, children: Vec<Node>) -> Result<Self, crate::IrError> {
        Ok(Self::new(id, NodeKind::Repeat)?.with_children(children))
    }

    pub fn conditional(id: impl AsRef<str>, children: Vec<Node>) -> Result<Self, crate::IrError> {
        Ok(Self::new(id, NodeKind::Conditional)?.with_children(children))
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_notes(mut self, notes: impl Into<String>) -> Self {
        self.notes = Some(notes.into());
        self
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self.runs = None;
        self
    }

    pub fn with_runs(mut self, runs: Vec<TextRun>) -> Self {
        self.runs = Some(runs);
        self.text = None;
        self
    }

    pub fn with_children(mut self, children: Vec<Node>) -> Self {
        self.children = Some(children);
        self
    }

    pub fn with_style(mut self, style: NodeStyle) -> Self {
        self.style_hints = style.into_option();
        self
    }

    pub fn with_frame(mut self, frame: Frame) -> Self {
        self.frame = Some(frame);
        self
    }

    pub fn with_grid_ref(mut self, grid_ref: GridRef) -> Self {
        self.grid_ref = Some(grid_ref);
        self
    }

    pub fn with_role(mut self, role: Role) -> Self {
        self.role = Some(role);
        self
    }

    pub fn with_behavior(mut self, behavior: Behavior) -> Self {
        self.behavior = Some(behavior);
        self
    }

    /// Attaches a visibility guard; `None` is the explicit `hideWhen: null`
    /// (unlowered guard, node hidden). To remove a guard, use [`Self::visible`].
    pub fn with_hide_when(mut self, guard: Option<Expr>) -> Self {
        self.hide_when = Some(guard);
        self
    }

    /// No visibility guard at all (always visible).
    pub fn visible(mut self) -> Self {
        self.hide_when = None;
        self
    }

    pub fn with_data_field(mut self, field_path: impl Into<String>) -> Self {
        self.data = Some(NodeData {
            field_path: Some(field_path.into()),
            expr: None,
        });
        self
    }

    pub fn with_data_expr(mut self, expr: Expr) -> Self {
        self.data = Some(NodeData {
            field_path: None,
            expr: Some(expr),
        });
        self
    }

    pub fn with_total(mut self, total_id: impl Into<String>) -> Self {
        self.total_id = Some(total_id.into());
        self
    }

    pub fn with_repeat(mut self, repeat: RepeatSpec) -> Self {
        self.repeat = Some(repeat);
        self
    }

    pub fn with_condition(mut self, condition: ConditionSpec) -> Self {
        self.condition = Some(condition);
        self
    }

    pub fn with_image(mut self, image: ImageSpec) -> Self {
        self.image = Some(image);
        self
    }

    pub fn with_table(mut self, table: TableDef) -> Self {
        self.table = Some(table);
        self
    }

    /// The direct child subtrees of this node for **rendering**: `children`
    /// plus table cell subtrees. Group bands are not in the document tree —
    /// they are placed by the repeat walk (use [`Self::band_subtrees`]).
    pub fn child_subtrees(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().flatten().chain(
            self.table
                .iter()
                .flat_map(|t| t.rows.iter())
                .flat_map(|r| &r.cells)
                .flat_map(|c| &c.children),
        )
    }

    /// The group-band subtrees attached to this node's `repeat` (repeat nodes
    /// only; empty otherwise).
    pub fn band_subtrees(&self) -> impl Iterator<Item = &Node> {
        self.repeat
            .iter()
            .flat_map(|r| r.groups.iter())
            .flat_map(|g| [&g.header, &g.footer])
            .flatten()
    }

    /// Visits this node, every descendant (children, table cells, group bands)
    /// exactly once — the id/asset walk of validation and migration.
    pub fn for_each_node<'a>(&'a self, visit: &mut impl FnMut(&'a Node)) {
        visit(self);
        if let Some(children) = &self.children {
            for child in children {
                child.for_each_node(visit);
            }
        }
        if let Some(table) = &self.table {
            for row in &table.rows {
                for cell in &row.cells {
                    for child in &cell.children {
                        child.for_each_node(visit);
                    }
                }
            }
        }
        for band in self.band_subtrees() {
            band.for_each_node(visit);
        }
    }
}

/// `node.data` (rpts-v2 §5.1): `fieldPath` xor `expr`, never both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr: Option<Expr>,
}

/// One conditional-style rule (`node.styleWhen[]`, PR5, docs/FORMAT.md
/// §Conditional styles): where `condition` evaluates truthy, `style` overlays
/// the node's `styleHints`. Rules are ordered; the first match wins. The
/// condition is the same closed Rhai expression shape as `hideWhen`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StyleWhenRule {
    pub condition: Expr,
    /// The style patch; it must declare at least one property.
    pub style: NodeStyle,
}

/// `node.repeat` (rpts-v2 §5.5): the iteration source, evaluated groups and
/// the row filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepeatSpec {
    pub collection_path: String,
    pub alias: String,
    /// Ordered group levels, outermost first (evaluated by the paginator).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupDef>,
    /// Row selection: keep the row where the script is truthy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Expr>,
}

/// One repeat group level (v1 WP8 semantics, now inline).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupDef {
    pub id: String,
    pub key_path: String,
    /// Calendar-period bucketing of the key value (PR5, docs/FORMAT.md
    /// §Groups): the closed Crystal `DateCondition` subset
    /// `day | week | month | quarter | year`. The value must be an ISO date
    /// string; a source group whose key field is not a date is an import
    /// error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<GroupPeriod>,
    #[serde(default)]
    pub sort_dir: SortDir,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub repeat_header: bool,
    /// The whole group instance stays on one page where it fits (D018 / CE3,
    /// docs/FORMAT.md §Groups). A group taller than the page body still
    /// splits — a row never splits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_together: Option<bool>,
    /// At most this many instances of the group per page (0/absent =
    /// unlimited); the next instance starts a new page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_groups_per_page: Option<u32>,
    /// Every instance starts on a new page (the first one included).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_new_page: Option<bool>,
    /// The group union rule (DevExpress `GroupUnion` / Crystal repeat flag).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub union: Option<GroupUnion>,
    /// Minimum remaining page body (mm) required to open the instance on the
    /// current page; less space starts a new page (Jasper
    /// `minHeightToStartNewPage`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height_to_start_new_page: Option<Mm>,
    /// Restart the displayed page number at each instance (Jasper
    /// `isResetPageNumber`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_page_number: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<Node>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footer: Option<Node>,
}

/// The group union rule (D018 / CE3, docs/FORMAT.md §Groups).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupUnion {
    /// No union rule (the default).
    #[default]
    None,
    /// The header prints with the first detail row (keep-with-next).
    WithFirstDetail,
    /// The header reprints at the top of every page the group spans.
    OnEveryPage,
}

/// Calendar-period bucketing of a group key (PR5, docs/FORMAT.md §Groups):
/// the closed Crystal `DateCondition` subset. A period group sorts and breaks
/// on the bucket's **start date** (the canonical ISO `YYYY-MM-DD` string):
///
/// - `day`: the date itself;
/// - `week`: the week start, **Sunday** (Crystal's default first day of the
///   week; no locale database is consulted);
/// - `month`: the first of the month;
/// - `quarter`: the first day of the calendar quarter (Jan/Apr/Jul/Oct 1);
/// - `year`: Jan 1.
///
/// Dates are timezone-free: only the date component of an ISO string is read
/// (`YYYY-MM-DD`, optionally followed by `T…` or a space and a time), so a
/// value never shifts across a timezone boundary. A missing value is `null`
/// (its own group); a non-date value is kept raw by the runtime and is an
/// import-time error in the importer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupPeriod {
    Day,
    Week,
    Month,
    Quarter,
    Year,
}

impl GroupPeriod {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Quarter => "quarter",
            Self::Year => "year",
        }
    }

    /// Buckets one key value to its period-start ISO date string. `None` when
    /// the value is not a string ISO date (the caller keeps the raw value and
    /// reports `group.period`).
    pub fn bucket(&self, value: &Value) -> Option<Value> {
        let text = value.as_str()?;
        let (year, month, day) = parse_iso_date(text)?;
        let (year, month, day) = match self {
            Self::Day => (year, month, day),
            Self::Week => {
                let days = days_from_civil(year, month, day);
                // 0 = Sunday, 4 = Thursday (1970-01-01 was a Thursday).
                let week_start = days - (days + 4).rem_euclid(7);
                civil_from_days(week_start)
            }
            Self::Month => (year, month, 1),
            Self::Quarter => (year, (month - 1) / 3 * 3 + 1, 1),
            Self::Year => (year, 1, 1),
        };
        Some(Value::String(format!("{year:04}-{month:02}-{day:02}")))
    }
}

/// Parses the date component of an ISO 8601 string (`YYYY-MM-DD`, optionally
/// followed by `T`/space and a time). Rejects impossible calendar dates.
fn parse_iso_date(text: &str) -> Option<(i32, u32, u32)> {
    let bytes = text.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let digits = |slice: &[u8]| -> Option<u32> {
        let mut value = 0u32;
        for byte in slice {
            if !byte.is_ascii_digit() {
                return None;
            }
            value = value * 10 + u32::from(byte - b'0');
        }
        Some(value)
    };
    let year = digits(&bytes[0..4])? as i32;
    let month = digits(&bytes[5..7])?;
    let day = digits(&bytes[8..10])?;
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    if bytes.len() > 10 {
        let rest = &text[10..];
        if !(rest.starts_with('T') || rest.starts_with(' ')) {
            return None;
        }
    }
    Some((year, month, day))
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's civil-date algorithm).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = i64::from(year - era * 400);
    let mp = i64::from((month + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    i64::from(era) * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    (year as i32, month as u32, day as u32)
}

fn default_true() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

/// `node.condition` (rpts-v2 §5.2): the declarative conditional guard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionSpec {
    pub field_path: String,
    pub operator: ConditionOperator,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

/// `node.gridRef` (rpts-v2 §7): the AI-facing X-axis intent. `frame` stays the
/// rendering truth; validation enforces exact coherence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridRef {
    pub col: u32,
    pub span: u32,
}

/// `node.behavior` (rpts-v2 §8): explicit placement behavior. Absent keys use
/// the v1 semantics (`wrap`/`float`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Behavior {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<Overflow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
}

impl Behavior {
    /// The effective overflow (unknown additive values use the documented
    /// default, never the raw string).
    pub fn overflow(&self) -> Overflow {
        match &self.overflow {
            Some(value) if value.is_known() => value.clone(),
            _ => Overflow::Wrap,
        }
    }

    /// The effective anchor (unknown additive values use the documented
    /// default).
    pub fn anchor(&self) -> Anchor {
        match &self.anchor {
            Some(value) if value.is_known() => value.clone(),
            _ => Anchor::Float,
        }
    }
}

/// `node.image` (rpts-v2 §5.6): a relative path or a `data:` URI — or, since
/// CE3, a **data path** whose per-row value is a `data:` URI/base64 image
/// payload (a blob field). Exactly one of `source`/`path`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Dynamic source: the data path resolving to the image value per row
    /// (docs/FORMAT.md §Images). The value is a `data:` URI, base64 text or
    /// raw image bytes (the runtime sniffs the media type).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<ImageFit>,
}

impl ImageSpec {
    /// The effective fit (unknown additive values use the documented default).
    pub fn fit(&self) -> ImageFit {
        match &self.fit {
            Some(value) if value.is_known() => value.clone(),
            _ => ImageFit::Contain,
        }
    }
}

/// `node.table` (v1 WP9 semantics; cell subtrees are full v2 nodes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableDef {
    /// Column widths in mm (all positive).
    pub columns: Vec<Mm>,
    pub rows: Vec<TableRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableRow {
    pub cells: Vec<TableCell>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableCell {
    pub children: Vec<Node>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_span: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_span: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_hints: Option<NodeStyle>,
}

/// `node.barcode` (v1 WP10 semantics; the value resolves through `data`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BarcodeDef {
    pub symbology: BarcodeSymbology,
}

/// `node.chart` (v1 WP10 semantics; points aggregate at render time).
///
/// D018 / CE6: `empty: true` is the explicit empty chart — the source declares
/// a chart placement with no definition (no kind, no category, no series). It
/// is a first-class state, not a coverage hole: the runtime draws the empty
/// chart (bare axes) and warns `chart.empty`; `categoryPath` and `series` are
/// empty by validation. Every other def carries the closed shape and `empty`
/// stays `false`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartDef {
    /// The closed kind. On an empty chart the value is the renderer's default
    /// bar frame and carries no data meaning.
    pub kind: ChartKind,
    pub category_path: String,
    pub series: Vec<ChartSeries>,
    /// Explicit empty chart (D018 / CE6): no definition in the source.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub empty: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartSeries {
    pub path: String,
    pub agg: TotalKind,
}

/// The closed gauge kind set (D018 / CE3, docs/FORMAT.md §Gauge).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GaugeKind {
    /// A 240° dial (from -210° to 30°, 12 o'clock up).
    Arc,
    /// A horizontal bar with a value marker.
    Linear,
}

/// One gauge band (a colored range on the scale). `from < to`, both inside
/// `[min, max]`; the bands paint in declaration order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GaugeBand {
    pub from: f64,
    pub to: f64,
    /// CSS color syntax (the same value feeds the SVG fill and the PDF RGB).
    pub color: String,
}

/// `node.gauge` (D018 / CE3, docs/FORMAT.md §Gauge): one value on a declared
/// scale. The value resolves per placement (row-relative path), the scale and
/// the bands are authoring constants — the runtime never invents a bound.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GaugeDef {
    pub kind: GaugeKind,
    /// The value path (row-relative, same head rules as totals).
    pub value_path: String,
    pub min: f64,
    pub max: f64,
    /// Optional colored scale bands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<GaugeBand>,
    /// Optional caption printed under the dial.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// The closed sparkline kind set (D018 / CE3, docs/FORMAT.md §Sparkline).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SparklineKind {
    Line,
    Bar,
}

/// `node.sparkline` (D018 / CE3, docs/FORMAT.md §Sparkline): a compact series
/// over the row source — one category path, one value path and one
/// aggregation, no axes or labels. The points aggregate at render time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SparklineDef {
    pub kind: SparklineKind,
    pub category_path: String,
    pub value_path: String,
    pub agg: TotalKind,
    /// Draw a dot at each observed value (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markers: Option<bool>,
}

/// `node.map` (D018 / CE3, docs/FORMAT.md §Map): a choropleth over a feature
/// collection. The geometry is **host data** (GeoJSON `Polygon`/
/// `MultiPolygon` objects) — the report declares where the features and their
/// values live, never the geography itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapDef {
    /// The feature collection path (alias-head aware, same rules as chart).
    pub regions_path: String,
    /// Per-feature region name path (the legend label).
    pub name_path: String,
    /// Per-feature value path (the choropleth scale).
    pub value_path: String,
    /// Per-feature GeoJSON geometry path (`Polygon`/`MultiPolygon`).
    pub geometry_path: String,
    /// Optional color ramp (low → high); absent = the pinned palette.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub palette: Vec<String>,
    /// Draw the region legend (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend: Option<bool>,
}

/// One aggregate (`totals[]`, v1 accumulation semantics). v2 has no
/// `nodeIds`: display nodes point back with their own `totalId`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TotalDef {
    pub id: String,
    pub kind: TotalKind,
    pub field_path: String,
    pub scope: TotalScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_on: Option<String>,
}

// ---------------------------------------------------------------------------
// Constructors for the geometry/page types reused from the legacy model.
// ---------------------------------------------------------------------------

impl PageSetup {
    /// A page setup with no optional keys.
    pub fn new(size: PageSize, margins: Margins) -> Self {
        Self {
            size,
            margins,
            columns: None,
            grid: None,
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
        }
    }
}

impl ImageSpec {
    pub fn path(source: impl Into<String>) -> Self {
        Self {
            source: Some(source.into()),
            path: None,
            fit: Some(ImageFit::Contain),
        }
    }

    pub fn data_uri(source: impl Into<String>) -> Self {
        Self {
            source: Some(source.into()),
            path: None,
            fit: Some(ImageFit::Contain),
        }
    }

    /// A dynamic image source: the data path resolving to the image value.
    pub fn bound(path: impl Into<String>) -> Self {
        Self {
            source: None,
            path: Some(path.into()),
            fit: Some(ImageFit::Contain),
        }
    }
}

/// The canonical custom page size constructor (mm, non-negative).
pub fn custom_page_size(width_mm: f64, height_mm: f64) -> Option<PageSize> {
    Some(PageSize::Custom(CustomSize {
        width: Mm::from_f64(width_mm)?,
        height: Mm::from_f64(height_mm)?,
    }))
}

/// The known preset dimensions in millimetres (given orientation).
pub fn preset_size_mm(preset: &PresetSize) -> (f64, f64) {
    match preset {
        PresetSize::A4 => (210.0, 297.0),
        PresetSize::A5 => (148.0, 210.0),
        PresetSize::Letter => (215.9, 279.4),
        PresetSize::Legal => (215.9, 355.6),
    }
}

/// The closed leaf-kind set of table cells (rpts-v2 invariant 17).
pub fn is_table_leaf_kind(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Text | NodeKind::Field | NodeKind::Image | NodeKind::Checkbox | NodeKind::Barcode
    )
}

/// `true` for the id pattern shared by node/group/total/data-source ids.
pub fn is_name_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The v1 format-kind bridge used by validation's closed token grammar.
pub(crate) fn legacy_format_kind(kind: &FormatKind) -> Option<crate::FormatKind> {
    match kind {
        FormatKind::Number => Some(crate::FormatKind::Number),
        FormatKind::Date => Some(crate::FormatKind::Date),
        FormatKind::Boolean => Some(crate::FormatKind::Boolean),
        FormatKind::Other(_) => None,
    }
}

/// Validates a format pattern through the shared closed grammar (v2 fields).
pub(crate) fn check_field_format(format: &FieldFormat) -> Result<(), crate::IrError> {
    match legacy_format_kind(&format.kind) {
        Some(kind) => check_format_pattern(kind, &format.pattern),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bucket(period: GroupPeriod, value: &str) -> String {
        period
            .bucket(&json!(value))
            .expect("an ISO date buckets")
            .as_str()
            .expect("the bucket is a string")
            .to_string()
    }

    #[test]
    fn group_periods_bucket_to_their_start_date() {
        assert_eq!(bucket(GroupPeriod::Day, "2026-03-17"), "2026-03-17");
        // 2026-03-17 is a Tuesday; the week starts on Sunday.
        assert_eq!(bucket(GroupPeriod::Week, "2026-03-17"), "2026-03-15");
        assert_eq!(bucket(GroupPeriod::Week, "2026-03-15"), "2026-03-15");
        assert_eq!(bucket(GroupPeriod::Month, "2026-03-17"), "2026-03-01");
        assert_eq!(bucket(GroupPeriod::Quarter, "2026-03-17"), "2026-01-01");
        assert_eq!(bucket(GroupPeriod::Quarter, "2026-04-01"), "2026-04-01");
        assert_eq!(bucket(GroupPeriod::Quarter, "2026-12-31"), "2026-10-01");
        assert_eq!(bucket(GroupPeriod::Year, "2026-12-31"), "2026-01-01");
    }

    #[test]
    fn group_periods_ignore_the_time_component_and_reject_non_dates() {
        assert_eq!(
            bucket(GroupPeriod::Month, "2026-03-17T23:59:59Z"),
            "2026-03-01"
        );
        assert_eq!(
            bucket(GroupPeriod::Month, "2026-03-17 10:00:00"),
            "2026-03-01"
        );
        assert!(GroupPeriod::Month.bucket(&json!("17/03/2026")).is_none());
        assert!(GroupPeriod::Month.bucket(&json!("2026-02-30")).is_none());
        assert!(GroupPeriod::Month.bucket(&json!(17)).is_none());
        assert!(
            GroupPeriod::Month
                .bucket(&serde_json::Value::Null)
                .is_none()
        );
    }

    #[test]
    fn group_period_week_start_is_deterministic_across_a_year_boundary() {
        // 2026-01-01 is a Thursday; its Sunday-start week begins 2025-12-28.
        assert_eq!(bucket(GroupPeriod::Week, "2026-01-01"), "2025-12-28");
        // 2024-02-29 (leap day) is a Thursday; the week starts 2024-02-25.
        assert_eq!(bucket(GroupPeriod::Week, "2024-02-29"), "2024-02-25");
    }

    #[test]
    fn node_style_overlay_keeps_base_and_patches_declared_properties() {
        let mut base = NodeStyle {
            font_size: Some(10.0),
            color: Some("#111111".to_string()),
            border_top: Some(crate::BorderSide {
                style: Some(crate::BorderLineStyle::Dashed),
                color: Some("#000000".to_string()),
                width: Some(1.0),
            }),
            ..NodeStyle::default()
        };
        let patch = NodeStyle {
            color: Some("#ff0000".to_string()),
            background: Some("#eeeeee".to_string()),
            border_top: Some(crate::BorderSide {
                color: Some("#00ff00".to_string()),
                ..crate::BorderSide::default()
            }),
            ..NodeStyle::default()
        };
        base.overlay(&patch);
        assert_eq!(base.font_size, Some(10.0));
        assert_eq!(base.color.as_deref(), Some("#ff0000"));
        assert_eq!(base.background.as_deref(), Some("#eeeeee"));
        let side = base.border_top.expect("the side survives");
        assert_eq!(side.style, Some(crate::BorderLineStyle::Dashed));
        assert_eq!(side.width, Some(1.0));
        assert_eq!(side.color.as_deref(), Some("#00ff00"));
    }
}
