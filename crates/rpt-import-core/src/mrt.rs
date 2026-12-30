//! Stimulsoft Reports `.mrt` → Project IR.
//!
//! Two serializations share one property model and go through one pipeline:
//! the classic XML form (root `<StiSerializer>`; components carry a `type`
//! attribute, values are property child elements) and the JSON form
//! (`Ident`-tagged objects, lists keyed by index), which is converted into the
//! XML model before mapping. The import is **positioned** (schema `"1"`):
//! geometry uses the report unit declared by `<ReportUnit>` (HundredthsOfInch
//! by default; Centimeters/Inches/Millimeters also occur; the JSON form stores
//! centimeters) and components keep their `ClientRectangle` "x,y,w,h" as
//! `frame {x, y, width, height}` in mm through `rpt-core::units`.
//! Shapes:
//! - First `<Page>` → `pageSetup` (PageWidth/PageHeight + Margins
//!   "L,T,R,B" in report units); extra pages flow into the same document
//!   (reported). `Databases` execution stays with the host (declared sources
//!   ride inert in `dataSources[]`), `Resources`/`Relations` are dropped,
//!   reported.
//! - `Dictionary/DataSources` (any `*Source` element) declare `fields[]` from
//!   `<value>Name,Type</value>` or `<Column Name= Type=>` entries; `Variables`
//!   (element or CSV `<value>` form) are dropped, reported; usages resolve to
//!   their single-field value or are dropped.
//! - Band components print in declaration order and become framed sections,
//!   following the same band→section/role/repeat rules as the other importers:
//!   `ReportTitleBand`/`ReportSummaryBand` → sections with inert
//!   `reportHeader`/`reportFooter` roles; `ColumnHeaderBand`/
//!   `ColumnFooterBand`/`HeaderBand`/`FooterBand`/`ChildBand` → sections
//!   (noted); `PageHeaderBand`/`PageFooterBand` → sections with
//!   `role: "pageHeader"`/`"pageFooter"` stamped on every page
//!   (`{PageNumber}`-style tokens → `showPageNumbers`); `DataBand` → one
//!   `repeat` over `DataSourceName` (row stride = the band height);
//!   `GroupHeaderBand`/`GroupFooterBand` → the repeat's `groups[]` (WP8) with
//!   their content bound to the paired data band's loop alias (WP23);
//!   `OverlayBand` dropped; loose page-level components collect into one body
//!   section; `Panel` maps to a section.
//! - `Text` components → text/field nodes: `{DataSource.Column}` tokens →
//!   bindings (qualified refs de-qualify to the column when the prefix is a
//!   declared data source); `Sum(...)`-style aggregates and single-field
//!   compounds approximate to that field; literals + one token → field
//!   (approximated); the rest is dropped, reported. `Font`/`TextBrush`/
//!   `Brush`/`HorAlignment` map into `styleHints`; `Conditions` (conditional
//!   styling) and named report styles are dropped, reported. Non-text
//!   components (Image, Chart, Table, CrossTab, …) and `SubReport`
//!   placeholders are reported.

use rpt_core::v2::{
    BarcodeSymbology, ChartKind, ChartSeries, Field, FieldType as V2FieldType, GroupDef, Node,
    PageSetup, Role,
};
use rpt_core::{
    CheckboxDef, FieldType, Margins, NodeId, NodeKind, PageSize, PresetSize, SortDir, TotalKind,
    TotalScope, units,
};
use std::collections::HashMap;
type X<'a, 'input> = roxmltree::Node<'a, 'input>;

/// The .NET lowering dialect (docs/EXPRESSIONS.md): C# operators already match
/// Rhai; member calls spot custom methods (`foreignRuntime`), BCL `Math` is
/// ring 2.
const DOTNET_DIALECT: crate::expr::parser::Dialect = crate::expr::parser::Dialect {
    keywords: &[],
    caret_power: false,
    amp_concat: false,
    ternary: true,
    hash_dates: false,
    member_calls: true,
    statements: false,
    basic: false,
    one_based_strings: false,
    token_dotnet: true,
};

use crate::source::{self, ColumnMatch, Sources};
use crate::totals::TotalRegistry;
use crate::util::{
    IdAlloc, band_height_um, band_role_section, band_section, content_box_mm, decode_text,
    ensure_xml_nesting, frame_um, framed_section, mm, non_empty, page_size, paper_size_mm, round1,
};
use crate::v2build;
use crate::{ImportError, ImportedProject, LossLedger, out_of_scope};

/// Stimulsoft function → the fixed WP4 kind list. Count is absent on purpose:
/// Stimulsoft `Count()` semantics over non-empty arguments are undocumented,
/// so the construct keeps its `Open` row.
fn mrt_aggregate_kind(function: &str) -> Option<TotalKind> {
    Some(match function.to_ascii_lowercase().as_str() {
        "sum" => TotalKind::Sum,
        "avg" | "average" => TotalKind::Avg,
        "min" => TotalKind::Min,
        "max" => TotalKind::Max,
        _ => return None,
    })
}

pub struct MrtImportOptions {
    pub source_name: String,
}

/// Stimulsoft report script language → identifier case rule. The Stimulsoft
/// expression documentation states: "If the report language is C#, then names
/// are case sensitive. If the report language is VB.Net, then names are not
/// case sensitive." The `.mrt` serializes the choice in `<ScriptLanguage>`
/// (JSON `ScriptLanguage`): `CSharp` (default for new reports), `Platform`
/// (legacy: C# on .NET), `JavaScript` and `Blockly` are exact; `VB` /
/// `VisualBasic` is case-insensitive. Missing or unknown values keep the
/// historical C# exact rule.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IdentifierCase {
    Sensitive,
    Insensitive,
}

fn identifier_case(root: X<'_, '_>) -> IdentifierCase {
    let raw = child(root, "ScriptLanguage")
        .and_then(|node| node.text())
        .or_else(|| child(root, "Language").and_then(|node| node.text()))
        .map(str::trim)
        .unwrap_or("");
    let normalized: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if normalized.starts_with("vb") || normalized.contains("visualbasic") || normalized == "basic" {
        IdentifierCase::Insensitive
    } else {
        IdentifierCase::Sensitive
    }
}

/// Probe: `Ok(())` when the bytes parse as a Stimulsoft template (XML or JSON
/// serialization); `Err(reason)` otherwise.
pub fn probe_mrt(bytes: &[u8]) -> Result<(), String> {
    let text = decode_text(bytes)?;
    ensure_xml_nesting(&text).map_err(|error| error.message)?;
    if let Ok(doc) = roxmltree::Document::parse(&text)
        && check_root(doc.root_element()).is_ok()
    {
        return Ok(());
    }
    json_root(&text).map(|_| ())
}

pub fn import_mrt(
    bytes: &[u8],
    options: &MrtImportOptions,
) -> Result<ImportedProject, ImportError> {
    let text = decode_text(bytes)?;
    ensure_xml_nesting(&text)?;
    // XML form first; the JSON serialization converts into the XML model.
    if let Ok(doc) = roxmltree::Document::parse(&text)
        && check_root(doc.root_element()).is_ok()
    {
        return import_root(doc.root_element(), &options.source_name);
    }
    let xml = json_to_xml(&json_root(&text)?)?;
    ensure_xml_nesting(&xml)?;
    let doc = roxmltree::Document::parse(&xml).map_err(|err| {
        ImportError::new(
            ImportError::INVALID_SOURCE,
            "source",
            format!("JSON conversion error: {err}"),
        )
    })?;
    import_root(doc.root_element(), &options.source_name)
}

// The JSON form is accepted when the top-level object carries Pages/Dictionary.
fn json_root(text: &str) -> Result<serde_json::Value, String> {
    let value: serde_json::Value = serde_json::from_str(text.trim())
        .map_err(|err| format!("neither XML StiSerializer nor JSON report: {err}"))?;
    if !value.is_object() {
        return Err("JSON form must be an object".to_string());
    }
    let has_shape = value.get("Pages").is_some() || value.get("Dictionary").is_some();
    if !has_shape {
        return Err(
            "JSON object has neither Pages nor Dictionary (not a Stimulsoft report)".to_string(),
        );
    }
    Ok(value)
}

// Convert the JSON serialization into the XML model: objects become elements
// (tagged by their `Ident`, with the `Sti` prefix stripped), scalar properties
// become child elements, index-keyed lists become child element sequences.
// `{Value: …}` wrappers flatten to element text (matching the XML form). The
// source's own `ReportUnit` is carried through when the serialization writes
// one; the JSON serializer omits properties at their default, and the
// documented Stimulsoft default unit is centimeters.
fn json_to_xml(value: &serde_json::Value) -> Result<String, ImportError> {
    let mut out = String::from("<StiSerializer version=\"converted-from-json\">");
    let unit = value
        .get("ReportUnit")
        .and_then(scalar_text)
        .map(|unit| unit.trim().to_string())
        .filter(|unit| !unit.is_empty())
        .unwrap_or_else(|| "Centimeters".to_string());
    out.push_str(&format!("<ReportUnit>{}</ReportUnit>", escape_xml(&unit)));
    if let Some(root) = value.as_object() {
        for (key, item) in root {
            if key == "Ident" || key == "Guid" || key == "ReportUnit" {
                continue;
            }
            push_json_element(&mut out, key, item, 1)?;
        }
    }
    out.push_str("</StiSerializer>");
    Ok(out)
}

