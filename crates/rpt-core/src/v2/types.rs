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
    check_format_pattern, ConditionOperator, CustomSize, Expr, Frame, Layout, LossDecision,
    LossEntry, Margins, Mm, NodeId, NodeKind, NodeStyle, PageSize, PresetSize, SortDir, TextRun,
    TotalKind, TotalScope,
};

/// The only `schemaVersion` this producer writes (rpts-v2 §3).
pub const SCHEMA_VERSION: &str = "2";
/// Canonical schema URL written by producers (`$schema`, informational).
pub const SCHEMA_URL: &str =
    "https://raw.githubusercontent.com/fatterdev/rpt-studio/main/docs/formats/ir-schema-v2.json";
/// Versions the v2 reader accepts: legacy `"0"`/`"1"` migrate in memory.
pub const SUPPORTED_READ_VERSIONS: [&str; 3] = ["0", "1", "2"];

// ---------------------------------------------------------------------------
// Open enums — additive values degrade honestly (rpts-v2 §3), so they
// deserialize into `Other` instead of failing the read. Validation reports
// them as warnings; consumers apply the documented fallback.
// ---------------------------------------------------------------------------

macro_rules! open_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $($variant:ident => $text:literal),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        $vis enum $name {
            $($variant,)+
            /// A value from a newer producer: preserved, degraded honestly.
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
    pub enum Overflow {
        Wrap => "wrap",
        Truncate => "truncate",
    }
}

impl Default for Overflow {
    fn default() -> Self {
        Self::Wrap
    }
}

open_enum! {
    /// `behavior.anchor` (rpts-v2 §8). Unknown values use `float`.
    pub enum Anchor {
        Float => "float",
        Fixed => "fixed",
    }
}

impl Default for Anchor {
    fn default() -> Self {
        Self::Float
    }
}

open_enum! {
    /// `image.fit` — the CSS `object-fit` vocabulary (rpts-v2 §5.6).
    pub enum ImageFit {
        Contain => "contain",
        Cover => "cover",
        Fill => "fill",
    }
}

impl Default for ImageFit {
    fn default() -> Self {
        Self::Contain
    }
}

open_enum! {
    /// The closed barcode symbologies (v1 semantics unchanged). Unknown
    /// values degrade to the honest placeholder at render time.
    pub enum BarcodeSymbology {
        Code128 => "code128",
        Code39 => "code39",
        Ean13 => "ean13",
        Qr => "qr",
    }
}

open_enum! {
    /// The closed chart kinds (v1 semantics unchanged). Unknown kinds degrade
    /// to the honest placeholder at render time.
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FieldFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multi: Option<bool>,
}

/// `fields[].format` (closed token grammar, v1 semantics).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldFormat {
    pub kind: FormatKind,
    pub pattern: String,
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
    #[serde(default)]
    pub sort_dir: SortDir,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub repeat_header: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<Node>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footer: Option<Node>,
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

/// `node.image` (rpts-v2 §5.6): a relative path or a `data:` URI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSpec {
    pub source: String,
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartDef {
    pub kind: ChartKind,
    pub category_path: String,
    pub series: Vec<ChartSeries>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartSeries {
    pub path: String,
    pub agg: TotalKind,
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
            source: source.into(),
            fit: Some(ImageFit::Contain),
        }
    }

    pub fn data_uri(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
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