fn strip_sti(ident: &str) -> &str {
    ident.strip_prefix("Sti").unwrap_or(ident)
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn push_json_element(
    out: &mut String,
    key: &str,
    value: &serde_json::Value,
    depth: usize,
) -> Result<(), ImportError> {
    if depth > 32 {
        return Err(ImportError::new(
            "import.invalid-source",
            key,
            "JSON serialization nests deeper than 32 levels",
        ));
    }
    match value {
        serde_json::Value::Object(map) => {
            let tag = map
                .get("Ident")
                .and_then(|v| v.as_str())
                .map(strip_sti)
                .unwrap_or(key)
                .to_string();
            // `{Value: …}` wrappers flatten to element text.
            if map.len() == 1
                && let Some(inner) = map.get("Value")
                && let Some(text) = inner.as_str()
            {
                out.push_str(&format!("<{tag}>{}</{tag}>", escape_xml(text)));
                return Ok(());
            }
            // Margin objects collapse to the XML "L,T,R,B" text form.
            let margin_keys = ["Left", "Top", "Right", "Bottom"];
            if map.len() == margin_keys.len()
                && margin_keys
                    .iter()
                    .all(|k| map.get(*k).and_then(scalar_text).is_some())
            {
                let parts: Vec<String> = margin_keys
                    .iter()
                    .map(|k| map.get(*k).and_then(scalar_text).unwrap_or_default())
                    .collect();
                out.push_str(&format!("<{tag}>{}</{tag}>", parts.join(",")));
                return Ok(());
            }
            // Index-keyed column items collapse to the XML `<value>Name,Type</value>` form.
            let name = map.get("Name").and_then(|v| v.as_str());
            let data_type = map.get("Type").and_then(|v| v.as_str());
            if key.chars().all(|c| c.is_ascii_digit())
                && tag == key
                && let (Some(name), Some(data_type)) = (name, data_type)
            {
                out.push_str(&format!(
                    "<value>{},{}</value>",
                    escape_xml(name),
                    escape_xml(data_type)
                ));
                return Ok(());
            }
            out.push('<');
            out.push_str(&tag);
            out.push_str(" type=\"");
            out.push_str(&tag);
            out.push('"');
            out.push('>');
            for (prop, item) in map {
                if prop == "Ident" || prop == "Guid" {
                    continue;
                }
                push_json_element(out, prop, item, depth + 1)?;
            }
            out.push_str(&format!("</{tag}>"));
        }
        serde_json::Value::Array(items) => {
            out.push('<');
            out.push_str(key);
            out.push('>');
            for item in items {
                push_json_element(out, "value", item, depth + 1)?;
            }
            out.push_str(&format!("</{key}>"));
        }
        _ => {
            if let Some(text) = scalar_text(value) {
                out.push_str(&format!("<{key}>{}</{key}>", escape_xml(&text)));
            }
        }
    }
    Ok(())
}

fn scalar_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn check_root(root: X<'_, '_>) -> Result<(), String> {
    let local = root.tag_name().name();
    if local != "StiSerializer" {
        return Err(format!(
            "root element is '{local}', expected 'StiSerializer'"
        ));
    }
    if child(root, "Pages").is_none() && child(root, "Dictionary").is_none() {
        return Err("root element 'StiSerializer' has neither Pages nor Dictionary".to_string());
    }
    Ok(())
}

fn unit_factor(unit: &str) -> (f64, bool) {
    match unit.trim() {
        "Inches" => (25.4, false),
        "Centimeters" => (10.0, false),
        "Millimeters" => (1.0, false),
        "HundredthsOfInch" | "" => (0.254, false),
        _ => (0.254, true),
    }
}

/// Exact rational factors (µm per source unit) for the frame conversions —
/// the same units the page setup reads, kept in step with `unit_factor`.
fn unit_factors(unit: &str) -> (i64, i64) {
    match unit.trim() {
        "Inches" => units::INCH,
        "Centimeters" => units::CM,
        "Millimeters" => units::MM,
        _ => units::HUNDREDTH_INCH,
    }
}

/// A `{Source.Column}` reference from a component value; anything compound is
/// no field reference.
fn brace_ref(value: &str) -> Option<String> {
    let text = value.trim();
    let inner = text.strip_prefix('{')?.strip_suffix('}')?;
    if inner.contains('{') || inner.contains('}') || inner.contains('(') {
        return None;
    }
    Some(inner.trim().to_string())
}

/// The positioned frame of a Stimulsoft component: `ClientRectangle`
/// "x,y,w,h" in report units, relative to the parent band content box.
/// Absent or unparseable rectangles are 0 — the frame is still written.
fn component_frame(el: X<'_, '_>, num: i64, den: i64) -> rpt_core::Frame {
    let rect = child(el, "ClientRectangle")
        .and_then(|c| c.text())
        .map(str::trim)
        .unwrap_or("");
    let parts: Vec<f64> = rect
        .split(',')
        .filter_map(|p| p.trim().parse::<f64>().ok())
        .collect();
    let v = |i: usize| parts.get(i).copied().unwrap_or(0.0);
    frame_um(
        units::to_um(v(0), num, den),
        units::to_um(v(1), num, den),
        units::to_um(v(2), num, den),
        units::to_um(v(3), num, den),
    )
}

fn dotnet_type(class: &str) -> (FieldType, bool) {
    match class.trim() {
        "System.Boolean" => (FieldType::Boolean, false),
        "System.Int16" | "System.Int32" | "System.Int64" | "System.UInt16" | "System.UInt32"
        | "System.UInt64" | "System.SByte" | "System.Byte" | "System.Decimal" | "System.Double"
        | "System.Single" => (FieldType::Number, false),
        "System.DateTime" | "System.DateTimeOffset" | "System.TimeSpan" => (FieldType::Date, false),
        "System.String" | "System.Char" | "System.Guid" | "System.Object" => {
            (FieldType::String, false)
        }
        _ => (FieldType::String, true),
    }
}

enum Expr {
    Field(String),
    /// A mapped aggregate usage: the value is the `totals[]` entry with this
    /// id (the display node carries no binding).
    Total(String),
    /// A lowered formula script (D014 / WP5): the node binds the Rhai source.
    Script(String),
    /// A `{page}`/`{pages}` template token (WP6 Pagina): the runtime cursor
    /// substitutes it in the rendered string.
    PageToken(&'static str),
    Dropped,
}

#[derive(Default)]
struct FieldCatalog {
    fields: Vec<Field>,
    by_path: HashMap<String, FieldType>,
}

impl FieldCatalog {
    fn contains(&self, path: &str) -> bool {
        self.by_path.contains_key(path)
    }

    /// Returns whether the path was newly registered (false = duplicate).
    fn add(&mut self, path: String, kind: FieldType, label: Option<String>) -> bool {
        if path.trim().is_empty() || self.by_path.contains_key(&path) {
            return false;
        }
        self.by_path.insert(path.clone(), kind);
        self.fields.push(v2build::field(
            path,
            kind,
            label.filter(|l| !l.trim().is_empty()),
            None,
            None,
            None,
            None,
        ));
        true
    }

    /// Registers a fully built field (source/model projection); the path key
    /// decides duplicates. A canonical projected entry replaces an earlier
    /// unresolved/root entry that landed on the same path, so `fields[]`
    /// carries `sourceId`/`modelPath` without duplicating the path.
    fn push_field(&mut self, field: Field) -> bool {
        if field.path.trim().is_empty() {
            return false;
        }
        if let Some(index) = self
            .fields
            .iter()
            .position(|existing| existing.path == field.path)
        {
            if self.fields[index].source_id.is_none() && field.source_id.is_some() {
                self.by_path
                    .insert(field.path.clone(), v2build::legacy_field_type(&field.kind));
                self.fields[index] = field;
            }
            return false;
        }
        self.by_path
            .insert(field.path.clone(), v2build::legacy_field_type(&field.kind));
        self.fields.push(field);
        true
    }
}

#[derive(Clone)]
struct VarInfo {
    value: String,
}

struct Ctx {
    ledger: LossLedger,
    catalog: FieldCatalog,
    totals: TotalRegistry,
    /// Declarative, inert data contract (rpts-v2 §9): the dictionary sources
    /// and their query text, never executed (D006/D010).
    data_sources: v2build::DataSources,
    /// The declared dictionary sources and their columns (CE2, D019).
    sources: Sources,
    /// Page content box in µm (frames are relative to it).
    content_w_um: i64,
    content_h_um: i64,
    ids: IdAlloc,
    variables: HashMap<String, VarInfo>,
    unit: f64,
    unit_factors: (i64, i64),
    field_prefix: Option<String>,
    /// The data source the loop alias belongs to while the band lowers: the
    /// column type and the model path resolve against it (CE2).
    field_source: Option<String>,
    /// Identifier case rule declared by the report script language: C# is
    /// exact, VB.NET is case-insensitive (see [`identifier_case`]).
    identifier_case: IdentifierCase,
    /// Constructs the import cannot lower (D018: fail loudly, never drop).
    errors: Vec<ImportError>,
    conditions_noted: bool,
    /// Source style attributes outside the closed ``NodeStyle`` struct already
    /// noted (``loss.style.map``, one row per distinct attribute - WP6).
    style_map_noted: std::collections::HashSet<String>,
    expressions_noted: bool,
    sorts_noted: bool,
    /// Group shells (WP8): bands collected around a data band, paired to the
    /// band's repeat by `attach_groups` after the page walk.
    group_shells: Vec<GroupShell>,
    /// The repeat nodes the data bands created (the pairing anchor): index =
    /// creation order, value = the v2 node id.
    data_band_ids: Vec<NodeId>,
    /// Embedded media (D014 / WP9, docs/FORMAT.md §Images): `Image`
    /// component payloads and dictionary image resources become
    /// self-contained `data:` image sources.
    asset_index: HashMap<String, String>,
    /// Row filter (D014 / WP11, docs/FORMAT.md §Filters): the data band's
    /// `Filter` lowers (.NET dialect) into its repeat's record selection — a
    /// formula that does not lower keeps the Open row with the payload.
    filter: Option<rpt_core::Expr>,
}

/// One collected group band (header or footer) with its parsed key and the
/// repeat index it surrounds (`band_index` = the number of repeats created
/// before it: a header precedes its data band, a footer follows it).
struct GroupShell {
    header: bool,
    label: String,
    key: Option<String>,
    band: Option<Node>,
    keep_together: bool,
    start_new_page: bool,
    band_index: usize,
}

impl Ctx {
    // -- images (D014 / WP9, docs/FORMAT.md §Images) -------------------------

    /// The self-contained `data:` source of imported image bytes (v2 §5.6).
    /// Identical bytes share one source string; the ledger never carries the
    /// payload (hash only).
    fn asset_for(&mut self, bytes: &[u8], media_type: &str) -> String {
        let hash = rpt_core::sha256_hex(bytes);
        if let Some(source) = self.asset_index.get(&hash) {
            return source.clone();
        }
        let source = v2build::data_uri(bytes, media_type);
        self.asset_index.insert(hash, source.clone());
        source
    }

    /// Sniffed image payload → `assets[]`; a payload that is not an
    /// embeddable image keeps its `Open` row with the hash as payload.
    fn asset_from_payload(
        &mut self,
        owner: &str,
        bytes: &[u8],
        mime: Option<&str>,
    ) -> Option<String> {
        let mime = mime
            .map(str::to_string)
            .unwrap_or_else(|| rpt_model::ImageFormat::sniff(bytes).mime_type().to_string());
        if !mime.starts_with("image/") {
            let hash = rpt_core::sha256_hex(bytes);
            self.ledger
                .open(
                    "loss.kind.image",
                    owner.to_string(),
                    format!("image payload is a {mime} object, not an embeddable image"),
                )
                .with_payload(hash);
            return None;
        }
        Some(self.asset_for(bytes, &mime))
    }

    /// Dictionary `Resources`: image resources join `assets[]`; the
    /// non-image ones keep their `Open` rows (`loss.data.resources`).
    fn collect_resources(&mut self, resources: X<'_, '_>) {
        let mut unmapped = 0usize;
        for resource in resources.children().filter(|c| c.is_element()) {
            let name = attr(resource, "Name")
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    child(resource, "Name")
                        .and_then(|n| n.text())
                        .map(str::trim)
                        .filter(|n| !n.is_empty())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| resource.tag_name().name().to_string());
            let content = child(resource, "Content")
                .and_then(|c| c.text())
                .map(str::trim)
                .filter(|c| !c.is_empty());
            let Some(content) = content else {
                unmapped += 1;
                continue;
            };
            let Some(bytes) = rpt_core::b64::decode(content) else {
                unmapped += 1;
                continue;
            };
            if self.asset_from_payload(&name, &bytes, None).is_none() {
                unmapped += 1;
            }
        }
        if unmapped > 0 {
            self.ledger.open(
                "loss.data.resources",
                "Resources",
                format!("{unmapped} non-image embedded resource(s) dropped"),
            );
        }
    }

    fn collect_dictionary(&mut self, root: X<'_, '_>) {
        let Some(dict) = child(root, "Dictionary") else {
            return;
        };
        if child(dict, "Databases").is_some() {
            // Execution stays with the host (D010); declared sources/queries
            // are kept inert in `dataSources[]` (rpts-v2 §9).
            self.ledger.out_of_scope(
                "loss.data.connections",
                "Databases",
                out_of_scope::HOST_DATA,
                "database connections and execution stay with the host (query text declared inert in dataSources)",
            );
        }
        if child(dict, "Resources").is_some() {
            self.collect_resources(child(dict, "Resources").expect("checked"));
        }
        if child(dict, "Relations").is_some() {
            self.ledger.open(
                "loss.data.relations",
                "Relations",
                "dictionary relations dropped (IR carries no relation info)",
            );
        }
        if child(root, "Styles").is_some_and(|s| s.children().any(|c| c.is_element())) {
            self.ledger.open(
                "loss.style.templates",
                "Styles",
                "named report styles (ComponentStyle references) are not resolved",
            );
        }

        let Some(sources) = child(dict, "DataSources") else {
            return;
        };
        let mut query_noted = false;
        let mut unknown_types = 0usize;
        for ds in sources.children().filter(|c| c.is_element()) {
            let name = child(ds, "Name")
                .and_then(|n| n.text())
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| ds.tag_name().name().to_string());
            let query = child(ds, "Query")
                .and_then(|n| n.text())
                .map(str::trim)
                .filter(|query| !query.is_empty())
                .map(str::to_string);
            let index = self.sources.declare(
                &mut self.data_sources,
                &name,
                "sql",
                Some(format!("Stimulsoft data source '{name}'")),
                query,
            );
            if child(ds, "Query").is_some() && !query_noted {
                query_noted = true;
                // Execution stays with the host (D010); the query text itself
                // is declared inert in `dataSources[]`.
                self.ledger.out_of_scope(
                    "loss.data.connections",
                    "DataSources",
                    out_of_scope::HOST_DATA,
                    "data source query execution stays with the host (text declared inert in dataSources)",
                );
            }
            let columns = child(ds, "Columns");
            // Columns come as "<value>Name,Type</value>" strings or as
            // <Column Name= Type=> elements depending on the serializer.
            if let Some(columns) = columns {
                for value in children(columns, "value") {
                    let Some(text) = value.text() else {
                        continue;
                    };
                    let Some((column_name, data_type)) = text.rsplit_once(',') else {
                        continue;
                    };
                    self.add_column(
                        index,
                        column_name.trim(),
                        data_type.trim(),
                        &mut unknown_types,
                    );
                }
                for column in children(columns, "Column") {
                    let Some(column_name) = attr(column, "Name") else {
                        continue;
                    };
                    // Stimulsoft's column may declare an alias; the alias is
                    // the row property the report binds, so it names the model
                    // segment and keeps the declared type.
                    let alias = attr(column, "Alias")
                        .or_else(|| attr(column, "alias"))
                        .map(str::trim)
                        .filter(|alias| !alias.is_empty());
                    let column_name = alias.unwrap_or(column_name);
                    let data_type = attr(column, "Type").unwrap_or("");
                    self.add_column(
                        index,
                        column_name.trim(),
                        data_type.trim(),
                        &mut unknown_types,
                    );
                }
            }
        }
        if unknown_types > 0 {
            self.ledger.open(
                "loss.format.field-types",
                "Dictionary",
                format!("{unknown_types} column(s) have an unsupported type; typed as string"),
            );
        }

        let Some(variables) = child(dict, "Variables") else {
            return;
        };
        let mut collected = 0usize;
        for variable in variables.children().filter(|c| c.is_element()) {
            if variable.tag_name().name() == "value" {
                // CSV form: Category,Alias,Name,Description,Type,Value,...
                let Some(text) = variable.text() else {
                    continue;
                };
                let fields: Vec<&str> = text.split(',').collect();
                if fields.len() < 6 {
                    continue;
                }
                let name = fields[2].trim().to_string();
                self.variables.insert(
                    name,
                    VarInfo {
                        value: decode_csv_escapes(fields[5].trim()),
                    },
                );
                collected += 1;
            } else {
                let name = child(variable, "Name")
                    .and_then(|n| n.text())
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .unwrap_or(variable.tag_name().name())
                    .to_string();
                let value = child(variable, "Value")
                    .and_then(|n| n.text())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                self.variables.insert(name, VarInfo { value });
                collected += 1;
            }
        }
        // D014 / WP5: the blanket definitions note is gone — usages resolve
        // individually (plain field value → exact binding, anything else →
        // lowered script) and unused definitions keep per-definition Open rows
        // emitted at the end of the import.
        let _ = collected;
    }

    fn add_column(
        &mut self,
        source: usize,
        column: &str,
        data_type: &str,
        unknown_types: &mut usize,
    ) {
        if column.is_empty() {
            return;
        }
        let (kind, approx) = dotnet_type(data_type);
        if approx {
            *unknown_types += 1;
        }
        // Columns are namespaced per source (CE2): the same name in two
        // sources stays two declarations, and a repeated declaration inside
        // one source merges.
        self.sources
            .add_column(source, column, v2build::field_type(kind));
    }

    fn case_insensitive(&self) -> bool {
        self.identifier_case == IdentifierCase::Insensitive
    }

    /// Resolve a reference head against the declared sources under the
    /// report's language rule: VB.NET uses exact-first/unique CI; C#/Platform
    /// stays exact against the declared source id (the synthetic loop alias
    /// never masks a case-mismatched source reference).
    fn source_index_for_head(&self, head: &str) -> Option<usize> {
        if self.case_insensitive() {
            self.sources.index_of_head(head)
        } else {
            self.sources.index_of(head)
        }
    }

    /// Resolve a column against one source under the report's language rule.
    fn column_match_for(&self, index: usize, column: &str) -> ColumnMatch<'_> {
        if self.case_insensitive() {
            self.sources.column_match(index, column)
        } else {
            match self.sources.column_name(index, column) {
                Some(name) => ColumnMatch::Declared(name),
                None => ColumnMatch::Missing,
            }
        }
    }

    /// Unique declared column spelling across every source (for VB.NET
    /// root-level references without a source-qualified head).
    fn declared_column_spelling(&self, column: &str) -> Option<String> {
        let fields = self.sources.fields();
        let columns: Vec<&str> = fields
            .iter()
            .filter_map(|field| field.path.split_once('.').map(|(_, rest)| rest))
            .collect();
        if columns.contains(&column) {
            return Some(column.to_string());
        }
        let mut matches = columns
            .iter()
            .copied()
            .filter(|candidate| candidate.eq_ignore_ascii_case(column));
        let first = matches.next()?;
        if matches.any(|candidate| candidate != first) {
            return None;
        }
        Some(first.to_string())
    }

    /// True when at least two declared columns match `column` case-insensitively
    /// with different spellings and none matches exactly (a case-only
    /// ambiguity in VB.NET report scope).
    fn column_is_case_ambiguous(&self, column: &str) -> bool {
        let fields = self.sources.fields();
        let mut spelling: Option<&str> = None;
        for field in &fields {
            let Some((_, candidate)) = field.path.split_once('.') else {
                continue;
            };
            if candidate == column || !candidate.eq_ignore_ascii_case(column) {
                continue;
            }
            match spelling {
                None => spelling = Some(candidate),
                Some(first) if first != candidate => return true,
                _ => {}
            }
        }
        false
    }

    /// A case-only ambiguous reference is never guessed: emit a typed
    /// diagnostic and keep the reference unresolved.
    fn note_ambiguous_field(&mut self, source: &str, column: &str, path: &str) {
        self.ledger.diagnostic(
            "decode.field-ambiguous",
            path.to_string(),
            format!(
                "field reference '{column}' is ambiguous for '{source}': declared columns differ only by case; the reference stays unresolved"
            ),
        );
    }

    /// Canonical root binding form of one report reference (`Source.Column`
    /// with the declared source id and, for VB.NET, the declared column case).
    /// Exact C# references keep their authored spelling unless they match a
    /// declaration exactly; unresolved/ambiguous references stay verbatim.
    fn canonical_root_ref(&mut self, reference: &str) -> String {
        let reference = reference.trim();
        if let Some((head, rest)) = reference.split_once('.')
            && let Some(index) = self.source_index_for_head(head)
        {
            let resolved = match self.column_match_for(index, rest) {
                ColumnMatch::Declared(name) => Ok(name.to_string()),
                ColumnMatch::Missing => Ok(rest.to_string()),
                ColumnMatch::Ambiguous => Err(()),
            };
            let source_id = self.sources.id(index).to_string();
            return match resolved {
                Ok(column) => format!("{source_id}.{column}"),
                Err(()) => {
                    self.note_ambiguous_field(&source_id, rest, reference);
                    reference.to_string()
                }
            };
        }
        if self.case_insensitive() {
            if let Some(spelling) = self.declared_column_spelling(reference) {
                return spelling;
            }
            if self.column_is_case_ambiguous(reference) {
                self.note_ambiguous_field("report scope", reference, reference);
            }
        }
        reference.to_string()
    }

    fn variable_name_for(&self, token: &str) -> Option<String> {
        if self.variables.contains_key(token) {
            return Some(token.to_string());
        }
        if !self.case_insensitive() {
            return None;
        }
        let mut matches = self
            .variables
            .keys()
            .filter(|name| name.eq_ignore_ascii_case(token));
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some(first.clone())
    }

    // Bind a data source column: inside a repeat the path carries the loop
    // alias (`{alias}.{column}`), matching the evaluation/sample-data contract.
    // A declared column keeps its kind and model path (CE2); a column the
    // source uses without declaring joins the source model (string). VB.NET
    // reports resolve names case-insensitively to the declared case; C#
    // reports keep exact-only matching (a case mismatch is a usage-declared
    // column, never silently mapped).
    fn bind_field(&mut self, column: &str) -> String {
        let raw = column.trim().to_string();
        let Some(source_id) = self.field_source.clone() else {
            return self.bind_root_field(&raw);
        };
        let alias = self.field_prefix.clone().unwrap_or_default();
        let index = self.sources.index_of(&source_id);
        let (column, ambiguous) = match index {
            Some(index) => match self.column_match_for(index, &raw) {
                ColumnMatch::Declared(name) => (name.to_string(), false),
                ColumnMatch::Missing => (raw.clone(), false),
                ColumnMatch::Ambiguous => (raw.clone(), true),
            },
            None => (raw.clone(), false),
        };
        let path = format!("{alias}.{column}");
        if ambiguous {
            if let Some(index) = index {
                let source_id = self.sources.id(index).to_string();
                self.note_ambiguous_field(&source_id, &column, &path);
            }
            if !self.catalog.contains(&path) {
                self.catalog.add(path.clone(), FieldType::String, None);
            }
            return path;
        }
        match index {
            Some(index) => {
                let kind = match self.sources.kind(index, &column) {
                    Some(kind) => kind,
                    None => {
                        self.sources.add_column(index, &column, V2FieldType::String);
                        V2FieldType::String
                    }
                };
                self.catalog
                    .push_field(source::projected_field(&alias, &source_id, &column, kind));
            }
            None => {
                if !self.catalog.contains(&path) {
                    self.catalog.add(path.clone(), FieldType::String, None);
                }
            }
        }
        path
    }

    /// Root-scope (no repeat) binding. A declared source-qualified reference
    /// keeps the absolute `Source.Column` binding form while its catalog entry
    /// is the canonical alias-relative projection (`sources.fields()`), so the
    /// same column referenced from a band and from a page band shares one
    /// `fields[]` entry. A source head is resolved under the report language
    /// rule (exact id in C#, exact-first unique CI in VB.NET).
    fn bind_root_field(&mut self, raw: &str) -> String {
        if let Some((head, rest)) = raw.split_once('.')
            && let Some(index) = self.source_index_for_head(head)
        {
            let (column, ambiguous) = match self.column_match_for(index, rest) {
                ColumnMatch::Declared(name) => (name.to_string(), false),
                ColumnMatch::Missing => (rest.to_string(), false),
                ColumnMatch::Ambiguous => (rest.to_string(), true),
            };
            let source_id = self.sources.id(index).to_string();
            let alias = self.sources.alias(index).to_string();
            let path = format!("{source_id}.{column}");
            if ambiguous {
                self.note_ambiguous_field(&source_id, &column, &path);
                if !self.catalog.contains(&path) {
                    self.catalog.add(path.clone(), FieldType::String, None);
                }
                return path;
            }
            let kind = match self.sources.kind(index, &column) {
                Some(kind) => kind,
                None => {
                    self.sources.add_column(index, &column, V2FieldType::String);
                    V2FieldType::String
                }
            };
            self.catalog
                .push_field(source::projected_field(&alias, &source_id, &column, kind));
            return path;
        }
        let path = if self.case_insensitive() && self.sources.unique_kind_ci(raw).is_some() {
            self.declared_column_spelling(raw)
                .unwrap_or_else(|| raw.to_string())
        } else {
            if self.case_insensitive() && self.column_is_case_ambiguous(raw) {
                self.note_ambiguous_field("report scope", raw, raw);
            }
            raw.to_string()
        };
        if !self.catalog.contains(&path) {
            let kind = if self.case_insensitive() {
                self.sources.unique_kind_ci(&path)
            } else {
                self.sources.unique_kind(&path)
            }
            .map(|kind| v2build::legacy_field_type(&kind))
            .unwrap_or(FieldType::String);
            self.catalog.add(path.clone(), kind, None);
        }
        path
    }

    // Dotted Stimulsoft expressions keep the full relation path (CE2): a
    // leading `{Source}.` head is the loop's own source and is stripped (the
    // alias re-prefixes it), every other segment stays — the model nests the
    // relation object. Under VB.NET the head resolves case-insensitively; in
    // C# only the exact declared source id is stripped (a case-mismatched head
    // stays a relation path segment).
    fn relation_path(&mut self, reference: &str) -> String {
        let reference = reference.trim();
        if let Some((head, tail)) = reference.split_once('.')
            && let Some(source_id) = self.field_source.as_deref()
        {
            let source_index = self.sources.index_of(source_id);
            let resolved = self.source_index_for_head(head);
            let head_is_scope = match resolved {
                Some(index) => source_index == Some(index),
                None => false,
            };
            let alias_is_scope =
                self.case_insensitive() && self.field_prefix.as_deref() == Some(head);
            if head_is_scope || alias_is_scope {
                return tail.to_string();
            }
        }
        reference.to_string()
    }

    /// The (source id, alias) pair a data band binds (CE2): its
    /// `DataSourceName`, else the first declared source, else a source
    /// declared from the band's own columns.
    fn band_scope(&mut self, el: X<'_, '_>, label: &str) -> (String, String) {
        let index = match child(el, "DataSourceName")
            .and_then(|d| d.text())
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            Some(ds) => match self.source_index_for_head(ds) {
                Some(index) => index,
                None => self.sources.declare(
                    &mut self.data_sources,
                    ds,
                    "dataset",
                    Some(format!(
                        "Stimulsoft data source '{ds}' referenced by '{label}'"
                    )),
                    None,
                ),
            },
            None => match self.sources.first_index() {
                Some(index) => index,
                None => {
                    let hint = format!("{label}-rows");
                    self.sources.declare(
                        &mut self.data_sources,
                        &hint,
                        "dataset",
                        Some(format!("rows of band '{label}'")),
                        None,
                    )
                }
            },
        };
        (
            self.sources.id(index).to_string(),
            self.sources.alias(index).to_string(),
        )
    }

    /// Projects the declared sources into the IR (CE2, D019): one model per
    /// source and the bindable `fields[]` entries with `sourceId`/`modelPath`.
    fn finish_sources(&mut self) {
        self.sources.finish(&mut self.data_sources);
        for field in self.sources.fields() {
            self.catalog.push_field(field);
        }
        if self.case_insensitive() {
            self.sources.stamp_model_paths_ci(&mut self.catalog.fields);
        } else {
            self.sources.stamp_model_paths(&mut self.catalog.fields);
        }
    }

    fn map_token(&mut self, token: &str, owner: &str) -> Expr {
        let token = token.trim();
        if matches!(
            token,
            "PageNumber" | "PageNofM" | "TotalPageCount" | "PageN" | "Page"
        ) {
            return Expr::PageToken(page_token_template(token));
        }
        if matches!(
            token,
            "GroupLine"
                | "GroupLineP"
                | "Line"
                | "ReportTitle"
                | "ReportDescription"
                | "ReportAuthor"
                | "ReportAlias"
                | "Today"
                | "Time"
                | "Date"
                | "PageNumberInList"
                | "TotalPagesInList"
        ) {
            // Print-state tokens lower to their cursor aliases (D014 / WP5);
            // the ones without a cursor stay Open rows.
            let script = match token {
                "ReportTitle" => Some("report_title()".to_string()),
                "Today" | "Date" => Some("today()".to_string()),
                "Time" => Some("print_time()".to_string()),
                _ => None,
            };
            if let Some(script) = script {
                return Expr::Script(script);
            }
            self.ledger
                .open(
                    "loss.formula.print-state",
                    owner,
                    format!(
                        "print-state token '{{{token}}}' dropped by object '{owner}' (no cursor alias yet)"
                    ),
                )
                .with_payload(format!("{{{token}}}"));
            return Expr::Dropped;
        }
        if token.contains('(') {
            // Function tokens: a whole-formula aggregate lowers into
            // `totals[]` (D014 / WP4); the rest lowers to Rhai (WP5).
            if let Some(mapped) = self.map_aggregate(token, owner) {
                return mapped;
            }
            return self.lower_formula(token, owner);
        }
        if !token.contains('.') {
            if let Some(name) = self.variable_name_for(token) {
                // D018 / CE3: a variable usage lowers to the engine call by id
                // — the definition stays the single evaluation point (never
                // the inlined source text).
                let id = crate::totals::sanitize_total_id(&name);
                return Expr::Script(format!("variable(\"{id}\")"));
            }
            let param = format!("?{token}");
            if self.catalog.contains(&param) {
                return Expr::Field(param);
            }
        }
        let refs = scan_field_refs(token);
        if refs.len() == 1 {
            let plain = token.split_once('.').is_some_and(|(_head, tail)| {
                !tail.contains('.') && tail.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            });
            if plain {
                // A plain single data reference keeps the fieldPath binding.
                let column = self.relation_path(&refs[0]);
                let path = self.bind_field(&column);
                return Expr::Field(path);
            }
        }
        // D014 / WP5: every other token lowers to whole Rhai (.NET dialect)
        // and compiles on the engine without evaluating; failures keep the
        // Open row — never silent, never a shortened formula.
        self.lower_formula(token, owner)
    }

    /// The data band's `Filter` element (D014 / WP11, docs/FORMAT.md
    /// §Filters): its `Expression` attribute lowers (.NET dialect) into the
    /// band's repeat record selection — truthy keeps the row. Ring-3
    /// constructs carry their OutOfScope reason; anything else that does not
    /// lower keeps the `loss.filter.expression` Open row with the
    /// source payload — the repeat renders the full collection, never a
    /// truncated condition.
    fn lower_data_band_filter(&mut self, filter: X<'_, '_>, owner: &str) {
        let Some(raw) = attr(filter, "Expression")
            .map(str::trim)
            .filter(|v| !v.is_empty())
        else {
            self.ledger
                .open(
                    "loss.filter.expression",
                    owner.to_string(),
                    "data band filter carries no Expression; the repeat renders the full collection",
                )
                .with_payload(attr(filter, "Expression").unwrap_or("").to_string());
            return;
        };
        let lowered = {
            let mut host = MrtExprHost {
                ctx: self,
                refs: Vec::new(),
            };
            crate::expr::parser::lower_expression(raw, DOTNET_DIALECT, &mut host)
        };
        match lowered {
            Ok(script) if crate::expr::compiles(&script) => {
                self.filter = Some(crate::expr::expr_binding(&script));
            }
            Ok(_) => {
                self.ledger
                    .open(
                        "loss.filter.expression",
                        owner.to_string(),
                        "data band filter does not lower to a compiling script; the repeat renders the full collection",
                    )
                    .with_payload(raw.to_string());
            }
            Err(failure) => match failure {
                crate::expr::LowerError::OutOfScope { reason, detail } => {
                    self.ledger.out_of_scope(
                        "loss.kind.foreign",
                        owner.to_string(),
                        reason,
                        format!("data band filter '{raw}': {detail}"),
                    );
                }
                crate::expr::LowerError::Open(message) => {
                    self.ledger
                        .open(
                            "loss.filter.expression",
                            owner.to_string(),
                            format!(
                                "data band filter does not lower to Rhai ({message}); the repeat renders the full collection"
                            ),
                        )
                        .with_payload(raw.to_string());
                }
            },
        }
    }

    /// Lower one `{token}` formula (Stimulsoft .NET dialect) and compile it on
    /// the engine; the ledger records failures (compound/fieldless Open,
    /// or ring-3 OutOfScope).
    fn lower_formula(&mut self, source: &str, owner: &str) -> Expr {
        let refs = scan_field_refs(source);
        let (outcome, host_refs) = {
            let mut host = MrtExprHost {
                ctx: self,
                refs: Vec::new(),
            };
            let lowered = crate::expr::parser::lower_expression(source, DOTNET_DIALECT, &mut host);
            (
                lowered.map(|script| crate::expr::compiles(&script).then_some(script)),
                host.refs,
            )
        };
        match outcome {
            Ok(Some(script)) => {
                let _ = host_refs;
                Expr::Script(script)
            }
            Ok(None) => {
                let catalog = formula_catalog(&refs);
                self.ledger
                    .open(
                        catalog,
                        owner,
                        format!(
                            "expression '{{{source}}}' dropped by object '{owner}' (the lowered script does not compile on the Rhai engine)"
                        ),
                    )
                    .with_payload(format!("{{{source}}}"));
                Expr::Dropped
            }
            Err(failure) => {
                self.expr_failure(owner, source, &failure.reason_message(), &refs);
                Expr::Dropped
            }
        }
    }

    /// The ledger row of an mrt lowering failure (ring-3 OutOfScope, or the
    /// formula family Open row).
    fn expr_failure(&mut self, owner: &str, source: &str, message: &str, refs: &[String]) {
        if message.starts_with("foreignRuntime:") || message.starts_with("nativeLibrary:") {
            let (reason, detail) = message.split_once(": ").unwrap_or((message, ""));
            self.ledger.out_of_scope(
                "loss.kind.foreign",
                owner.to_string(),
                reason,
                format!("expression '{{{source}}}' of object '{owner}': {detail}"),
            );
            return;
        }
        self.ledger
            .open(
                formula_catalog(refs),
                owner,
                format!("expression '{{{source}}}' dropped by object '{owner}' ({message})"),
            )
            .with_payload(format!("{{{source}}}"));
    }

    /// A script binding: a `field` node whose data source is the lowered
    /// expression (no `fieldPath` next to the script — docs/FORMAT.md).
    fn script_node(
        &mut self,
        base: &str,
        script: &str,
        hints: Option<rpt_core::NodeStyle>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(base);
        let mut node = v2build::node(id, NodeKind::Field)
            .with_data_expr(crate::expr::expr_binding(script))
            .with_frame(frame);
        node.style_hints = hints;
        node
    }

    fn bound_node(
        &mut self,
        base: &str,
        path: &str,
        hints: Option<rpt_core::NodeStyle>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(base);
        let mut node = v2build::node(id, NodeKind::Field)
            .with_data_field(path)
            .with_frame(frame);
        node.style_hints = hints;
        node
    }

    /// A total display node: a `field` node with style and frame but **no**
    /// binding (its data source is the `totals[]` entry it belongs to).
    fn display_node(
        &mut self,
        id: NodeId,
        hints: Option<rpt_core::NodeStyle>,
        frame: rpt_core::Frame,
    ) -> Node {
        let mut node = v2build::node(id, NodeKind::Field).with_frame(frame);
        node.style_hints = hints;
        node
    }

    /// Function token `{Fn([Source.Column])}`: a whole-formula aggregate
    /// lowers into `totals[]` (D014 / WP4); the rest keeps the compound rows
    /// (WP5 lowers formulas to Rhai). Non-aggregate functions return `None`.
    fn map_aggregate(&mut self, token: &str, owner: &str) -> Option<Expr> {
        let open = token.find('(')?;
        let close = token.rfind(')')?;
        if close < open || close != token.len() - 1 {
            return None;
        }
        let function = token[..open].trim();
        if function.is_empty() || !function.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        let kind = mrt_aggregate_kind(function)?;
        let argument = &token[open + 1..close];
        let refs = scan_field_refs(argument);
        if refs.len() != 1 {
            self.ledger
                .open(
                    "loss.formula.compound",
                    owner,
                    format!(
                        "aggregate '{{{token}}}' does not aggregate a single field; evaluate it in the data pipeline"
                    ),
                )
                .with_payload(format!("{{{token}}}"));
            return Some(Expr::Dropped);
        }
        let field = self.canonical_root_ref(&refs.into_iter().next().expect("exactly one ref"));
        // The ref keeps the source-qualified head (`OrderLines.Qty`) — the
        // runtime row-source rule strips it against the repeat's collection.
        let shape = format!("{}|{field}|report|", kind.as_str());
        let id = self
            .totals
            .ensure(&shape, None, kind, &field, TotalScope::Report, None);
        Some(Expr::Total(id))
    }

    /// One `loss.style.map` row per distinct source attribute outside the
    /// closed `NodeStyle` struct (WP6).
    fn note_style_map(&mut self, attribute: &str, detail: String) {
        if self.style_map_noted.insert(attribute.to_string()) {
            self.ledger.open(
                "loss.style.map",
                attribute,
                format!("{attribute}: {detail}"),
            );
        }
    }

    /// The closed style struct of one component (WP6): font, colors,
    /// alignments. Unmapped source elements keep loud `Open` rows.
    fn style_hints(&mut self, el: X<'_, '_>) -> Option<rpt_core::NodeStyle> {
        let mut style = rpt_core::NodeStyle::default();
        if let Some(font) = text_non_empty(el, "Font") {
            let mut a = FrxStyleLike::default();
            apply_font(font, &mut a);
            style = a.into_node_style();
        }
        if let Some(color) = brush_color(child(el, "TextBrush").and_then(|b| b.text())) {
            style.color = Some(color);
        }
        if let Some(color) = brush_color(child(el, "Brush").and_then(|b| b.text())) {
            style.background = Some(color);
        }
        if let Some(v) = child(el, "HorAlignment").and_then(|h| h.text()) {
            style.h_align = match v.trim().to_ascii_lowercase().as_str() {
                "left" => Some(rpt_core::HAlign::Left),
                "center" => Some(rpt_core::HAlign::Center),
                "right" => Some(rpt_core::HAlign::Right),
                "justify" => Some(rpt_core::HAlign::Justify),
                other => {
                    self.note_style_map(
                        "HorAlignment",
                        format!("alignment {other:?} has no style token"),
                    );
                    None
                }
            };
        }
        if let Some(v) = child(el, "VertAlignment").and_then(|h| h.text()) {
            style.v_align = match v.trim().to_ascii_lowercase().as_str() {
                "top" => Some(rpt_core::VAlign::Top),
                "center" | "middle" => Some(rpt_core::VAlign::Middle),
                "bottom" => Some(rpt_core::VAlign::Bottom),
                other => {
                    self.note_style_map(
                        "VertAlignment",
                        format!("alignment {other:?} has no style token"),
                    );
                    None
                }
            };
        }
        // Style-bearing source elements outside the struct: loud `Open` rows
        // (WP6 rule). Structural children (Text, Components, …) are not style.
        const UNMAPPED_STYLE: [&str; 4] = ["Angle", "WordWrap", "RightToLeft", "Leading"];
        for c in el.children().filter(|c| c.is_element()) {
            let name = c.tag_name().name();
            if UNMAPPED_STYLE.contains(&name) {
                self.note_style_map(
                    name,
                    format!("Stimulsoft style element {name:?} has no style token"),
                );
            }
        }
        if list_count(el, "Conditions") > 0 && !self.conditions_noted {
            self.conditions_noted = true;
            self.ledger.open(
                "loss.style.conditional",
                "Conditions",
                "conditional styling (Conditions) ignored",
            );
        }
        if list_count(el, "Expressions") > 0 && !self.expressions_noted {
            self.expressions_noted = true;
            self.ledger.open(
                "loss.formula.print-state",
                "Expressions",
                "per-token expressions (Expressions) ignored; Text tokens are used",
            );
        }
        style.into_option()
    }

    fn text_nodes(&mut self, el: X<'_, '_>, refs: &mut Vec<String>) -> Vec<Node> {
        let name = child(el, "Name").and_then(|n| n.text()).unwrap_or("");
        let Some(raw) = child(el, "Text").and_then(|t| t.text()) else {
            return Vec::new();
        };
        let owner = non_empty(name).unwrap_or("Text").to_string();
        let hints = self.style_hints(el);
        let frame = component_frame(el, self.unit_factors.0, self.unit_factors.1);
        let parts = split_parts(raw);
        let mut fields: Vec<String> = Vec::new();
        let mut total: Option<String> = None;
        let mut page_template: Option<&'static str> = None;
        let mut dropped = false;
        let mut script_parts: Vec<String> = Vec::new();
        for part in &parts {
            match part {
                TextPart::Literal(text) => {
                    script_parts.push(format!("\"{}\"", escape_script_string(text)));
                }
                TextPart::Token(token) => match self.map_token(token, &owner) {
                    Expr::Field(path) => {
                        fields.push(path.clone());
                        script_parts.push(format!("c_str(field(\"{path}\"))"));
                    }
                    Expr::Total(id) => {
                        if fields.is_empty() && total.is_none() && parts.len() == 1 {
                            total = Some(id.clone());
                        }
                        script_parts.push(format!("c_str(total(\"{id}\"))"));
                    }
                    Expr::PageToken(template) => {
                        // WP6 Pagina: a whole-object page token is the template
                        // text; mixed objects carry it as a literal the runtime
                        // substitutes in the rendered string.
                        if parts.len() == 1 {
                            page_template = Some(template);
                        } else {
                            script_parts.push(format!("\"{}\"", escape_script_string(template)));
                        }
                    }
                    Expr::Script(script) => script_parts.push(format!("c_str(({script}))")),
                    Expr::Dropped => dropped = true,
                },
            }
        }
        if dropped {
            return Vec::new();
        }
        if let Some(template) = page_template {
            let mut node = v2build::text(
                self.ids.alloc(non_empty(name).unwrap_or("text")),
                template,
                frame,
            );
            node.style_hints = hints;
            return vec![node];
        }
        if parts.len() == 1 {
            if let Some(total_id) = &total {
                let id = self.ids.alloc(non_empty(name).unwrap_or("field"));
                let mut node = self.display_node(id, hints, frame);
                node.total_id = Some(total_id.clone());
                return vec![node];
            }
            if fields.len() == 1 && script_parts.len() == 1 {
                refs.push(fields[0].clone());
                let base = non_empty(name).unwrap_or("field");
                return vec![self.bound_node(base, &fields[0], hints, frame)];
            }
            if let TextPart::Literal(literal) = &parts[0] {
                if literal.trim().is_empty() {
                    return Vec::new();
                }
                let id = self.ids.alloc(non_empty(name).unwrap_or("text"));
                let mut node = v2build::text(id, literal.trim(), frame);
                node.style_hints = hints;
                return vec![node];
            }
            // D014 / WP5: a whole-formula script token (fieldless formulas,
            // print-state aliases) binds the lowered script — nothing drops.
            if let Some(script) = script_parts.first() {
                let base = non_empty(name).unwrap_or("field");
                return vec![self.script_node(base, script, hints, frame)];
            }
            return Vec::new();
        }
        // D014 / WP5: mixed and multi-token text components lower to one
        // script — literals and cursor calls concatenate; nothing is lost.
        refs.extend(fields);
        let script = script_parts.join(" + ");
        if script.is_empty() {
            return Vec::new();
        }
        if !crate::expr::compiles(&script) {
            self.ledger
                .open(
                    "loss.formula.compound",
                    owner.clone(),
                    format!(
                        "text component '{owner}' does not lower to Rhai (the lowered script does not compile on the engine)"
                    ),
                )
                .with_payload(raw.to_string());
            return Vec::new();
        }
        let base = non_empty(name).unwrap_or("field");
        vec![self.script_node(base, &script, hints, frame)]
    }
    fn components(&mut self, container: X<'_, '_>, refs: &mut Vec<String>) -> Vec<Node> {
        let Some(components) = child(container, "Components") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for component in components.children().filter(|c| c.is_element()) {
            out.extend(self.component(component, refs));
        }
        out
    }

    /// Pair the collected group shells to their data-band repeat (WP8,
    /// docs/FORMAT.md §Groups): headers collected before a data band and
    /// footers after it attach to that band's repeat; headers in appearance
    /// order are the levels (outermost first); footers pair by name key with
    /// the innermost-first fallback. Shells without a data band keep
    /// rows (their band drops with the group).
    fn attach_groups(&mut self, out: &mut [Node]) {
        let shells = std::mem::take(&mut self.group_shells);
        if shells.is_empty() {
            return;
        }
        // The pairing anchor: the data band nearest to each shell — a header
        // leans to the following band, a footer to the preceding one (banded
        // print order; some serializers store the group header after the
        // data band).
        let nearest = |band_index: usize, header: bool| -> Option<usize> {
            (0..self.data_band_ids.len()).min_by_key(|&db| {
                let lean = match (header, db >= band_index) {
                    (true, true) | (false, false) => 0_u8,
                    _ => 1_u8,
                };
                (db.abs_diff(band_index), lean, db)
            })
        };
        let mut targets: Vec<usize> = shells
            .iter()
            .filter_map(|s| nearest(s.band_index, s.header))
            .collect();
        targets.sort_unstable();
        targets.dedup();
        for target in targets {
            let headers: Vec<&GroupShell> = shells
                .iter()
                .filter(|s| s.header && nearest(s.band_index, s.header) == Some(target))
                .collect();
            let footers: Vec<&GroupShell> = shells
                .iter()
                .filter(|s| !s.header && nearest(s.band_index, s.header) == Some(target))
                .collect();
            if target >= self.data_band_ids.len() || headers.is_empty() {
                for shell in shells
                    .iter()
                    .filter(|s| nearest(s.band_index, s.header) == Some(target))
                {
                    self.ledger.open(
                        "loss.group.key",
                        shell.label.clone(),
                        "group band has no data band to attach to; dropped",
                    );
                    if shell.band.is_some() {
                        self.ledger.open(
                            "loss.group.bands",
                            shell.label.clone(),
                            "group band dropped with its group (no data band)",
                        );
                    }
                }
                continue;
            }
            // Footers by name key (the Header/Footer token stripped once),
            // falling back to the innermost-first appearance order.
            let mut placed: Vec<Option<&GroupShell>> = vec![None; headers.len()];
            let mut all_matched = footers.len() == headers.len();
            for footer in &footers {
                match headers.iter().position(|h| {
                    group_area_key(&h.label, "Header") == group_area_key(&footer.label, "Footer")
                }) {
                    Some(level) if placed[level].is_none() => placed[level] = Some(footer),
                    _ => all_matched = false,
                }
            }
            if !(all_matched && placed.iter().all(Option::is_some)) {
                let mut fallback: Vec<Option<&GroupShell>> = vec![None; headers.len()];
                for (level, footer) in footers.iter().rev().enumerate().take(headers.len()) {
                    fallback[level] = Some(footer);
                }
                placed = fallback;
            }
            let mut defs = Vec::new();
            for (level, header) in headers.iter().enumerate() {
                let footer = placed.get(level).copied().flatten();
                defs.push(GroupDef {
                    id: crate::totals::sanitize_total_id(&format!("group{}", level + 1)),
                    key_path: header.key.clone().unwrap_or_default(),
                    period: None,
                    sort_dir: SortDir::Asc,
                    // Stimulsoft re-prints a spanning group's header by
                    // default.
                    repeat_header: true,
                    keep_together: Some(header.keep_together),
                    visible_groups_per_page: None,
                    start_new_page: Some(header.start_new_page),
                    union: None,
                    min_height_to_start_new_page: None,
                    reset_page_number: None,
                    header: header.band.clone(),
                    footer: footer.and_then(|f| f.band.clone()),
                });
            }
            let target_id = &self.data_band_ids[target];
            if let Some(node) = out.iter_mut().find(|node| &node.id == target_id)
                && let Some(repeat) = &mut node.repeat
            {
                repeat.groups = defs;
            }
        }
    }

    fn component(&mut self, el: X<'_, '_>, refs: &mut Vec<String>) -> Vec<Node> {
        let kind = attr(el, "type").unwrap_or("");
        let name = child(el, "Name").and_then(|n| n.text()).unwrap_or("");
        match kind {
            "PageHeaderBand" | "PageFooterBand" | "ReportTitleBand" | "ReportSummaryBand"
            | "ColumnHeaderBand" | "ColumnFooterBand" | "HeaderBand" | "FooterBand"
            | "DataBand" | "GroupHeaderBand" | "GroupFooterBand" | "ChildBand" | "OverlayBand" => {
                self.band(el, kind, name, refs)
            }
            "Text" => self.text_nodes(el, refs),
            "Panel" => {
                let nodes = self.components(el, refs);
                if nodes.is_empty() {
                    Vec::new()
                } else {
                    let frame = component_frame(el, self.unit_factors.0, self.unit_factors.1);
                    vec![framed_section(
                        self.ids.alloc(non_empty(name).unwrap_or("panel")),
                        nodes,
                        frame,
                    )]
                }
            }
            "SubReport" => {
                let target = child(el, "ReportFile")
                    .and_then(|f| f.text())
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .or_else(|| non_empty(name))
                    .unwrap_or("subreport")
                    .to_string();
                self.ledger.open(
                    "loss.kind.subreport",
                    target.clone(),
                    format!(
                        "subreport '{target}' is external (.mrt file); rendered as a placeholder"
                    ),
                );
                let id = self.ids.alloc(non_empty(name).unwrap_or("subreport"));
                vec![v2build::text(
                    id,
                    format!("[subreport: {target}]"),
                    component_frame(el, self.unit_factors.0, self.unit_factors.1),
                )]
            }
            "Image" => self.image_nodes(el, name),
            "CheckBox" => self.checkbox_node(el, name, refs),
            "BarCode" => self.barcode_node(el, name, refs),
            "Chart" => self.chart_node(el, name, refs),
            "Gauge" => self.gauge_component(el, name, refs),
            "Sparkline" => self.sparkline_component(el, name, refs),
            "Map" => self.map_component(el, name, refs),
            "Shape" | "CrossTab" | "Table" | "RichText" | "ZipCode" => {
                // LOSS-MAP splits this call-site per construct family.
                let catalog = match kind {
                    "Shape" => "loss.geometry.shapes",
                    "ZipCode" => "loss.kind.barcode",
                    "CrossTab" => "loss.kind.crosstab",
                    "Table" => "loss.kind.table",
                    "RichText" => "loss.kind.rich-text",
                    _ => "loss.meta.exotic-kind",
                };
                self.ledger.open(
                    catalog,
                    non_empty(name).unwrap_or("component"),
                    format!("component '{name}' ({}) dropped", component_kind(kind)),
                );
                Vec::new()
            }
            other => {
                self.errors.push(ImportError::new(
                    "decode.construct-unknown",
                    non_empty(name).unwrap_or(other),
                    format!("component '{name}' (unsupported type '{other}') dropped"),
                ));
                Vec::new()
            }
        }
    }

    /// A `Gauge` component (D018 / CE3, docs/FORMAT.md §Gauge): the closed
    /// shape is one `{Source.Column}` value with literal min/max (0/100 when
    /// absent). A compound value fails the import loudly.
    fn gauge_component(&mut self, el: X<'_, '_>, name: &str, _refs: &mut Vec<String>) -> Vec<Node> {
        let frame = component_frame(el, self.unit_factors.0, self.unit_factors.1);
        let value = child(el, "Value")
            .and_then(|value| value.text())
            .or_else(|| attr(el, "Value"))
            .unwrap_or("")
            .trim()
            .to_string();
        let Some(column) = brace_ref(&value) else {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                name,
                format!("gauge '{name}' value {value:?} is not a single field reference"),
            ));
            return Vec::new();
        };
        let column = self.relation_path(&column);
        let value_path = self.bind_field(&column);
        let min = child(el, "Minimum")
            .and_then(|value| value.text())
            .or_else(|| attr(el, "Minimum"))
            .and_then(|value| value.trim().parse::<f64>().ok())
            .unwrap_or(0.0);
        let max = child(el, "Maximum")
            .and_then(|value| value.text())
            .or_else(|| attr(el, "Maximum"))
            .and_then(|value| value.trim().parse::<f64>().ok())
            .unwrap_or(100.0);
        let id = self.ids.alloc(non_empty(name).unwrap_or("gauge"));
        let mut node = v2build::node(id, NodeKind::Gauge).with_frame(frame);
        node.gauge = Some(rpt_core::v2::GaugeDef {
            kind: rpt_core::v2::GaugeKind::Arc,
            value_path,
            min,
            max,
            bands: Vec::new(),
            label: None,
        });
        vec![node]
    }

    /// A `Sparkline` component (D018 / CE3, docs/FORMAT.md §Sparkline): one
    /// argument column and one value column over the band's row source.
    fn sparkline_component(
        &mut self,
        el: X<'_, '_>,
        name: &str,
        _refs: &mut Vec<String>,
    ) -> Vec<Node> {
        let frame = component_frame(el, self.unit_factors.0, self.unit_factors.1);
        let category = child(el, "Argument")
            .and_then(|value| value.text())
            .or_else(|| attr(el, "Argument"))
            .unwrap_or("")
            .trim()
            .to_string();
        let value = child(el, "Value")
            .and_then(|value| value.text())
            .or_else(|| attr(el, "Value"))
            .unwrap_or("")
            .trim()
            .to_string();
        let (Some(category), Some(value)) = (brace_ref(&category), brace_ref(&value)) else {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                name,
                format!("sparkline '{name}' needs one argument and one value field reference"),
            ));
            return Vec::new();
        };
        let category = self.relation_path(&category);
        let value = self.relation_path(&value);
        let category_path = self.bind_field(&category);
        let value_path = self.bind_field(&value);
        let id = self.ids.alloc(non_empty(name).unwrap_or("sparkline"));
        let mut node = v2build::node(id, NodeKind::Sparkline).with_frame(frame);
        node.sparkline = Some(rpt_core::v2::SparklineDef {
            kind: rpt_core::v2::SparklineKind::Line,
            category_path,
            value_path,
            agg: rpt_core::TotalKind::Sum,
            markers: None,
        });
        vec![node]
    }

    /// A `Map` component (D018 / CE3, docs/FORMAT.md §Map): the key and value
    /// columns of the host feature collection; the geometry member is the
    /// documented adapter default (`geometry`).
    fn map_component(&mut self, el: X<'_, '_>, name: &str, _refs: &mut Vec<String>) -> Vec<Node> {
        let frame = component_frame(el, self.unit_factors.0, self.unit_factors.1);
        let key = child(el, "KeyDataColumn")
            .and_then(|value| value.text())
            .or_else(|| attr(el, "KeyDataColumn"))
            .unwrap_or("")
            .trim()
            .to_string();
        let value = child(el, "ValueDataColumn")
            .and_then(|value| value.text())
            .or_else(|| attr(el, "ValueDataColumn"))
            .unwrap_or("")
            .trim()
            .to_string();
        let (Some(key), Some(value)) = (brace_ref(&key), brace_ref(&value)) else {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                name,
                format!("map '{name}' needs one key and one value field reference"),
            ));
            return Vec::new();
        };
        let key = self.relation_path(&key);
        let value = self.relation_path(&value);
        let name_path = self.bind_field(&key);
        let value_path = self.bind_field(&value);
        let regions_path = self
            .field_prefix
            .clone()
            .or_else(|| self.field_source.clone())
            .unwrap_or_default();
        if regions_path.is_empty() {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                name,
                format!(
                    "map '{name}' is not inside a data band; the feature collection is unknown"
                ),
            ));
            return Vec::new();
        }
        let id = self.ids.alloc(non_empty(name).unwrap_or("map"));
        let mut node = v2build::node(id, NodeKind::Map).with_frame(frame);
        node.map = Some(rpt_core::v2::MapDef {
            regions_path,
            name_path,
            value_path,
            geometry_path: "geometry".to_string(),
            palette: Vec::new(),
            legend: None,
        });
        vec![node]
    }

    /// An `Image` component → an image leaf (D014 / WP9, docs/FORMAT.md
    /// §Images): the payload property (`<Image>` in the XML form, `<image>`
    /// in the JSON-converted model) decodes into `assets[]`; a component
    /// without the property is a placement without data (empty box —
    /// no row); a payload that is not an image keeps its row.
    fn image_nodes(&mut self, el: X<'_, '_>, name: &str) -> Vec<Node> {
        let frame = component_frame(el, self.unit_factors.0, self.unit_factors.1);
        let id = self.ids.alloc(non_empty(name).unwrap_or("image"));
        let owner = non_empty(name).unwrap_or("image").to_string();
        let raw = child(el, "Image")
            .or_else(|| child(el, "image"))
            .and_then(|n| n.text())
            .map(str::trim)
            .filter(|c| !c.is_empty());
        let Some(raw) = raw else {
            return vec![v2build::image(id, None, frame)];
        };
        let Some(bytes) = rpt_core::b64::decode(raw) else {
            self.ledger
                .open(
                    "loss.kind.image",
                    owner,
                    "image payload does not decode as base64",
                )
                .with_payload(rpt_core::sha256_hex(raw.as_bytes()));
            return Vec::new();
        };
        let source = self.asset_from_payload(&owner, &bytes, None);
        vec![v2build::image(id, source, frame)]
    }

    /// The three checkbox placements (D014 / WP10, docs/FORMAT.md §Checkbox):
    /// the boolean value resolves through the bindings registry — path,
    /// lowered script, or nothing (unchecked placement).
    fn unbound_checkbox(
        &mut self,
        base: &str,
        hints: Option<rpt_core::NodeStyle>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(base);
        let mut node = v2build::node(id, NodeKind::Checkbox).with_frame(frame);
        node.checkbox = Some(CheckboxDef::default());
        node.style_hints = hints;
        node
    }

    fn bound_checkbox(
        &mut self,
        base: &str,
        path: &str,
        hints: Option<rpt_core::NodeStyle>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(base);
        let mut node = v2build::node(id, NodeKind::Checkbox)
            .with_data_field(path)
            .with_frame(frame);
        node.checkbox = Some(CheckboxDef::default());
        node.style_hints = hints;
        node
    }

    fn script_checkbox(
        &mut self,
        base: &str,
        script: &str,
        hints: Option<rpt_core::NodeStyle>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(base);
        let mut node = v2build::node(id, NodeKind::Checkbox)
            .with_data_expr(crate::expr::expr_binding(script))
            .with_frame(frame);
        node.checkbox = Some(CheckboxDef::default());
        node.style_hints = hints;
        node
    }

    /// A `CheckBox` component → a checkbox leaf (D014 / WP10, docs/FORMAT.md
    /// §Checkbox). The `Checked` literal lowers to a constant script; a plain
    /// `{Source.Column}` token in the `Text` property keeps the fieldPath
    /// binding; a single formula token binds the lowered script (boolean
    /// result expected). Static text and mixed formulas are not boolean
    /// values: the placement stays (unchecked) and the row keeps the source
    /// value as the payload.
    fn checkbox_node(&mut self, el: X<'_, '_>, name: &str, refs: &mut Vec<String>) -> Vec<Node> {
        let owner = non_empty(name).unwrap_or("CheckBox").to_string();
        let hints = self.style_hints(el);
        let frame = component_frame(el, self.unit_factors.0, self.unit_factors.1);
        if let Some(checked) = child(el, "Checked").and_then(|c| c.text()).map(str::trim) {
            match checked {
                "true" | "True" => {
                    return vec![self.script_checkbox(&owner, "true", hints, frame)];
                }
                "false" | "False" => {
                    return vec![self.script_checkbox(&owner, "false", hints, frame)];
                }
                _ => {}
            }
        }
        let Some(raw) = child(el, "Text").and_then(|t| t.text()) else {
            // No value source: an unbound placement (the runtime warns) —
            // same rule as an image placement without bytes.
            return vec![self.unbound_checkbox(&owner, hints, frame)];
        };
        let parts = split_parts(raw);
        if parts.len() == 1
            && let TextPart::Token(token) = &parts[0]
        {
            match self.map_token(token, &owner) {
                Expr::Field(path) => {
                    refs.push(path.clone());
                    return vec![self.bound_checkbox(&owner, &path, hints, frame)];
                }
                // A whole-formula token binds the lowered script; the
                // checkbox expects a boolean result (docs/FORMAT.md
                // §Checkbox).
                Expr::Script(script) => {
                    return vec![self.script_checkbox(&owner, &script, hints, frame)];
                }
                _ => {}
            }
        }
        // The value is not a boolean: the placement stays unchecked and the
        // row keeps the source value as the payload.
        self.ledger
            .open(
                "loss.kind.checkbox",
                owner.clone(),
                format!("checkbox '{owner}' value could not be lowered to a boolean binding"),
            )
            .with_payload(raw.to_string());
        vec![self.unbound_checkbox(&owner, hints, frame)]
    }

    /// The three barcode placements (D014 / WP10, docs/FORMAT.md §Barcode):
    /// the value resolves through the bindings registry — path, lowered
    /// script, or nothing (empty placement).
    fn unbound_barcode(
        &mut self,
        base: &str,
        symbology: BarcodeSymbology,
        hints: Option<rpt_core::NodeStyle>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(base);
        let mut node = v2build::node(id, NodeKind::Barcode).with_frame(frame);
        node.barcode = Some(v2build::barcode(symbology));
        node.style_hints = hints;
        node
    }

    fn bound_barcode(
        &mut self,
        base: &str,
        symbology: BarcodeSymbology,
        path: &str,
        hints: Option<rpt_core::NodeStyle>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(base);
        let mut node = v2build::node(id, NodeKind::Barcode)
            .with_data_field(path)
            .with_frame(frame);
        node.barcode = Some(v2build::barcode(symbology));
        node.style_hints = hints;
        node
    }

    fn script_barcode(
        &mut self,
        base: &str,
        symbology: BarcodeSymbology,
        script: &str,
        hints: Option<rpt_core::NodeStyle>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(base);
        let mut node = v2build::node(id, NodeKind::Barcode)
            .with_data_expr(crate::expr::expr_binding(script))
            .with_frame(frame);
        node.barcode = Some(v2build::barcode(symbology));
        node.style_hints = hints;
        node
    }

    /// A `BarCode` component → a barcode leaf (D014 / WP10, docs/FORMAT.md
    /// §Barcode). The `BarCodeType` property must be one of the closed set —
    /// anything else (postal codes included) keeps the Open row with
    /// the source value as the payload and an unbound placement. A plain
    /// `{Source.Column}` token in the `Text` property keeps the fieldPath
    /// binding; a single formula token binds the lowered script; a literal
    /// becomes the constant script.
    fn barcode_node(&mut self, el: X<'_, '_>, name: &str, refs: &mut Vec<String>) -> Vec<Node> {
        let owner = non_empty(name).unwrap_or("BarCode").to_string();
        let hints = self.style_hints(el);
        let frame = component_frame(el, self.unit_factors.0, self.unit_factors.1);
        let source_symbology = child(el, "BarCodeType")
            .or_else(|| child(el, "BarcodeType"))
            .and_then(|t| t.text())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                child(el, "Symbology")
                    .and_then(|t| t.text())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });
        let Some(symbology) = source_symbology
            .as_deref()
            .and_then(crate::util::map_barcode_symbology)
        else {
            self.ledger
                .open(
                    "loss.kind.barcode",
                    owner.clone(),
                    format!(
                        "barcode '{owner}' uses symbology {:?} which is outside the closed set; the value is not encoded",
                        source_symbology.as_deref().unwrap_or("(none)")
                    ),
                )
                .with_payload(source_symbology.clone().unwrap_or_default());
            return vec![self.unbound_barcode(&owner, BarcodeSymbology::Code128, hints, frame)];
        };
        let Some(raw) = child(el, "Text").and_then(|t| t.text()) else {
            // No value source: an unbound placement (the runtime warns) —
            // same rule as an image placement without bytes.
            return vec![self.unbound_barcode(&owner, symbology, hints, frame)];
        };
        let parts = split_parts(raw);
        if parts.len() == 1 {
            match &parts[0] {
                TextPart::Token(token) => match self.map_token(token, &owner) {
                    Expr::Field(path) => {
                        refs.push(path.clone());
                        return vec![self.bound_barcode(&owner, symbology, &path, hints, frame)];
                    }
                    // A whole-formula token binds the lowered script; the
                    // encoder takes the resolved text (docs/FORMAT.md
                    // §Barcode).
                    Expr::Script(script) => {
                        return vec![self.script_barcode(&owner, symbology, &script, hints, frame)];
                    }
                    _ => {}
                },
                TextPart::Literal(literal) => {
                    if !literal.trim().is_empty() {
                        return vec![self.script_barcode(
                            &owner,
                            symbology,
                            &crate::util::rhai_string_literal(literal.trim()),
                            hints,
                            frame,
                        )];
                    }
                }
            }
        }
        // The value is not a single text source: the placement stays empty
        // and the row keeps the source value as the payload.
        self.ledger
            .open(
                "loss.kind.barcode",
                owner.clone(),
                format!("barcode '{owner}' value could not be lowered to a text binding"),
            )
            .with_payload(raw.to_string());
        vec![self.unbound_barcode(&owner, symbology, hints, frame)]
    }

    /// A `Chart` component → a chart leaf (D014 / WP10, docs/FORMAT.md
    /// §Chart). The closed shape: one plain `ArgumentDataColumn` category and
    /// one `ValueDataColumn` value per `Series` entry, the series kind one of
    /// the plain forms (`ClusteredColumnSeries` → bar, `LineSeries` → line,
    /// `PieSeries` → pie), and the aggregate the series `Summary` when present
    /// (the closed finalizable list) or sum otherwise (the Stimulsoft chart
    /// default for repeated argument values). A chart with no series (an empty
    /// authoring shell) and any series outside the closed shape keep the
    /// `Open` row with the source as the payload — the def is closed,
    /// a partial or stacked rendering would invent data.
    fn chart_node(&mut self, el: X<'_, '_>, name: &str, refs: &mut Vec<String>) -> Vec<Node> {
        let owner = non_empty(name).unwrap_or("Chart").to_string();
        let frame = component_frame(el, self.unit_factors.0, self.unit_factors.1);
        let series_els: Vec<X<'_, '_>> = child(el, "Series")
            .map(|list| list.children().filter(|c| c.is_element()).collect())
            .unwrap_or_default();
        if series_els.is_empty() && child(el, "Series").is_none() {
            self.ledger.diagnostic(
                "decode.chart-empty",
                owner.clone(),
                format!(
                    "chart '{owner}' carries no series definition; lowered as an explicit empty chart"
                ),
            );
            let id = self.ids.alloc(name);
            let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame);
            node.chart = Some(v2build::chart_empty());
            return vec![node];
        }
        if series_els.is_empty() {
            self.ledger
                .open(
                    "loss.kind.chart",
                    owner.clone(),
                    format!(
                        "chart '{owner}' carries no series; nothing renders without inventing one"
                    ),
                )
                .with_payload("no Series");
            return Vec::new();
        }
        let mut kind: Option<ChartKind> = None;
        let mut category: Option<String> = None;
        let mut series: Vec<ChartSeries> = Vec::new();
        for series_el in &series_els {
            let type_name = attr(*series_el, "type")
                .map(str::to_string)
                .unwrap_or_else(|| trim_trailing_digits(series_el.tag_name().name()).to_string());
            let series_kind = match type_name
                .trim_start_matches("Sti")
                .to_ascii_lowercase()
                .as_str()
            {
                "clusteredcolumnseries" => ChartKind::Bar,
                "lineseries" => ChartKind::Line,
                "pieseries" => ChartKind::Pie,
                other => {
                    self.ledger
                        .open(
                            "loss.kind.chart",
                            owner.clone(),
                            format!(
                                "chart '{owner}' series shape '{other}' is outside the closed set (clustered column/line/pie); the shape never widens silently"
                            ),
                        )
                        .with_payload(type_name.clone());
                    return Vec::new();
                }
            };
            if kind.is_some_and(|k| k != series_kind) {
                self.ledger
                    .open(
                        "loss.kind.chart",
                        owner.clone(),
                        format!(
                            "chart '{owner}' mixes series shapes; the closed def renders one kind"
                        ),
                    )
                    .with_payload(type_name.clone());
                return Vec::new();
            }
            kind = Some(series_kind);
            let value_raw = child(*series_el, "ValueDataColumn")
                .and_then(|n| n.text())
                .map(str::trim)
                .filter(|v| !v.is_empty());
            let Some(value_raw) = value_raw else {
                self.ledger
                    .open(
                        "loss.kind.chart",
                        owner.clone(),
                        format!(
                            "chart '{owner}' series carries no ValueDataColumn; the closed shape aggregates a plain field"
                        ),
                    )
                    .with_payload(type_name.clone());
                return Vec::new();
            };
            let argument_raw = child(*series_el, "ArgumentDataColumn")
                .and_then(|n| n.text())
                .map(str::trim)
                .filter(|v| !v.is_empty());
            let Some(argument_raw) = argument_raw else {
                self.ledger
                    .open(
                        "loss.kind.chart",
                        owner.clone(),
                        format!(
                            "chart '{owner}' series carries no ArgumentDataColumn; the closed shape buckets by a plain field value per source row"
                        ),
                    )
                    .with_payload(type_name.clone());
                return Vec::new();
            };
            let agg = match child(*series_el, "Summary")
                .and_then(|n| n.text())
                .map(str::trim)
                .filter(|v| !v.is_empty())
            {
                Some(summary) => match mrt_aggregate_kind(summary) {
                    Some(agg) => agg,
                    None => {
                        self.ledger
                            .open(
                                "loss.kind.chart",
                                owner.clone(),
                                format!(
                                    "chart '{owner}' series summary '{summary}' is outside the total kind list; evaluate it in the data pipeline"
                                ),
                            )
                            .with_payload(summary.to_string());
                        return Vec::new();
                    }
                },
                None => TotalKind::Sum,
            };
            let value_column = self.relation_path(value_raw);
            let argument_column = self.relation_path(argument_raw);
            let value = self.bind_field(&value_column);
            let argument = self.bind_field(&argument_column);
            match &category {
                Some(existing) if existing != &argument => {
                    self.ledger
                        .open(
                            "loss.kind.chart",
                            owner.clone(),
                            format!(
                                "chart '{owner}' series bucket by different argument fields; the closed shape has one category"
                            ),
                        )
                        .with_payload(argument.clone());
                    return Vec::new();
                }
                None => category = Some(argument),
                _ => {}
            }
            series.push(ChartSeries { path: value, agg });
        }
        let kind = kind.expect("at least one series");
        if kind == ChartKind::Pie && series.len() != 1 {
            self.ledger
                .open(
                    "loss.kind.chart",
                    owner.clone(),
                    format!(
                        "chart '{owner}' is a pie with {} series; a pie renders one ring",
                        series.len()
                    ),
                )
                .with_payload(format!("{} series", series.len()));
            return Vec::new();
        }
        let category_path = category.expect("at least one series");
        refs.push(category_path.clone());
        for s in &series {
            refs.push(s.path.clone());
        }
        let id = self.ids.alloc(&owner);
        let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame);
        node.style_hints = self.style_hints(el);
        node.chart = Some(v2build::chart(kind, category_path, series));
        vec![node]
    }

    fn band(&mut self, el: X<'_, '_>, kind: &str, name: &str, refs: &mut Vec<String>) -> Vec<Node> {
        match kind {
            "PageHeaderBand" | "PageFooterBand" => {
                let which = if kind == "PageHeaderBand" {
                    Running::Header
                } else {
                    Running::Footer
                };
                self.page_band(el, which, name, refs)
            }
            "ReportTitleBand" => self.static_band_role(
                el,
                non_empty(name).unwrap_or("title"),
                refs,
                Some(Role::ReportHeader),
            ),
            "ReportSummaryBand" => {
                self.static_band_role(el, "summary", refs, Some(Role::ReportFooter))
            }
            "ColumnHeaderBand" => self.static_band(el, "column-header", refs),
            "ColumnFooterBand" => self.static_band(el, "column-footer", refs),
            "HeaderBand" => self.static_band(el, "data-header", refs),
            "FooterBand" => self.static_band(el, "data-footer", refs),
            "ChildBand" => self.static_band(el, "child", refs),
            "DataBand" => {
                let mut band_refs = Vec::new();
                // CE2 (D019): the band binds a declared source — its
                // `DataSourceName`, else the first declared source, else a
                // source declared from the band's own columns. Never a
                // placeholder collection.
                let label = non_empty(name).unwrap_or("DataBand");
                let (collection, alias) = self.band_scope(el, label);
                let previous_prefix = self.field_prefix.replace(alias.clone());
                let previous_source = self.field_source.replace(collection.clone());
                let nodes = self.components(el, &mut band_refs);
                self.field_prefix = previous_prefix;
                self.field_source = previous_source;
                if nodes.is_empty() {
                    return Vec::new();
                }
                if list_count(el, "Sort") > 0 && !self.sorts_noted {
                    self.sorts_noted = true;
                    self.ledger.open(
                        "loss.group.sort",
                        non_empty(name).unwrap_or("DataBand"),
                        "data band sorting dropped (IR v0 has no sorting)",
                    );
                }
                if let Some(filter) = child(el, "Filter") {
                    self.lower_data_band_filter(filter, non_empty(name).unwrap_or("DataBand"));
                }
                // Nested data bands → nested repeats: the mapping is final
                // (LOSS-MAP loss.band.detail-static, closure flow) — no ledger
                // entry. The band height is the row stride.
                let height = band_height_um(self.band_height(el), &nodes);
                let id = self.ids.alloc(non_empty(name).unwrap_or("detail"));
                let filter = self.filter.take();
                let node = v2build::node(id.clone(), NodeKind::Repeat)
                    .with_children(nodes)
                    .with_frame(frame_um(0, 0, self.content_w_um, height))
                    .with_repeat(v2build::repeat(collection, alias, Vec::new(), filter));
                self.data_band_ids.push(id);
                vec![node]
            }
            "GroupHeaderBand" | "GroupFooterBand" => {
                let label = non_empty(name).unwrap_or("group").to_string();
                let is_header = kind == "GroupHeaderBand";
                let condition = child(el, "Condition")
                    .and_then(|c| c.text())
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .map(str::to_string);
                // The break key rides the header band (the GroupHeaderBand's
                // Condition); a footer band pairs to its header level by name
                // and inherits the key.
                let key = if is_header {
                    match condition
                        .as_ref()
                        .and_then(|c| mrt_group_key(c))
                        .map(|key| self.canonical_root_ref(&key))
                    {
                        Some(key) => Some(key),
                        None => {
                            match condition {
                                Some(condition) => {
                                    self.ledger
                                        .open(
                                            "loss.group.key",
                                            label.clone(),
                                            "group condition does not lower to a field-value key",
                                        )
                                        .with_payload(condition);
                                }
                                None => {
                                    self.ledger.open(
                                        "loss.group.key",
                                        label.clone(),
                                        "group header has no Condition",
                                    );
                                }
                            }
                            // The band maps as a static body section (the
                            // pre-WP8 destination).
                            let mut band_refs = Vec::new();
                            let nodes = self.components(el, &mut band_refs);
                            if nodes.is_empty() {
                                return Vec::new();
                            }
                            let id = self.ids.alloc(non_empty(name).unwrap_or("group"));
                            return vec![self.band_section_from(el, nodes, id)];
                        }
                    }
                } else {
                    None
                };
                // WP8 (docs/FORMAT.md §Groups): the band collects into the
                // shell of the nearest data band; `attach_groups` pairs the
                // levels and attaches them to the repeat. WP23 (D014): the
                // content binds with that data band's loop alias, so
                // row-shaped data resolves the header/footer fields like the
                // detail band's. CE2: the alias belongs to the paired band's
                // declared source.
                let (prefix, source) = match group_band_member(el, is_header) {
                    Some(member) => {
                        let index = match self.source_index_for_head(&member) {
                            Some(index) => index,
                            None => self.sources.declare(
                                &mut self.data_sources,
                                &member,
                                "dataset",
                                Some(format!(
                                    "Stimulsoft data source '{member}' referenced by '{label}'"
                                )),
                                None,
                            ),
                        };
                        (
                            Some(self.sources.alias(index).to_string()),
                            Some(self.sources.id(index).to_string()),
                        )
                    }
                    None => (None, None),
                };
                let previous_prefix = std::mem::replace(&mut self.field_prefix, prefix);
                let previous_source = std::mem::replace(&mut self.field_source, source);
                let mut band_refs = Vec::new();
                let nodes = self.components(el, &mut band_refs);
                self.field_prefix = previous_prefix;
                self.field_source = previous_source;
                let band_node = if nodes.is_empty() {
                    None
                } else {
                    let id = self.ids.alloc(non_empty(name).unwrap_or("group"));
                    Some(self.band_section_from(el, nodes, id))
                };
                self.group_shells.push(GroupShell {
                    header: is_header,
                    label,
                    key,
                    band: band_node,
                    keep_together: attr(el, "KeepGroupTogether")
                        .is_some_and(|v| v == "True" || v == "true"),
                    start_new_page: attr(el, "StartNewPage")
                        .is_some_and(|v| v == "True" || v == "true"),
                    band_index: self.data_band_ids.len(),
                });
                Vec::new()
            }
            "OverlayBand" => {
                self.ledger.open(
                    "loss.geometry.overlay",
                    "OverlayBand",
                    "overlay band dropped (IR has no per-page overlay)",
                );
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// A framed band section: width = page content box, height = the band
    /// `ClientRectangle` (report units) or `max(y + height)` of the children.
    fn band_section_from(&self, el: X<'_, '_>, nodes: Vec<Node>, id: rpt_core::NodeId) -> Node {
        let height = band_height_um(self.band_height(el), &nodes);
        band_section(id, nodes, height, self.content_w_um)
    }

    /// Band height in source units (the `ClientRectangle` extent), if declared.
    fn band_height(&self, el: X<'_, '_>) -> Option<i64> {
        let rect = child(el, "ClientRectangle")
            .and_then(|c| c.text())
            .map(str::trim)
            .unwrap_or("");
        let h: f64 = rect.split(',').nth(3)?.trim().parse().ok()?;
        let (num, den) = self.unit_factors;
        Some(units::to_um(h, num, den))
    }

    // Static band roles map to static sections: the flow mapping is final
    // (LOSS-MAP loss.band.static, closure flow) — no ledger entry.
    fn static_band(&mut self, el: X<'_, '_>, base: &str, refs: &mut Vec<String>) -> Vec<Node> {
        self.static_band_role(el, base, refs, None)
    }

    /// A static band with an optional **inert** provenance role (rpts-v2 §6):
    /// `reportHeader`/`reportFooter` label the imported band without any
    /// evaluation semantics.
    fn static_band_role(
        &mut self,
        el: X<'_, '_>,
        base: &str,
        refs: &mut Vec<String>,
        role: Option<Role>,
    ) -> Vec<Node> {
        let nodes = self.components(el, refs);
        if nodes.is_empty() {
            return Vec::new();
        }
        let id = self.ids.alloc(base);
        let mut node = self.band_section_from(el, nodes, id);
        node.role = role;
        vec![node]
    }

    // Page bands become role sections (`pageHeader`/`pageFooter`): the
    // paginator stamps them on every page at their frame position (header at
    // the top of the content box, footer at the bottom). Components map per
    // element with their own frames; page-number tokens flip `showPageNumbers`.
    fn page_band(
        &mut self,
        band: X<'_, '_>,
        which: Running,
        name: &str,
        refs: &mut Vec<String>,
    ) -> Vec<Node> {
        let Some(components) = child(band, "Components") else {
            return Vec::new();
        };
        if !components.children().any(|c| c.is_element()) {
            return Vec::new();
        }
        let _ = name;
        let nodes = self.components(band, refs);
        if nodes.is_empty() {
            return Vec::new();
        }
        let height = band_height_um(self.band_height(band), &nodes);
        let id = self.ids.alloc(&format!("page-{}", which.name()));
        vec![band_role_section(
            id,
            nodes,
            height,
            self.content_w_um,
            self.content_h_um,
            which.role(),
        )]
    }
}

fn import_root(root: X<'_, '_>, source_name: &str) -> Result<ImportedProject, ImportError> {
    let mut ctx = Ctx {
        ledger: LossLedger::new(),
        catalog: FieldCatalog::default(),
        totals: TotalRegistry::new(),
        data_sources: v2build::DataSources::default(),
        content_w_um: 0,
        content_h_um: 0,
        ids: IdAlloc::default(),
        sources: Sources::default(),
        variables: HashMap::new(),
        unit: 0.254,
        unit_factors: units::HUNDREDTH_INCH,
        field_prefix: None,
        field_source: None,
        identifier_case: identifier_case(root),
        errors: Vec::new(),
        conditions_noted: false,
        style_map_noted: std::collections::HashSet::new(),
        expressions_noted: false,
        sorts_noted: false,
        group_shells: Vec::new(),
        data_band_ids: Vec::new(),
        asset_index: HashMap::new(),
        filter: None,
    };

    if let Some(unit) = child(root, "ReportUnit").and_then(|u| u.text()) {
        let (factor, approx) = unit_factor(unit);
        if approx {
            return Err(ImportError::new(
                "decode.value-unsupported",
                "ReportUnit",
                format!("ReportUnit '{unit}' is not a supported unit"),
            ));
        }
        ctx.unit = factor;
        ctx.unit_factors = unit_factors(unit);
    } else {
        // The Stimulsoft default unit is hundredths of an inch: a documented
        // format default, recorded as a typed warning (never a coverage row).
        ctx.ledger.diagnostic(
            "decode.unit-default",
            "ReportUnit",
            "ReportUnit missing; hundredths of inch assumed",
        );
    }

    ctx.collect_dictionary(root);

    let pages = child(root, "Pages")
        .map(|p| p.children().filter(|c| c.is_element()).collect::<Vec<X>>())
        .unwrap_or_default();
    if pages.len() > 1 {
        ctx.ledger.open(
            "loss.geometry.extra-pages",
            "Pages",
            format!(
                "{} extra page(s) flow into the same document (IR v0 has a single page setup)",
                pages.len() - 1
            ),
        );
    }

    let page_setup = page_setup(&pages, ctx.unit, &mut ctx.ledger)?;
    let (content_w_mm, content_h_mm) = content_box_mm(&page_setup);
    ctx.content_w_um = units::mm_to_um(content_w_mm);
    ctx.content_h_um = units::mm_to_um(content_h_mm);

    let mut out: Vec<Node> = Vec::new();
    if pages.is_empty() {
        return Err(ImportError::new(
            "import.no-body",
            "Report",
            "no <Pages> found; the source is not a printable report",
        ));
    }
    for page in &pages {
        let Some(components) = child(*page, "Components") else {
            continue;
        };
        let mut loose: Vec<Node> = Vec::new();
        for component in components.children().filter(|c| c.is_element()) {
            let kind = attr(component, "type").unwrap_or("");
            let mut refs = Vec::new();
            if is_band_kind(kind) {
                out.extend(ctx.component(component, &mut refs));
            } else {
                loose.extend(ctx.component(component, &mut refs));
            }
        }
        // WP8: the collected group shells pair to their data-band repeat.
        ctx.attach_groups(&mut out);
        if !loose.is_empty() {
            // Page-level components → body section: the flow mapping is final
            // (LOSS-MAP loss.band.static, closure flow) — no ledger entry. The
            // section height = max(y + height) of the children.
            let height = band_height_um(None, &loose);
            out.push(band_section(
                ctx.ids.alloc("page-content"),
                loose,
                height,
                ctx.content_w_um,
            ));
        }
    }

    let mut document = v2build::node(NodeId::new("root").expect("literal id"), NodeKind::Section)
        .with_frame(frame_um(0, 0, ctx.content_w_um, 0));
    if !out.is_empty() {
        document.children = Some(out);
    }

    let meta = v2build::meta(
        "mrt",
        source_name.to_string(),
        child(root, "ReportDescription")
            .and_then(|d| d.text())
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(str::to_string),
    );

    let page_setup = PageSetup {
        running_header: None,
        running_footer: None,
        show_page_numbers: None,
        columns: None,
        ..page_setup
    };

    // D018 / CE3: every declared variable becomes an executable report-scope
    // definition — used or not. A definition whose value cannot lower fails the
    // import loudly (no silent drop, no fake binding).
    let declared: Vec<(String, String)> = {
        let mut entries: Vec<(String, String)> = ctx
            .variables
            .iter()
            .map(|(name, info)| (name.clone(), info.value.clone()))
            .collect();
        entries.sort();
        entries
    };
    let mut variables: Vec<rpt_core::v2::VariableDef> = Vec::new();
    let mut failed_variables: Vec<String> = Vec::new();
    for (name, value) in declared {
        let id = crate::totals::sanitize_total_id(&name);
        let raw = value
            .trim()
            .trim_start_matches('{')
            .trim_end_matches('}')
            .trim()
            .to_string();
        let expr = match ctx.map_token(&raw, &format!("variable {name}")) {
            Expr::Field(path) => rpt_core::Expr {
                lang: "rhai".to_string(),
                source: format!(
                    "field(\"{}\")",
                    path.replace('\\', "\\\\").replace('"', "\\\"")
                ),
            },
            Expr::Script(source) => rpt_core::Expr {
                lang: "rhai".to_string(),
                source,
            },
            Expr::Total(_) | Expr::PageToken(_) | Expr::Dropped => {
                failed_variables.push(name.clone());
                continue;
            }
        };
        variables.push(rpt_core::v2::VariableDef {
            id,
            name,
            expr,
            scope: rpt_core::v2::VariableScope::Report,
            initial: None,
            reset_on: None,
        });
    }
    if !failed_variables.is_empty() {
        return Err(ImportError::new(
            "import.unsupported-construct",
            "Dictionary.Variables",
            format!(
                "variable definitions could not be lowered: {}",
                failed_variables.join(", ")
            ),
        ));
    }

    // CE2 (D019): the dictionary sources project into the IR after the band
    // walk — usage-added columns (relation paths included) join the model.
    ctx.finish_sources();

    let Ctx {
        ledger,
        catalog,
        totals,
        data_sources,
        errors,
        ..
    } = ctx;

    if let Some(first) = errors.into_iter().next() {
        return Err(first);
    }

    if document.children.is_none() {
        return Err(ImportError::new(
            "import.empty-body",
            "document",
            "the report body mapped no content; the source carries no printable body",
        ));
    }

    let ir = v2build::project(v2build::ProjectParts {
        meta,
        page_setup,
        fields: catalog.fields,
        document,
        totals: totals.finish(),
        data_sources: data_sources.into_vec(),
        variables,
        decisions: Vec::new(),
    });
    v2build::finish(ir, ledger, source_name)
}

fn page_setup<'a, 'input>(
    pages: &[X<'a, 'input>],
    unit: f64,
    ledger: &mut LossLedger,
) -> Result<PageSetup, ImportError> {
    let (mut w, mut h) = (210.0_f64, 297.0_f64);
    let (mut top, mut right, mut bottom, mut left) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    let Some(page) = pages.first().copied() else {
        // The body side already failed with `import.no-body`.
        ledger.diagnostic(
            "decode.page-default",
            "Pages",
            "no page found; default A4 page used",
        );
        return Ok(PageSetup {
            size: PageSize::Preset(PresetSize::A4),
            margins: Margins {
                top: mm(0.0),
                right: mm(0.0),
                bottom: mm(0.0),
                left: mm(0.0),
            },
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
            columns: None,
            grid: None,
        });
    };
    let width = child(page, "PageWidth").and_then(|n| n.text());
    let height = child(page, "PageHeight").and_then(|n| n.text());
    match (width, height) {
        (Some(wv), Some(hv)) => {
            w = to_mm(wv, unit, "PageWidth")?;
            h = to_mm(hv, unit, "PageHeight")?;
        }
        _ => {
            let paper = child(page, "PaperSize")
                .and_then(|n| n.text())
                .map(str::trim)
                .unwrap_or("");
            if paper.is_empty() {
                ledger.diagnostic(
                    "decode.page-default",
                    "PaperSize",
                    "page has no size; A4 assumed",
                );
            } else if let Some((wv, hv)) = paper_size_mm(paper) {
                w = wv;
                h = hv;
            } else {
                return Err(ImportError::new(
                    "decode.value-unsupported",
                    "PaperSize",
                    format!("PaperSize '{paper}' is not a supported paper size"),
                ));
            }
        }
    }
    if let Some(margins) = child(page, "Margins").and_then(|m| m.text()) {
        let parts: Vec<&str> = margins.split(',').collect();
        // StiMargins serialize as "Left,Top,Right,Bottom".
        for (slot, index) in [
            (&mut left, 0usize),
            (&mut top, 1usize),
            (&mut right, 2usize),
            (&mut bottom, 3usize),
        ] {
            if let Some(raw) = parts.get(index) {
                *slot = to_mm(raw.trim(), unit, "Margins")?;
            }
        }
    }
    Ok(PageSetup {
        size: page_size(w, h),
        margins: Margins {
            top: mm(top),
            right: mm(right),
            bottom: mm(bottom),
            left: mm(left),
        },
        running_header: None,
        running_footer: None,
        show_page_numbers: None,
        columns: None,
        grid: None,
    })
}

fn to_mm(raw: &str, unit: f64, label: &str) -> Result<f64, ImportError> {
    match raw.parse::<f64>() {
        Ok(v) => Ok(v * unit),
        Err(_) => Err(ImportError::new(
            "decode.value-unparseable",
            label,
            format!("{label} '{raw}' unparseable"),
        )),
    }
}

#[derive(Default)]
struct FrxStyleLike {
    font: Option<String>,
    size: Option<f64>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
}

impl FrxStyleLike {
    /// The closed `NodeStyle` projection of a parsed font string (WP6).
    fn into_node_style(self) -> rpt_core::NodeStyle {
        rpt_core::NodeStyle {
            font_family: self.font,
            font_size: self.size.filter(|s| *s > 0.0).map(round1),
            bold: self.bold.filter(|b| *b),
            italic: self.italic.filter(|b| *b),
            underline: self.underline.filter(|b| *b),
            strike: self.strike.filter(|b| *b),
            ..rpt_core::NodeStyle::default()
        }
    }
}

// Font string: "Segoe UI,9.75,Regular,Point,False,204" or "Arial,16,Bold"
// (XML form uses commas; the JSON form uses semicolons: ";9;;").
fn apply_font(raw: &str, style: &mut FrxStyleLike) {
    let parts: Vec<&str> = raw.split([',', ';']).collect();
    if parts.is_empty() {
        return;
    }
    let name = parts[0].trim();
    if !name.is_empty() {
        style.font = Some(name.to_string());
    }
    if parts.len() > 1
        && let Ok(size) = parts[1].trim().parse::<f64>()
    {
        style.size = Some(size);
    }
    for part in parts.iter().skip(2) {
        match part.trim() {
            "Bold" => style.bold = Some(true),
            "Italic" => style.italic = Some(true),
            "Underline" => style.underline = Some(true),
            "Strikeout" => style.strike = Some(true),
            _ => {}
        }
    }
}

// "[158:158:158]" (XML) or "solid:102,77,38" (JSON) → rgb(...); named colors
// pass through; empty brushes map to nothing.
fn brush_color(raw: Option<&str>) -> Option<String> {
    let raw = non_empty(raw?)?;
    if let Some(colors) = raw.strip_prefix("solid:") {
        let parts: Vec<&str> = colors.split(',').collect();
        if parts.len() >= 3 {
            let (r, g, b) = (parts[0].trim(), parts[1].trim(), parts[2].trim());
            if r.chars().all(|c| c.is_ascii_digit())
                && g.chars().all(|c| c.is_ascii_digit())
                && b.chars().all(|c| c.is_ascii_digit())
            {
                return Some(format!("rgb({r}, {g}, {b})"));
            }
        }
        return None;
    }
    if raw.starts_with('[') && raw.ends_with(']') {
        let inner = &raw[1..raw.len() - 1];
        let parts: Vec<&str> = inner.split(':').collect();
        if parts.len() >= 3 {
            let (r, g, b) = (parts[0].trim(), parts[1].trim(), parts[2].trim());
            if r.chars().all(|c| c.is_ascii_digit())
                && g.chars().all(|c| c.is_ascii_digit())
                && b.chars().all(|c| c.is_ascii_digit())
            {
                return Some(format!("rgb({r}, {g}, {b})"));
            }
        }
        return None;
    }
    Some(raw.to_string())
}

/// The lowering host for mrt expressions (docs/EXPRESSIONS.md §2.5): bare and
/// dotted identifier chains map onto the cursor (`field`/`param`); aggregates
/// register a `totals[]` entry and return its id.
struct MrtExprHost<'a> {
    ctx: &'a mut Ctx,
    refs: Vec<String>,
}

impl crate::expr::Host for MrtExprHost<'_> {
    fn map_ref(
        &mut self,
        at: usize,
        src: &[char],
    ) -> Option<Result<crate::expr::parser::Mapped, crate::expr::LowerError>> {
        let mut i = at;
        while matches!(src.get(i), Some(c) if c.is_whitespace()) {
            i += 1;
        }
        let start = i;
        if !src
            .get(i)
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_')
        {
            return None;
        }
        while matches!(
            src.get(i),
            Some(c) if c.is_ascii_alphanumeric() || *c == '_' || *c == '.'
        ) {
            i += 1;
        }
        let candidate: String = src[start..i].iter().collect();
        let end = start + candidate.chars().count();
        match self.map_identifier(&candidate, end)? {
            Ok(mapped) => Some(Ok(mapped)),
            Err(err) => Some(Err(err)),
        }
    }

    fn register_aggregate(&mut self, kind: TotalKind, field_path: &str, hint: &str) -> String {
        if field_path.trim().is_empty() {
            return String::new();
        }
        let shape = format!("{}|{}|report|", kind.as_str(), field_path);
        let id = self.ctx.totals.ensure(
            &shape,
            Some(&crate::totals::sanitize_total_id(&format!("expr-{hint}"))),
            kind,
            field_path,
            TotalScope::Report,
            None,
        );
        self.refs.push(field_path.to_string());
        id
    }
}

impl MrtExprHost<'_> {
    fn map_identifier(
        &mut self,
        candidate: &str,
        end: usize,
    ) -> Option<Result<crate::expr::parser::Mapped, crate::expr::LowerError>> {
        if candidate.contains('.') {
            let column = self.ctx.relation_path(candidate);
            let path = self.ctx.bind_field(&column);
            self.refs.push(path.clone());
            return Some(Ok(mapped(format!("field(\"{path}\")"), path, end)));
        }
        let param = format!("?{candidate}");
        if self.ctx.catalog.contains(&param) {
            return Some(Ok(mapped(format!("param(\"{candidate}\")"), param, end)));
        }
        if self.ctx.catalog.contains(candidate) {
            let path = self.ctx.bind_field(candidate);
            self.refs.push(path.clone());
            return Some(Ok(mapped(format!("field(\"{path}\")"), path, end)));
        }
        None
    }
}

fn mapped(script: String, path: String, end: usize) -> crate::expr::parser::Mapped {
    crate::expr::parser::Mapped { script, path, end }
}

/// The formula-family Open row of a lowering failure: fieldless tokens
/// have no field reference, compounds do.
fn formula_catalog(refs: &[String]) -> &'static str {
    if refs.is_empty() {
        "loss.formula.fieldless"
    } else {
        "loss.formula.compound"
    }
}

// Identifier chains inside a token; dotted chains are field references
// (declared or not - undeclared heads bind with an approximation note).
fn scan_field_refs(token: &str) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    let chars: Vec<char> = token.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if !chars[i].is_ascii_alphabetic() && chars[i] != '_' {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len()
            && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '.')
        {
            i += 1;
        }
        let candidate: String = chars[start..i].iter().collect();
        let trimmed = candidate.trim_end_matches('.');
        if trimmed.contains('.')
            && trimmed.split('.').all(|p| !p.is_empty())
            && !refs.iter().any(|r| r == trimmed)
        {
            refs.push(trimmed.to_string());
        }
    }
    refs
}

// Variable CSV values escape bytes as _x00XX_ (e.g. _x0022_ = '"').
fn decode_csv_escapes(value: &str) -> String {
    if !value.contains("_x00") {
        return value.to_string();
    }
    let mut out = String::new();
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '_' && chars.get(i + 1) == Some(&'x') {
            let hex: String = chars[i + 2..(i + 6).min(chars.len())].iter().collect();
            if hex.len() == 4
                && hex.chars().all(|c| c.is_ascii_hexdigit())
                && let Ok(cp) = u32::from_str_radix(&hex, 16)
                && let Some(c) = char::from_u32(cp)
            {
                out.push(c);
                i += 7;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn list_count(el: X<'_, '_>, name: &str) -> usize {
    child(el, name)
        .map(|list| list.children().filter(|c| c.is_element()).count())
        .unwrap_or(0)
}

/// The class name of a serialized element without the per-instance numeric
/// suffix (`ClusteredColumnSeries1` → `ClusteredColumnSeries`).
fn trim_trailing_digits(name: &str) -> &str {
    name.trim_end_matches(|c: char| c.is_ascii_digit())
}

fn is_band_kind(kind: &str) -> bool {
    matches!(
        kind,
        "PageHeaderBand"
            | "PageFooterBand"
            | "ReportTitleBand"
            | "ReportSummaryBand"
            | "ColumnHeaderBand"
            | "ColumnFooterBand"
            | "HeaderBand"
            | "FooterBand"
            | "DataBand"
            | "GroupHeaderBand"
            | "GroupFooterBand"
            | "ChildBand"
            | "OverlayBand"
    )
}

fn component_kind(kind: &str) -> &'static str {
    match kind {
        "Image" => "image",
        "Chart" => "chart",
        "Shape" => "shape",
        "CheckBox" => "checkbox",
        "BarCode" => "barcode",
        "CrossTab" => "cross tab",
        "Table" => "table",
        "Gauge" => "gauge",
        "Map" => "map",
        "RichText" => "rich text",
        "Sparkline" => "sparkline",
        "ZipCode" => "zip code",
        _ => "component",
    }
}

#[derive(Clone, Copy)]
enum Running {
    Header,
    Footer,
}

impl Running {
    fn name(self) -> &'static str {
        match self {
            Self::Header => "header",
            Self::Footer => "footer",
        }
    }

    fn role(self) -> Role {
        match self {
            Self::Header => Role::PageHeader,
            Self::Footer => Role::PageFooter,
        }
    }
}

fn child<'a, 'input>(n: X<'a, 'input>, name: &str) -> Option<X<'a, 'input>> {
    n.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

fn children<'a, 'input>(n: X<'a, 'input>, name: &str) -> Vec<X<'a, 'input>> {
    n.children()
        .filter(|c| c.is_element() && c.tag_name().name() == name)
        .collect()
}

fn attr<'a, 'input>(n: X<'a, 'input>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

// Child element text that is present and non-blank (trimmed).
fn text_non_empty<'a, 'input>(n: X<'a, 'input>, name: &str) -> Option<&'a str> {
    child(n, name)
        .and_then(|c| c.text())
        .filter(|v| !v.trim().is_empty())
}

/// One part of a text component: a literal or a `{token}` (D014 / WP5).
enum TextPart {
    Literal(String),
    Token(String),
}

/// Interleaved split of a Stimulsoft text: literals keep their order between
/// tokens.
fn split_parts(raw: &str) -> Vec<TextPart> {
    let mut parts = Vec::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    let mut literal = String::new();
    while i < chars.len() {
        if chars[i] == '{' {
            let mut depth = 1usize;
            let start = i + 1;
            let mut j = start;
            while j < chars.len() && depth > 0 {
                match chars[j] {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            if depth == 0 {
                if !literal.trim().is_empty() {
                    parts.push(TextPart::Literal(literal.trim().to_string()));
                }
                literal = String::new();
                parts.push(TextPart::Token(
                    chars[start..j - 1].iter().collect::<String>(),
                ));
                i = j;
                continue;
            }
        }
        literal.push(chars[i]);
        i += 1;
    }
    if !literal.trim().is_empty() {
        parts.push(TextPart::Literal(literal.trim().to_string()));
    }
    parts
}

/// Escape a literal for a Rhai string expression.
fn escape_script_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            other => out.push(other),
        }
    }
    out
}

/// The page-token template of a Stimulsoft page-number token (WP6 Pagina).
fn page_token_template(token: &str) -> &'static str {
    match token.trim() {
        "PageNofM" => "{page} / {pages}",
        "TotalPageCount" => "{pages}",
        _ => "{page}",
    }
}
/// A Stimulsoft group `Condition`: one plain `{Source.Column}` (or `{Column}`)
/// token lowers to a row-relative key path; anything else stays `Open` with
/// its payload.
fn mrt_group_key(condition: &str) -> Option<String> {
    let trimmed = condition.trim();
    let inner = trimmed.strip_prefix('{')?.strip_suffix('}')?;
    if inner.is_empty() || inner.contains('{') || inner.contains('}') {
        return None;
    }
    Some(inner.to_string())
}

/// The level-matching key a group header band and its footer share: the band
/// name with its Header/Footer token removed once (the rpt-rs pairing
/// convention).
fn group_area_key(name: &str, token: &str) -> String {
    name.replacen(token, "", 1)
}

/// The loop alias a group shell's content binds with (WP23, D014): the
/// `DataBand` the shell pairs with is its nearest sibling in print order (a
/// header leans forward, a footer backward; the other direction is the
/// fallback for serializers that store the header after the data band).
/// `None` when no data-band sibling exists — the content stays unqualified
/// like any other static band.
fn group_band_member(band: X<'_, '_>, header: bool) -> Option<String> {
    let data_band = nearest_data_band(band, header)?;
    Some(
        child(data_band, "DataSourceName")
            .and_then(|d| d.text())
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .unwrap_or("data-band-rows")
            .to_string(),
    )
}

/// The nearest sibling `DataBand` a group shell pairs with (WP23): preferred
/// direction first (headers forward, footers backward), the other direction as
/// the fallback.
fn nearest_data_band<'a, 'input>(band: X<'a, 'input>, header: bool) -> Option<X<'a, 'input>> {
    fn scan<'a, 'input>(mut node: Option<X<'a, 'input>>, next: bool) -> Option<X<'a, 'input>> {
        while let Some(current) = node {
            if attr(current, "type") == Some("DataBand") {
                return Some(current);
            }
            node = if next {
                current.next_sibling_element()
            } else {
                current.prev_sibling_element()
            };
        }
        None
    }
    let (preferred, fallback) = if header {
        (
            scan(band.next_sibling_element(), true),
            scan(band.prev_sibling_element(), false),
        )
    } else {
        (
            scan(band.prev_sibling_element(), false),
            scan(band.next_sibling_element(), true),
        )
    };
    preferred.or(fallback)
}
