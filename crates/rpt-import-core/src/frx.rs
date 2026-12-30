//! FastReport .NET (`.frx` XML) → Project IR.
//!
//! `.frx` is a plain XML band model (no namespace; the root is `<Report>`).
//! The import is **positioned** (schema `"1"`): page attributes
//! PaperWidth/PaperHeight and margins are millimeters; band/object
//! Left/Top/Width/Height are screen pixels at 96 dpi (1 mm = 3.7795 px) and
//! become `frame {x, y, width, height}` in mm through `rpt-core::units`.
//! Shapes:
//! - `ReportPage` (first one maps, extras reported) → `pageSetup`; `Columns > 1`
//!   → `pageSetup.columns` (down-then-across).
//! - `Dictionary`: `TableDataSource`/`BusinessObjectDataSource` columns declare
//!   `fields[]` (.NET DataType → IR type) and the declared query text rides
//!   inert in `dataSources[]` (execution stays with the host); `Parameter` →
//!   `?P` fields, `Total` → aggregate usages approximated to their single
//!   field. Relations are dropped, reported.
//! - Bands on the page print in declaration order and become framed sections:
//!   `ReportTitleBand` / `ReportSummaryBand` → sections with inert
//!   `reportHeader`/`reportFooter` roles; `ColumnHeaderBand`/
//!   `ColumnFooterBand`/`DataHeaderBand`/`DataFooterBand`/`ChildBand` →
//!   sections (noted); `PageHeaderBand`/`PageFooterBand` → sections with
//!   `role: "pageHeader"`/`"pageFooter"` stamped on every page
//!   (`[PageN]`-style tokens → `showPageNumbers`); `DataBand` → one `repeat`
//!   over its `DataSource` (row stride = the band height);
//!   `GroupHeaderBand`/`GroupFooterBand` → the repeat's `groups[]` (WP8) with
//!   their content bound to the paired data band's loop alias (WP23);
//!   `OverlayBand` dropped.
//! - `TextObject` → text/field nodes: `[DataSource.Column]` tokens → bindings
//!   (qualified refs de-qualify to the column when the prefix is a declared
//!   data source); literals + one token → field (approximated); several tokens
//!   or no field → dropped. Named `<Style>`s and `EvenStyle` references resolve
//!   into `styleHints`; `Format` strings are dropped, reported. Non-text
//!   objects (Picture, Table, Matrix, Shape, Barcode, …) and `SubreportObject`
//!   placeholders are reported.

use rpt_core::v2::{
    BarcodeSymbology, Field, FieldType as V2FieldType, GroupDef, Node, PageSetup, Role,
};
use rpt_core::{
    CheckboxDef, FieldType, Margins, NodeId, NodeKind, PageSize, PresetSize, SortDir, TotalKind,
    TotalScope, units,
};
use std::collections::HashMap;
type X<'a, 'input> = roxmltree::Node<'a, 'input>;

/// The .NET lowering dialect (docs/EXPRESSIONS.md): C# operators already match
/// Rhai; member calls spot custom methods (`foreignRuntime`), BCL `Math` is
/// ring 2. Token languages are display templates: indices are 0-based.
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
    ensure_xml_nesting, frame_um, mm, non_empty, page_size, round1,
};
use crate::v2build;
use crate::{ImportError, ImportedProject, LossLedger, out_of_scope};

pub struct FrxImportOptions {
    pub source_name: String,
}

/// Probe: `Ok(())` when the bytes parse as a FastReport template; `Err(reason)` otherwise.
pub fn probe_frx(bytes: &[u8]) -> Result<(), String> {
    let text = decode_text(bytes)?;
    ensure_xml_nesting(&text).map_err(|error| error.message)?;
    let doc = roxmltree::Document::parse(&text).map_err(|err| format!("XML parse error: {err}"))?;
    check_root(doc.root_element())
}

pub fn import_frx(
    bytes: &[u8],
    options: &FrxImportOptions,
) -> Result<ImportedProject, ImportError> {
    let text = decode_text(bytes)?;
    ensure_xml_nesting(&text)?;
    let doc = roxmltree::Document::parse(&text).map_err(|err| {
        ImportError::new(
            ImportError::INVALID_SOURCE,
            "source",
            format!("XML parse error: {err}"),
        )
    })?;
    check_root(doc.root_element())?;
    import_root(doc.root_element(), &options.source_name)
}

fn check_root(root: X<'_, '_>) -> Result<(), String> {
    let local = root.tag_name().name();
    if local != "Report" {
        return Err(format!("root element is '{local}', expected 'Report'"));
    }
    let has_shape = child(root, "Dictionary").is_some() || child(root, "ReportPage").is_some();
    if !has_shape {
        return Err(
            "root element 'Report' has neither a Dictionary nor a ReportPage (not a FastReport template)"
                .to_string(),
        );
    }
    Ok(())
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

// .frx object geometry is in screen pixels at 96 dpi → integer µm through
// the units module (exact 3-decimal mm).
fn px96_um(px: f64) -> i64 {
    units::px96_to_um(px)
}

fn attr_num(el: X<'_, '_>, name: &str) -> f64 {
    attr(el, name)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// The positioned frame of a band object: Left/Top/Width/Height attributes
/// (px@96), relative to the parent band content box. Absent attributes are 0.
fn object_frame(el: X<'_, '_>) -> rpt_core::Frame {
    frame_um(
        px96_um(attr_num(el, "Left")),
        px96_um(attr_num(el, "Top")),
        px96_um(attr_num(el, "Width")),
        px96_um(attr_num(el, "Height")),
    )
}
enum Expr {
    Field(String),
    /// A mapped aggregate usage: the value is the totals[] entry with this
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

    /// Exact-first/unique case-insensitive lookup of a declared parameter path
    /// (`?Name`). FastReport resolves data items case-insensitively
    /// (`Report.cachedDataItems` uses an invariant-culture ignore-case table);
    /// a case-only ambiguity is never guessed.
    fn resolve_param(&self, name: &str) -> Option<String> {
        let param = format!("?{name}");
        if self.by_path.contains_key(&param) {
            return Some(param);
        }
        let mut matches = self.by_path.keys().filter(|key| {
            key.strip_prefix('?')
                .is_some_and(|declared| declared.eq_ignore_ascii_case(name))
        });
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some(first.clone())
    }

    /// Exact-first/unique case-insensitive catalog lookup for bare identifiers
    /// in lowered formulas; an ambiguous case-only path resolves to nothing.
    fn resolve_key(&self, path: &str) -> Option<String> {
        if self.by_path.contains_key(path) {
            return Some(path.to_string());
        }
        let mut matches = self
            .by_path
            .keys()
            .filter(|key| key.eq_ignore_ascii_case(path));
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some(first.clone())
    }
}

/// Resolution of one root-scope reference (no enclosing data band).
enum RootRef {
    /// Qualified reference to a declared source column.
    Declared {
        path: String,
        source: usize,
        column: String,
        kind: V2FieldType,
    },
    /// Qualified reference whose column the source did not declare.
    Missing {
        path: String,
        source: usize,
        column: String,
    },
    /// Bare column reference resolved across all declared sources.
    Bare {
        path: String,
        kind: Option<V2FieldType>,
    },
    /// Unknown or case-only ambiguous reference: authored spelling kept.
    Unresolved { path: String, ambiguous: bool },
}

#[derive(Default, Clone)]
struct FrxStyle {
    font: Option<String>,
    size: Option<f64>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    align: Option<String>,
    v_align: Option<rpt_core::VAlign>,
    color: Option<String>,
    background: Option<String>,
}

impl FrxStyle {
    /// The closed `NodeStyle` projection of a merged attribute set (WP6).
    fn into_node_style(self) -> rpt_core::NodeStyle {
        rpt_core::NodeStyle {
            font_family: self.font,
            font_size: self.size.filter(|s| *s > 0.0).map(round1),
            bold: self.bold.filter(|b| *b),
            italic: self.italic.filter(|b| *b),
            underline: self.underline.filter(|b| *b),
            strike: self.strike.filter(|b| *b),
            h_align: self.align.as_deref().map(|a| match a {
                "left" => rpt_core::HAlign::Left,
                "center" => rpt_core::HAlign::Center,
                "right" => rpt_core::HAlign::Right,
                _ => rpt_core::HAlign::Justify,
            }),
            v_align: self.v_align,
            color: self.color,
            background: self.background,
            ..rpt_core::NodeStyle::default()
        }
    }
}

fn merge_style(parent: FrxStyle, own: FrxStyle) -> FrxStyle {
    FrxStyle {
        font: own.font.or(parent.font),
        size: own.size.or(parent.size),
        bold: own.bold.or(parent.bold),
        italic: own.italic.or(parent.italic),
        underline: own.underline.or(parent.underline),
        strike: own.strike.or(parent.strike),
        align: own.align.or(parent.align),
        v_align: own.v_align.or(parent.v_align),
        color: own.color.or(parent.color),
        background: own.background.or(parent.background),
    }
}

struct Ctx {
    ledger: LossLedger,
    catalog: FieldCatalog,
    totals: TotalRegistry,
    /// Declarative, inert data contract (rpts-v2 §9): the dictionary sources
    /// and their query text, never executed (D006/D010).
    data_sources: v2build::DataSources,
    /// Page content box in µm (frames are relative to it).
    content_w_um: i64,
    content_h_um: i64,
    ids: IdAlloc,
    /// The declared dictionary sources and their columns (CE2, D019).
    sources: Sources,
    /// Dictionary `Total` definitions keyed by name. `mapped` collects the
    /// names whose usages lowered into `totals[]`; the leftovers keep the
    /// definitions row alive at the end of the import.
    total_defs: HashMap<String, FrxTotalDef>,
    total_defs_mapped: Vec<String>,
    styles: HashMap<String, FrxStyle>,
    style_missing_noted: Vec<String>,
    /// Source style attributes outside the closed `NodeStyle` struct already
    /// noted (`loss.style.map`, one row per distinct attribute — WP6).
    style_map_noted: std::collections::HashSet<String>,
    field_prefix: Option<String>,
    /// The data source the loop alias belongs to while the band lowers: the
    /// column type and the model path resolve against it (CE2).
    field_source: Option<String>,
    /// Group shells (WP8): bands collected around a data band, paired to the
    /// band's repeat by `attach_groups` after the page walk.
    group_shells: Vec<GroupShell>,
    /// The repeat nodes the data bands created (the pairing anchor): index =
    /// creation order, value = the v2 node id.
    data_band_ids: Vec<NodeId>,
    /// Embedded media (D014 / WP9, docs/FORMAT.md §Images): `PictureObject`
    /// payloads carrying bytes become self-contained `data:` image sources.
    asset_index: HashMap<String, String>,
    /// Row filter (D014 / WP11, docs/FORMAT.md §Filters): the data band's
    /// `Filter` lowers (.NET dialect) into its repeat's record selection — a
    /// formula that does not lower keeps the Open row with the payload.
    filter: Option<rpt_core::Expr>,
    /// Structured failures collected during the walk (D018 / CE4): the import
    /// aborts after the walk and produces nothing.
    errors: Vec<ImportError>,
}

/// One collected group band (header or footer) with its parsed key and the
/// repeat index it surrounds (`band_index` = the number of repeats created
/// before it: a header precedes its data band, a footer follows it).
struct GroupShell {
    header: bool,
    label: String,
    key: Option<String>,
    band: Option<Node>,
    repeat_header: bool,
    start_new_page: bool,
    band_index: usize,
}

/// One Dictionary `Total` definition (`<Total Name= TotalType= Expression=
/// Evaluator=>`). FastReport's default `TotalType` is `Sum`.
#[derive(Debug, Clone)]
struct FrxTotalDef {
    total_type: String,
    expression: Option<String>,
}

/// FastReport `TotalType` → the fixed WP4 kind list. Count is absent on
/// purpose: FastReport's Count semantics over a non-empty expression are
/// undocumented, so the construct keeps its `Open` row.
fn frx_total_kind(total_type: &str) -> Option<TotalKind> {
    Some(match total_type.trim().to_ascii_lowercase().as_str() {
        "sum" => TotalKind::Sum,
        "min" => TotalKind::Min,
        "max" => TotalKind::Max,
        "average" | "avg" => TotalKind::Avg,
        _ => return None,
    })
}

impl Ctx {
    fn collect_dictionary(&mut self, root: X<'_, '_>) {
        let Some(dict) = child(root, "Dictionary") else {
            return;
        };
        // Execution stays with the host (D010); the declared query text is
        // kept inert in `dataSources[]` (rpts-v2 §9).
        let data_source_count = children(dict, "TableDataSource").len()
            + children(dict, "BusinessObjectDataSource").len();
        if data_source_count > 0 {
            self.ledger.out_of_scope(
                "loss.data.connections",
                "Dictionary",
                out_of_scope::HOST_DATA,
                "database connections and data source execution stay with the host (query text declared inert in dataSources)",
            );
        }
        let mut unknown_types = 0usize;
        for ds in children(dict, "TableDataSource")
            .into_iter()
            .chain(children(dict, "BusinessObjectDataSource"))
        {
            let name = attr(ds, "Name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            let query = ["SelectCommand", "CommandText", "Query"]
                .iter()
                .find_map(|tag| child(ds, tag))
                .and_then(|n| n.text())
                .map(str::trim)
                .filter(|query| !query.is_empty())
                .map(str::to_string);
            let index = self.sources.declare(
                &mut self.data_sources,
                &name,
                "sql",
                Some(format!("FastReport data source '{name}'")),
                query,
            );
            for column in children(ds, "Column") {
                let column_name = attr(column, "Name").unwrap_or("").trim();
                if column_name.is_empty() {
                    continue;
                }
                // FastReport's column may declare an alias; the alias is the
                // row property the report binds, so it names the model segment.
                let alias = attr(column, "Alias")
                    .or_else(|| attr(column, "alias"))
                    .map(str::trim)
                    .filter(|alias| !alias.is_empty());
                let column_name = alias.unwrap_or(column_name);
                let data_type = attr(column, "DataType").unwrap_or("");
                let (kind, approx) = dotnet_type(data_type);
                if approx {
                    unknown_types += 1;
                }
                // Columns are namespaced per source (CE2): the same name in
                // two sources stays two declarations, and a repeated
                // declaration inside one source merges.
                self.sources
                    .add_column(index, column_name, v2build::field_type(kind));
            }
        }
        if unknown_types > 0 {
            self.ledger.open(
                "loss.format.field-types",
                "Dictionary",
                format!("{unknown_types} column(s) have an unsupported DataType; typed as string"),
            );
        }
        if child(dict, "Relations").is_some() {
            self.ledger.open(
                "loss.data.relations",
                "Relations",
                "dictionary relations dropped (IR carries no relation info)",
            );
        }

        for parameter in children(dict, "Parameter") {
            let name = attr(parameter, "Name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            let (kind, approx) = dotnet_type(attr(parameter, "DataType").unwrap_or(""));
            if approx {
                self.ledger.open(
                    "loss.param.types",
                    format!("?{name}"),
                    format!(
                        "parameter '{name}' DataType '{}' treated as string",
                        attr(parameter, "DataType").unwrap_or("")
                    ),
                );
            }
            self.catalog.add(format!("?{name}"), kind, None);
        }

        for total in children(dict, "Total") {
            let name = attr(total, "Name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            let expression = attr(total, "Expression")
                .map(str::trim)
                .filter(|e| !e.is_empty());
            self.total_defs.insert(
                name,
                FrxTotalDef {
                    total_type: attr(total, "TotalType").unwrap_or("Sum").trim().to_string(),
                    expression: expression.map(str::to_string),
                },
            );
        }
    }

    fn collect_styles(&mut self, root: X<'_, '_>) {
        let Some(styles) = child(root, "Styles") else {
            return;
        };
        for s in children(styles, "Style") {
            let name = attr(s, "Name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            if self.styles.contains_key(&name) {
                self.ledger.diagnostic(
                    "style.duplicate",
                    name.clone(),
                    format!("style '{name}' is declared more than once; using the first"),
                );
                continue;
            }
            let style = self.style_attrs(s);
            self.styles.insert(name, style);
        }
    }

    fn style_attrs(&mut self, el: X<'_, '_>) -> FrxStyle {
        let mut a = FrxStyle::default();
        if let Some(font) = attr_non_empty(el, "Font") {
            apply_font(font, &mut a);
        }
        a.align = align_from(attr(el, "HorzAlign"));
        a.v_align = match attr(el, "VertAlign")
            .map(|v| v.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("top") => Some(rpt_core::VAlign::Top),
            Some("center") | Some("middle") => Some(rpt_core::VAlign::Middle),
            Some("bottom") => Some(rpt_core::VAlign::Bottom),
            _ => None,
        };
        if let Some(v) = attr_non_empty(el, "TextFill.Color") {
            a.color = Some(v.to_string());
        }
        if let Some(v) = attr_non_empty(el, "Fill.Color") {
            a.background = Some(v.to_string());
        }
        a
    }

    fn style_hints(&mut self, el: X<'_, '_>) -> Option<rpt_core::NodeStyle> {
        let mut a = FrxStyle::default();
        for style_ref in ["EvenStyle", "Style"] {
            if let Some(name) = attr_non_empty(el, style_ref)
                && let Some(style) = self.styles.get(name)
            {
                a = merge_style(style.clone(), a);
                break;
            }
        }
        if let Some(name) = attr_non_empty(el, "EvenStyle").or_else(|| attr_non_empty(el, "Style"))
            && !self.styles.contains_key(name)
            && !self.style_missing_noted.iter().any(|n| n == name)
        {
            self.style_missing_noted.push(name.to_string());
            self.errors.push(ImportError::new(
                "style.reference-unknown",
                name,
                format!("style '{name}' is not declared by the report"),
            ));
        }
        a = merge_style(a, self.style_attrs(el));
        // Style attributes outside the struct: loud `Open` rows (WP6).
        // Content/geometry attributes (Name, Text, Bounds, ...) are not style.
        for name in ["WordWrap", "Angle", "CanGrow", "CanShrink"] {
            if attr(el, name).is_some() {
                self.note_style_map(
                    name,
                    format!("FastReport style attribute {name:?} has no style token"),
                );
            }
        }
        a.into_node_style().into_option()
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

    /// The `Format` attribute of a text object (WP6 Formato): a recognized
    /// .NET token translates to a closed `FieldFormat`; anything else keeps
    /// the `Open` row and the raw value renders.
    fn object_format(&mut self, el: X<'_, '_>, owner: &str) -> Option<rpt_core::FieldFormat> {
        let raw = attr(el, "Format")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())?;
        match crate::pattern::translate_dotnet(&raw) {
            Some(format) => Some(format),
            None => {
                self.ledger
                    .open(
                        "loss.format.patterns",
                        owner.to_string(),
                        format!(
                            "Format {raw:?} is outside the closed token grammar; the raw value renders"
                        ),
                    )
                    .with_payload(raw.clone());
                None
            }
        }
    }

    /// Resolve a binding or total path to its catalog field key
    /// (`fields[].path`): exact catalog path, exact `modelPath`, the declared
    /// source/column mapping used by bindings (loop alias + declared column
    /// case), a unique declared-column match for bare total paths, and finally
    /// a unique case-insensitive match over catalog paths and model paths.
    /// Mirrors Crystal's `FieldCatalog::resolve_key`.
    fn catalog_key(&self, path: &str) -> Option<String> {
        let path = path.trim();
        if self.catalog.by_path.contains_key(path) {
            return Some(path.to_string());
        }
        if let Some(field) = self
            .catalog
            .fields
            .iter()
            .find(|field| field.model_path.as_deref() == Some(path))
        {
            return Some(field.path.clone());
        }
        if let Some((head, rest)) = path.split_once('.') {
            if let Some(index) = self.sources.resolve_head(head)
                && let ColumnMatch::Declared(name) = self.sources.column_match(index, rest)
            {
                let key = format!("{}.{}", self.sources.alias(index), name);
                if self.catalog.by_path.contains_key(&key) {
                    return Some(key);
                }
            }
        } else if let Some(column) = self.canonical_root_column(path) {
            let mut matches = self.catalog.fields.iter().filter(|field| {
                field
                    .path
                    .split_once('.')
                    .is_some_and(|(_, declared)| declared == column)
            });
            let first = matches.next()?;
            if matches.next().is_none() {
                return Some(first.path.clone());
            }
        }
        let mut matches = self.catalog.fields.iter().filter(|field| {
            field.path.eq_ignore_ascii_case(path)
                || field
                    .model_path
                    .as_deref()
                    .is_some_and(|model_path| model_path.eq_ignore_ascii_case(path))
        });
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some(first.path.clone())
    }

    /// WP6 Formato: the display format attaches to the catalog field the node
    /// binds (first mapping wins; a conflicting second format stays `Open`).
    fn attach_format(&mut self, path: &str, format: Option<rpt_core::FieldFormat>) {
        let Some(format) = format else {
            return;
        };
        let key = match self.catalog_key(path) {
            Some(key) => key,
            None => match self.resolve_root_ref(path) {
                RootRef::Declared {
                    source,
                    column,
                    kind,
                    ..
                } => {
                    // A total may name a declared column no placed object has
                    // bound yet (`finish_sources` projects the declared fields
                    // after the walk): register the canonical projected entry
                    // now so the format attaches to the same catalog field.
                    let alias = self.sources.alias(source).to_string();
                    let source_id = self.sources.id(source).to_string();
                    let projected = format!("{alias}.{column}");
                    if !self.catalog.contains(&projected) {
                        self.catalog
                            .push_field(source::projected_field(&alias, &source_id, &column, kind));
                    }
                    projected
                }
                _ => return,
            },
        };
        let format = v2build::field_format(format);
        let conflict = match self.catalog.fields.iter_mut().find(|f| f.path == key) {
            Some(field) if field.format.is_none() => {
                field.format = Some(format.clone());
                false
            }
            Some(field) => field.format.as_ref() != Some(&format),
            None => false,
        };
        if conflict {
            self.ledger.open(
                "loss.format.patterns",
                key,
                "conflicting display formats map onto the same field; the first mapping wins",
            );
        }
    }

    /// Typed decode diagnostic for a reference that matches declared fields
    /// only by case (FRX names are case-insensitive, but the importer refuses
    /// to guess between case-only declarations): the reference stays unbound.
    fn note_ambiguous_field(&mut self, reference: &str, source: Option<&str>) {
        let message = match source {
            Some(source) => format!(
                "reference '{reference}' in source '{source}' matches declared columns only by case; it stays unresolved"
            ),
            None => format!(
                "reference '{reference}' matches declared columns only by case; it stays unresolved"
            ),
        };
        self.ledger
            .diagnostic("decode.field-ambiguous", reference.to_string(), message);
    }

    /// The unique declared column spelling across all sources (exact spelling
    /// first, then a unique ASCII case-insensitive match). FastReport resolves
    /// names case-insensitively; distinct case-only spellings stay ambiguous
    /// and return `None` (never guessed).
    fn canonical_root_column(&self, column: &str) -> Option<String> {
        let mut insensitive: Option<String> = None;
        let mut ambiguous = false;
        for field in self.sources.fields() {
            let Some((_, declared)) = field.path.split_once('.') else {
                continue;
            };
            if declared == column {
                return Some(declared.to_string());
            }
            if declared.eq_ignore_ascii_case(column) {
                match &insensitive {
                    None => insensitive = Some(declared.to_string()),
                    Some(previous) if previous != declared => ambiguous = true,
                    Some(_) => {}
                }
            }
        }
        if ambiguous { None } else { insensitive }
    }

    /// Whether a bare column reference matches more than one declared spelling
    /// by case (the ambiguity `canonical_root_column` refuses to resolve).
    fn root_column_ambiguous(&self, column: &str) -> bool {
        let mut spelling: Option<String> = None;
        for field in self.sources.fields() {
            let Some((_, declared)) = field.path.split_once('.') else {
                continue;
            };
            if !declared.eq_ignore_ascii_case(column) {
                continue;
            }
            match &spelling {
                None => spelling = Some(declared.to_string()),
                Some(previous) if previous != declared => return true,
                Some(_) => {}
            }
        }
        false
    }

    /// Resolve a root-scope reference (outside any data band). A qualified
    /// `Source.Column` head resolves case-insensitively to the declared source
    /// id; the column resolves exact-first/unique case-insensitively to its
    /// declared case. Bare columns resolve across the declared sources.
    fn resolve_root_ref(&self, reference: &str) -> RootRef {
        let reference = reference.trim();
        if let Some((head, rest)) = reference.split_once('.') {
            let Some(index) = self.sources.resolve_head(head) else {
                return RootRef::Unresolved {
                    path: reference.to_string(),
                    ambiguous: false,
                };
            };
            return match self.sources.column_match(index, rest) {
                ColumnMatch::Declared(name) => {
                    let column = name.to_string();
                    let kind = self
                        .sources
                        .kind(index, &column)
                        .unwrap_or(V2FieldType::String);
                    let path = format!("{}.{}", self.sources.id(index), column);
                    RootRef::Declared {
                        path,
                        source: index,
                        column,
                        kind,
                    }
                }
                ColumnMatch::Missing => {
                    let path = format!("{}.{}", self.sources.id(index), rest);
                    RootRef::Missing {
                        path,
                        source: index,
                        column: rest.to_string(),
                    }
                }
                ColumnMatch::Ambiguous => RootRef::Unresolved {
                    path: reference.to_string(),
                    ambiguous: true,
                },
            };
        }
        match self.canonical_root_column(reference) {
            Some(column) => {
                let kind = self.sources.unique_kind_ci(&column);
                RootRef::Bare { path: column, kind }
            }
            None => RootRef::Unresolved {
                path: reference.to_string(),
                ambiguous: self.root_column_ambiguous(reference),
            },
        }
    }

    /// The canonical root-scope path of a report reference (group keys,
    /// total expressions): declared source id + declared column case when
    /// resolved; the authored spelling when unknown or case-only ambiguous.
    /// A case-only ambiguity emits a typed diagnostic and stays unresolved.
    fn canonical_root_path(&mut self, reference: &str) -> String {
        match self.resolve_root_ref(reference) {
            RootRef::Declared { path, .. }
            | RootRef::Missing { path, .. }
            | RootRef::Bare { path, .. } => path,
            RootRef::Unresolved { path, ambiguous } => {
                if ambiguous {
                    self.note_ambiguous_field(&path, None);
                }
                path
            }
        }
    }

    // Bind a data source column: inside a repeat the path carries the loop
    // alias (`{alias}.{column}`), matching the evaluation/sample-data contract.
    // FastReport resolves source aliases and column names case-insensitively
    // (`Dictionary.FindByAlias` / `ColumnCollection.FindByAlias` compare
    // ignoring case), so references canonicalize to the declared source id and
    // column case at import; a declared column keeps its kind and model path
    // (CE2), a column the source uses without declaring joins the source model
    // (string), and a case-only ambiguous reference stays unresolved.
    fn bind_field(&mut self, column: &str) -> String {
        let column = column.trim();
        let prefix = self.field_prefix.clone();
        let path_for = |column: &str| match &prefix {
            Some(alias) => format!("{alias}.{column}"),
            None => column.to_string(),
        };
        match self.field_source.clone() {
            Some(source_id) => {
                enum Resolution {
                    Declared(String),
                    Missing,
                    Ambiguous,
                }
                let index = self.sources.index_of(&source_id);
                let resolution = match index {
                    Some(index) => match self.sources.column_match(index, column) {
                        ColumnMatch::Declared(name) => Resolution::Declared(name.to_string()),
                        ColumnMatch::Missing => Resolution::Missing,
                        ColumnMatch::Ambiguous => Resolution::Ambiguous,
                    },
                    None => Resolution::Ambiguous,
                };
                let (canonical, kind, ambiguous) = match resolution {
                    Resolution::Declared(name) => {
                        let kind = index
                            .and_then(|index| self.sources.kind(index, &name))
                            .unwrap_or(V2FieldType::String);
                        (name, kind, false)
                    }
                    Resolution::Missing => {
                        if let Some(index) = index {
                            self.sources.add_column(index, column, V2FieldType::String);
                        }
                        (column.to_string(), V2FieldType::String, false)
                    }
                    Resolution::Ambiguous => (column.to_string(), V2FieldType::String, true),
                };
                let path = path_for(&canonical);
                if ambiguous {
                    self.note_ambiguous_field(&path, Some(&source_id));
                }
                if !self.catalog.contains(&path) {
                    if ambiguous {
                        self.catalog.add(path.clone(), FieldType::String, None);
                    } else {
                        let alias = self.field_prefix.clone().unwrap_or_default();
                        self.catalog.push_field(source::projected_field(
                            &alias, &source_id, &canonical, kind,
                        ));
                    }
                }
                path
            }
            None => match self.resolve_root_ref(column) {
                RootRef::Declared {
                    path,
                    source,
                    column,
                    kind,
                } => {
                    let alias = self.sources.alias(source).to_string();
                    let source_id = self.sources.id(source).to_string();
                    let projected = format!("{alias}.{column}");
                    if !self.catalog.contains(&projected) {
                        self.catalog
                            .push_field(source::projected_field(&alias, &source_id, &column, kind));
                    }
                    path
                }
                RootRef::Missing {
                    path,
                    source,
                    column,
                } => {
                    self.sources
                        .add_column(source, &column, V2FieldType::String);
                    let alias = self.sources.alias(source).to_string();
                    let source_id = self.sources.id(source).to_string();
                    let projected = format!("{alias}.{column}");
                    if !self.catalog.contains(&projected) {
                        self.catalog.push_field(source::projected_field(
                            &alias,
                            &source_id,
                            &column,
                            V2FieldType::String,
                        ));
                    }
                    path
                }
                RootRef::Bare { path, kind } => {
                    if !self.catalog.contains(&path) {
                        let kind = kind
                            .map(|kind| v2build::legacy_field_type(&kind))
                            .unwrap_or(FieldType::String);
                        self.catalog.add(path.clone(), kind, None);
                    }
                    path
                }
                RootRef::Unresolved { path, ambiguous } => {
                    if ambiguous {
                        self.note_ambiguous_field(&path, None);
                    }
                    if !self.catalog.contains(&path) {
                        self.catalog.add(path.clone(), FieldType::String, None);
                    }
                    path
                }
            },
        }
    }

    /// Exact-first/unique case-insensitive lookup of a Dictionary `Total`
    /// definition by name (FastReport resolves total names case-insensitively;
    /// a case-only ambiguity is never guessed).
    fn lookup_total_def(&self, token: &str) -> Option<(String, FrxTotalDef)> {
        if let Some(def) = self.total_defs.get(token) {
            return Some((token.to_string(), def.clone()));
        }
        let mut matches = self
            .total_defs
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case(token));
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some((first.0.clone(), first.1.clone()))
    }

    // `[PageN]` / `[Page]` / `[PageNofM]` / `[TotalPages]` style tokens.
    fn page_number_token(token: &str) -> bool {
        matches!(
            token.trim(),
            "PageN" | "Page" | "PageNofM" | "TotalPages" | "Page#" | "PageCount"
        )
    }

    fn map_token(&mut self, token: &str, owner: &str) -> Expr {
        let token = token.trim();
        if Self::page_number_token(token) {
            return Expr::PageToken(page_token_template(token));
        }
        if !token.contains('.')
            && !token.contains('(')
            && let Some(param) = self.catalog.resolve_param(token)
        {
            return Expr::Field(param);
        }
        if let Some((total_name, def)) = self.lookup_total_def(token) {
            // Whole-formula aggregate (D014 / WP4): the Dictionary Total
            // lowers into `totals[]` and the usage node is a display node
            // with no binding. The fieldPath keeps the source-qualified
            // head (`OrderLines.Qty`) - the runtime row-source rule strips
            // it against the repeat's collection.
            let kind = frx_total_kind(&def.total_type);
            let kind_is_listed = kind.is_some();
            let field = def
                .expression
                .as_deref()
                .and_then(single_field_ref)
                .map(|field| self.canonical_root_path(&field));
            if let (Some(kind), Some(field)) = (kind, field) {
                self.total_defs_mapped.push(total_name.clone());
                let shape = format!("{}|{field}|report|", kind.as_str());
                let id = self.totals.ensure(
                    &shape,
                    Some(&total_name),
                    kind,
                    &field,
                    TotalScope::Report,
                    None,
                );
                return Expr::Total(id);
            }
            self.total_defs_mapped.push(total_name.clone());
            if kind_is_listed {
                self.ledger
                    .open(
                        "loss.total.fieldless",
                        total_name.clone(),
                        format!(
                            "total '{total_name}' dropped by object '{owner}' (no field in its expression)"
                        ),
                    )
                    .with_payload(def.expression.unwrap_or_default());
            } else {
                self.ledger
                    .open(
                        "loss.total.summary",
                        total_name.clone(),
                        format!(
                            "total '{total_name}' (TotalType {}) aggregates outside the total kind list; evaluate it in the data pipeline",
                            def.total_type
                        ),
                    )
                    .with_payload(def.expression.unwrap_or_default());
            }
            return Expr::Dropped;
        }
        // Inline aggregate tokens `[Sum([OrderLines.Qty])]`: a whole-formula
        // aggregate lowers into `totals[]`; other compounds lower to Rhai (WP5).
        if let Some(mapped) = self.map_inline_aggregate(token, owner) {
            return mapped;
        }
        let refs = scan_field_refs(token);
        if refs.len() == 1 && plain_source_ref(token) {
            // A plain single data reference keeps the fieldPath binding — no
            // script for a bare `Source.Column` (docs/FORMAT.md §Expressions).
            let column = self.relation_path(&refs[0]);
            let path = self.bind_field(&column);
            return Expr::Field(path);
        }
        // D014 / WP5: every other token lowers to whole Rhai (.NET dialect)
        // and compiles on the engine without evaluating; failures keep the
        // Open row — never silent, never a shortened formula.
        self.lower_formula(token, owner)
    }

    /// The data band's `Filter` element (D014 / WP11, docs/FORMAT.md
    /// §Filters): its `Expression` attribute lowers (.NET dialect, `[token]`
    /// syntax) into the band's repeat record selection — truthy keeps the
    /// row. Ring-3 constructs carry their OutOfScope reason; anything else
    /// that does not lower keeps the `loss.filter.expression` Open row
    /// with the source payload — the repeat renders the full collection,
    /// never a truncated condition.
    fn lower_data_band_filter(&mut self, filter: X<'_, '_>) {
        let Some(raw) = attr(filter, "Expression")
            .map(str::trim)
            .filter(|v| !v.is_empty())
        else {
            self.ledger
                .open(
                    "loss.filter.expression",
                    "Filter",
                    "data band filter carries no Expression; the repeat renders the full collection",
                )
                .with_payload(attr(filter, "Expression").unwrap_or("").to_string());
            return;
        };
        let lowered = {
            let mut host = FrxExprHost {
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
                        "Filter",
                        "data band filter does not lower to a compiling script; the repeat renders the full collection",
                    )
                    .with_payload(raw.to_string());
            }
            Err(failure) => match failure {
                crate::expr::LowerError::OutOfScope { reason, detail } => {
                    self.ledger.out_of_scope(
                        "loss.kind.foreign",
                        "Filter",
                        reason,
                        format!("data band filter '{raw}': {detail}"),
                    );
                }
                crate::expr::LowerError::Open(message) => {
                    self.ledger
                        .open(
                            "loss.filter.expression",
                            "Filter",
                            format!(
                                "data band filter does not lower to Rhai ({message}); the repeat renders the full collection"
                            ),
                        )
                        .with_payload(raw.to_string());
                }
            },
        }
    }

    /// Lower one `[token]` formula (FastReport .NET dialect) and compile it on
    /// the engine; the ledger records failures (compound/fieldless Open,
    /// or ring-3 OutOfScope).
    fn lower_formula(&mut self, source: &str, owner: &str) -> Expr {
        let refs = scan_field_refs(source);
        let (outcome, host_refs) = {
            let mut host = FrxExprHost {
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
                            "expression '[{source}]' dropped by object '{owner}' (the lowered script does not compile on the Rhai engine)"
                        ),
                    )
                    .with_payload(source.to_string());
                Expr::Dropped
            }
            Err(failure) => {
                self.expr_failure(owner, source, &failure.reason_message(), &refs);
                Expr::Dropped
            }
        }
    }

    /// The ledger row of an frx lowering failure (ring-3 OutOfScope, or the
    /// formula family Open row).
    fn expr_failure(&mut self, owner: &str, source: &str, message: &str, refs: &[String]) {
        if message.starts_with("foreignRuntime:") || message.starts_with("nativeLibrary:") {
            let (reason, detail) = message.split_once(": ").unwrap_or((message, ""));
            self.ledger.out_of_scope(
                "loss.kind.foreign",
                owner.to_string(),
                reason,
                format!("expression '[{source}]' of object '{owner}': {detail}"),
            );
            return;
        }
        self.ledger
            .open(
                formula_catalog(refs),
                owner,
                format!("expression '[{source}]' dropped by object '{owner}' ({message})"),
            )
            .with_payload(source.to_string());
    }

    // Dotted FastReport expressions keep the full relation path (CE2): a
    // leading `Source.` head is the loop's own source and is stripped (the
    // alias re-prefixes it), every other segment stays — the model nests the
    // relation object.
    fn relation_path(&self, reference: &str) -> String {
        let reference = reference.trim();
        if let Some((head, tail)) = reference.split_once('.') {
            let matches_prefix = self
                .field_prefix
                .as_deref()
                .is_some_and(|prefix| head.eq_ignore_ascii_case(prefix));
            let matches_source = self.field_source.as_deref().is_some_and(|source| {
                head.eq_ignore_ascii_case(source)
                    || match (
                        self.sources.resolve_head(head),
                        self.sources.index_of(source),
                    ) {
                        (Some(found), Some(own)) => found == own,
                        _ => false,
                    }
            });
            if matches_prefix || matches_source {
                return tail.to_string();
            }
        }
        reference.to_string()
    }

    /// The (source id, alias) pair a data band binds (CE2): its `DataSource`,
    /// else the first declared source, else a source declared from the band's
    /// own columns. FastReport resolves data source aliases/names
    /// case-insensitively (`Dictionary.FindByAlias` / `Report.GetDataSource`),
    /// so the scope canonicalizes to the declared id/alias; an ambiguous or
    /// undeclared name keeps the usage-declared source path.
    fn band_scope(&mut self, band: X<'_, '_>, label: &str) -> (String, String) {
        let index = match attr_non_empty(band, "DataSource") {
            Some(ds) => {
                let ds = ds.trim();
                match self.sources.resolve_head(ds) {
                    Some(index) => index,
                    None => self.sources.declare(
                        &mut self.data_sources,
                        ds,
                        "dataset",
                        Some(format!(
                            "FastReport data source '{ds}' referenced by '{label}'"
                        )),
                        None,
                    ),
                }
            }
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
        self.sources.stamp_model_paths_ci(&mut self.catalog.fields);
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
        display_format: Option<rpt_core::FieldFormat>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(base);
        self.attach_format(path, display_format);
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

    /// Inline aggregate token `[Fn([Source.Column])]`: a whole-formula
    /// aggregate lowers into `totals[]` (D014 / WP4); aggregates over compound
    /// arguments keep their compound rows (WP5). Non-aggregate tokens return
    /// `None` and keep the existing classification.
    fn map_inline_aggregate(&mut self, token: &str, owner: &str) -> Option<Expr> {
        let open = token.find('(')?;
        let close = token.rfind(')')?;
        if close < open || close != token.len() - 1 {
            return None;
        }
        let function = token[..open].trim();
        if function.is_empty() || !function.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        let kind = frx_total_kind(function)?;
        let argument = &token[open + 1..close];
        let Some(field) = single_field_ref(argument) else {
            self.ledger
                .open(
                    "loss.formula.compound",
                    owner,
                    format!(
                        "aggregate '[{token}]' does not aggregate a single field; evaluate it in the data pipeline"
                    ),
                )
                .with_payload(token.to_string());
            return Some(Expr::Dropped);
        };
        let field = self.canonical_root_path(&field);
        let shape = format!("{}|{field}|report|", kind.as_str());
        let id = self
            .totals
            .ensure(&shape, None, kind, &field, TotalScope::Report, None);
        Some(Expr::Total(id))
    }

    fn text_nodes(&mut self, el: X<'_, '_>, refs: &mut Vec<String>) -> Vec<Node> {
        let name = attr(el, "Name").unwrap_or("");
        let Some(raw) = attr_non_empty(el, "Text") else {
            return Vec::new();
        };
        let owner = non_empty(name).unwrap_or("TextObject").to_string();
        let hints = self.style_hints(el);
        let display_format = self.object_format(el, &owner);
        let frame = object_frame(el);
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
                        // A whole-formula token keeps the WP4 display shape when
                        // the object carries nothing else; inside a mixed text
                        // the script consumes the total.
                        if fields.is_empty() && total.is_none() && parts.len() == 1 {
                            total = Some(id.clone());
                        }
                        script_parts.push(format!("c_str(total(\"{id}\"))"));
                    }
                    Expr::PageToken(template) => {
                        // WP6 Pagina: the token renders via the runtime cursor.
                        // A whole-object page token is the template text;
                        // mixed objects carry it as a literal the runtime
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
        // Whole-formula token: the WP4 display node (no data source).
        if parts.len() == 1 {
            if let Some(total_id) = &total {
                let id = self.ids.alloc(non_empty(name).unwrap_or("field"));
                let field_path = self.totals.field_path_of(total_id).map(str::to_string);
                if let Some(field_path) = field_path {
                    self.attach_format(&field_path, display_format);
                }
                let mut node = self.display_node(id, hints, frame);
                node.total_id = Some(total_id.clone());
                return vec![node];
            }
            if fields.len() == 1 && script_parts.len() == 1 {
                refs.push(fields[0].clone());
                let base = non_empty(name).unwrap_or("field");
                return vec![self.bound_node(base, &fields[0], hints, display_format, frame)];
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
        // D014 / WP5: mixed and multi-token text objects lower to one script —
        // literals and cursor calls concatenate; no literal parts are lost.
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
                        "text object '{owner}' does not lower to Rhai (the lowered script does not compile on the engine)"
                    ),
                )
                .with_payload(raw.to_string());
            return Vec::new();
        }
        let base = non_empty(name).unwrap_or("field");
        vec![self.script_node(base, &script, hints, frame)]
    }

    fn band_objects(&mut self, band: X<'_, '_>, refs: &mut Vec<String>) -> Vec<Node> {
        let mut out = Vec::new();
        for obj in band.children().filter(|c| c.is_element()) {
            // Band properties are not report objects: the filter, sort keys,
            // data bindings and the other settings ride the band element.
            if matches!(
                obj.tag_name().name(),
                "Filter"
                    | "Sort"
                    | "DataBindings"
                    | "Condition"
                    | "GroupFields"
                    | "Groups"
                    | "Columns"
                    | "Expressions"
                    | "PrintOn"
                    | "Restrictions"
                    | "Bookmarks"
                    | "Outline"
                    | "Watermark"
            ) {
                continue;
            }
            out.extend(self.band_object(obj, refs));
        }
        out
    }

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

    /// A `PictureObject` → an image leaf (docs/FORMAT.md §Images): an `Image=`
    /// attribute carrying bytes sniffs as an image and joins `assets[]`; a
    /// placement without the attribute (or with an empty one) is a node
    /// without data (empty box — no row); a payload that does not
    /// decode to an image keeps its `Open` row with the hash as the payload.
    fn picture_node(&mut self, el: X<'_, '_>) -> Vec<Node> {
        let name = attr(el, "Name").unwrap_or("");
        let frame = object_frame(el);
        let id = self.ids.alloc(non_empty(name).unwrap_or("picture"));
        let raw = attr_non_empty(el, "Image");
        let Some(payload) = raw else {
            return vec![v2build::image(id, None, frame)];
        };
        let Some(bytes) = rpt_core::b64::decode(payload) else {
            self.ledger
                .open(
                    "loss.kind.image",
                    non_empty(name).unwrap_or("picture").to_string(),
                    "picture payload does not decode as base64",
                )
                .with_payload(rpt_core::sha256_hex(payload.as_bytes()));
            return Vec::new();
        };
        let mime = rpt_model::ImageFormat::sniff(&bytes).mime_type();
        if !mime.starts_with("image/") {
            let hash = rpt_core::sha256_hex(&bytes);
            self.ledger
                .open(
                    "loss.kind.image",
                    non_empty(name).unwrap_or("picture").to_string(),
                    format!("picture payload is a {mime} object, not an embeddable image"),
                )
                .with_payload(hash);
            return Vec::new();
        }
        let source = self.asset_for(&bytes, mime);
        vec![v2build::image(id, Some(source), frame)]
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

    /// A `CheckBoxObject` → a checkbox leaf (D014 / WP10, docs/FORMAT.md
    /// §Checkbox). The `Checked` literal lowers to a constant script; a plain
    /// `[Source.Column]` token in `Text` keeps the fieldPath binding; a single
    /// formula token binds the lowered script (boolean result expected).
    /// Static text and mixed formulas are not boolean values: the placement
    /// stays (unchecked) and the row keeps the source value as the payload.
    fn checkbox_node(&mut self, el: X<'_, '_>, refs: &mut Vec<String>) -> Vec<Node> {
        let name = attr(el, "Name").unwrap_or("");
        let owner = non_empty(name).unwrap_or("CheckBoxObject").to_string();
        let hints = self.style_hints(el);
        let frame = object_frame(el);
        if let Some(checked) = attr(el, "Checked") {
            match checked.trim() {
                "true" | "True" => {
                    return vec![self.script_checkbox(&owner, "true", hints, frame)];
                }
                "false" | "False" => {
                    return vec![self.script_checkbox(&owner, "false", hints, frame)];
                }
                _ => {}
            }
        }
        let Some(raw) = attr_non_empty(el, "Text") else {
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

    /// A `BarcodeObject` → a barcode leaf (D014 / WP10, docs/FORMAT.md
    /// §Barcode). The symbology must be one of the closed set — anything
    /// else (postal codes included) keeps the Open row with the
    /// source value as the payload and an unbound placement. A plain
    /// `[Source.Column]` token in `Text` keeps the fieldPath binding; a
    /// single formula token binds the lowered script; a literal becomes the
    /// constant script.
    fn barcode_node(&mut self, el: X<'_, '_>, refs: &mut Vec<String>) -> Vec<Node> {
        let name = attr(el, "Name").unwrap_or("");
        let owner = non_empty(name).unwrap_or("BarcodeObject").to_string();
        let hints = self.style_hints(el);
        let frame = object_frame(el);
        let source_symbology = attr(el, "Barcode")
            .or_else(|| attr(el, "BarcodeType"))
            .or_else(|| attr(el, "Symbology"))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(symbology) = source_symbology.and_then(crate::util::map_barcode_symbology) else {
            self.ledger
                .open(
                    "loss.kind.barcode",
                    owner.clone(),
                    format!(
                        "barcode '{owner}' uses symbology {:?} which is outside the closed set; the value is not encoded",
                        source_symbology.unwrap_or("(none)")
                    ),
                )
                .with_payload(source_symbology.map(str::to_string).unwrap_or_default());
            return vec![self.unbound_barcode(&owner, BarcodeSymbology::Code128, hints, frame)];
        };
        let Some(raw) = attr_non_empty(el, "Text") else {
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

    fn band_object(&mut self, el: X<'_, '_>, refs: &mut Vec<String>) -> Vec<Node> {
        let name = attr(el, "Name").unwrap_or("");
        match el.tag_name().name() {
            "TextObject" => self.text_nodes(el, refs),
            "SubreportObject" => {
                // FastReport .NET `SubreportObject` references either a page
                // of the SAME file (property `Page`) or an external .frx
                // (`ReportFile`). The `Page` name is the same-file
                // target — the object name is not. The construct stays in the
                // placeholder family until a real sample pins the page→band
                // mapping (external-permanent, LOSS-MAP §6).
                let page = attr_non_empty(el, "Page");
                let target = page
                    .or_else(|| attr_non_empty(el, "ReportFile"))
                    .or_else(|| non_empty(name))
                    .unwrap_or("subreport")
                    .to_string();
                let message = if page.is_some() {
                    format!(
                        "subreport '{target}' references a page of the same .frx; rendered as a placeholder until a sample pins the page mapping"
                    )
                } else {
                    format!(
                        "subreport '{target}' is external (.frx file); rendered as a placeholder"
                    )
                };
                self.ledger
                    .open("loss.kind.subreport", target.clone(), message);
                let id = self.ids.alloc(non_empty(name).unwrap_or("subreport"));
                vec![v2build::text(
                    id,
                    format!("[subreport: {target}]"),
                    object_frame(el),
                )]
            }
            "PictureObject" => self.picture_node(el),
            "CheckBoxObject" => self.checkbox_node(el, refs),
            "BarcodeObject" => self.barcode_node(el, refs),
            "ShapeObject" | "ZipCodeObject" | "LineObject" | "RichObject" | "TableObject"
            | "MatrixObject" => {
                // LOSS-MAP splits this call-site per construct family.
                let catalog = match el.tag_name().name() {
                    "ShapeObject" | "LineObject" => "loss.geometry.shapes",
                    "BarcodeObject" | "ZipCodeObject" => "loss.kind.barcode",
                    "RichObject" => "loss.kind.rich-text",
                    "TableObject" => "loss.kind.table",
                    _ => "loss.kind.crosstab",
                };
                self.ledger.open(
                    catalog,
                    non_empty(name).unwrap_or("object"),
                    format!(
                        "object '{name}' ({}) dropped",
                        object_kind(el.tag_name().name())
                    ),
                );
                Vec::new()
            }
            other => {
                self.errors.push(ImportError::new(
                    "decode.construct-unknown",
                    non_empty(name).unwrap_or(other),
                    format!("object '{name}' (unsupported object '{other}') dropped"),
                ));
                Vec::new()
            }
        }
    }

    // Page bands become role sections (`pageHeader`/`pageFooter`): the paginator
    // stamps them on every page at their frame position (header at the top of
    // the content box, footer at the bottom). Objects map per element with
    // their own frames; page-number tokens flip `showPageNumbers`.
    fn page_band(&mut self, band: Option<X<'_, '_>>, which: Running, out: &mut Vec<Node>) {
        let Some(band) = band else {
            return;
        };
        if !band.children().any(|c| c.is_element()) {
            return;
        }
        let mut refs = Vec::new();
        let nodes = self.band_objects(band, &mut refs);
        if nodes.is_empty() {
            return;
        }
        let src_h = attr(band, "Height")
            .and_then(|v| v.trim().parse::<f64>().ok())
            .map(px96_um);
        let height = band_height_um(src_h, &nodes);
        let id = self.ids.alloc(&format!("page-{}", which.name()));
        out.push(band_role_section(
            id,
            nodes,
            height,
            self.content_w_um,
            self.content_h_um,
            which.role(),
        ));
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
        total_defs: HashMap::new(),
        total_defs_mapped: Vec::new(),
        styles: HashMap::new(),
        style_missing_noted: Vec::new(),
        style_map_noted: std::collections::HashSet::new(),
        field_prefix: None,
        field_source: None,
        group_shells: Vec::new(),
        data_band_ids: Vec::new(),
        asset_index: HashMap::new(),
        filter: None,
        errors: Vec::new(),
    };

    ctx.collect_dictionary(root);
    ctx.collect_styles(root);

    let pages = children(root, "ReportPage");
    if pages.len() > 1 {
        ctx.ledger.open(
            "loss.geometry.extra-pages",
            "Report",
            format!(
                "{} extra report page(s) dropped (IR v0 has a single page setup)",
                pages.len() - 1
            ),
        );
    }
    let page = pages.first().copied();

    let page_setup = page_setup(page, &mut ctx.ledger)?;
    let (content_w_mm, content_h_mm) = content_box_mm(&page_setup);
    ctx.content_w_um = units::mm_to_um(content_w_mm);
    ctx.content_h_um = units::mm_to_um(content_h_mm);

    let mut out: Vec<Node> = Vec::new();
    let Some(p) = page else {
        return Err(ImportError::new(
            "import.no-body",
            "Report",
            "no <ReportPage> found; the source is not a printable report",
        ));
    };
    ctx.page_band(child(p, "PageHeaderBand"), Running::Header, &mut out);
    for band in p.children().filter(|c| c.is_element()) {
        out.extend(ctx.map_band(band));
    }
    // WP8: the collected group shells pair to their data-band repeat.
    ctx.attach_groups(&mut out);
    ctx.page_band(child(p, "PageFooterBand"), Running::Footer, &mut out);

    // CE2 (D019): the dictionary sources project into the IR after the band
    // walk — usage-added columns (relation paths included) join the model.
    ctx.finish_sources();

    let mut document = v2build::node(NodeId::new("root").expect("literal id"), NodeKind::Section)
        .with_frame(frame_um(0, 0, ctx.content_w_um, 0));
    if !out.is_empty() {
        document.children = Some(out);
    }

    let meta = v2build::meta("frx", source_name.to_string(), None);

    let page_setup = PageSetup {
        running_header: None,
        running_footer: None,
        ..page_setup
    };

    let Ctx {
        mut ledger,
        catalog,
        totals,
        data_sources,
        total_defs,
        mut total_defs_mapped,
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

    // Total definitions whose usages did not lower into totals[] (unused or
    // unmappable) keep their definitions row; the mapped ones are in the IR.
    let mapped = std::mem::take(&mut total_defs_mapped);
    let leftover: Vec<String> = total_defs
        .keys()
        .filter(|name| !mapped.iter().any(|m| m == *name))
        .cloned()
        .collect();
    if !leftover.is_empty() {
        let mut sorted = leftover;
        sorted.sort();
        ledger.open(
            "loss.total.definitions",
            "Dictionary",
            format!(
                "total definitions dropped (aggregates are not in IR): {}; usages resolved individually",
                sorted.join(", ")
            ),
        );
    }

    let ir = v2build::project(v2build::ProjectParts {
        meta,
        page_setup,
        fields: catalog.fields,
        document,
        totals: totals.finish(),
        data_sources: data_sources.into_vec(),
        variables: Vec::new(),
        decisions: Vec::new(),
    });
    v2build::finish(ir, ledger, source_name)
}

impl Ctx {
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
                    // FastReport re-prints a spanning group's header by
                    // default (RepeatOnEachPage on the band).
                    repeat_header: header.repeat_header,
                    keep_together: None,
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

    fn map_band(&mut self, band: X<'_, '_>) -> Vec<Node> {
        let name = attr(band, "Name").unwrap_or("");
        match band.tag_name().name() {
            "ReportTitleBand" => self.static_band_role(
                band,
                non_empty(name).unwrap_or("title"),
                Some(Role::ReportHeader),
            ),
            "ReportSummaryBand" => self.static_band_role(band, "summary", Some(Role::ReportFooter)),
            "ColumnHeaderBand" => self.static_band(band, "column-header"),
            "ColumnFooterBand" => self.static_band(band, "column-footer"),
            "DataHeaderBand" => self.static_band(band, "data-header"),
            "DataFooterBand" => self.static_band(band, "data-footer"),
            "ChildBand" => self.static_band(band, "child"),
            "DataBand" => {
                let mut refs = Vec::new();
                // CE2 (D019): the band binds a declared source — its
                // `DataSource`, else the first declared source, else a source
                // declared from the band's own columns. Never a placeholder.
                let label = non_empty(name).unwrap_or("DataBand");
                let (collection, alias) = self.band_scope(band, label);
                let previous_prefix = self.field_prefix.replace(alias.clone());
                let previous_source = self.field_source.replace(collection.clone());
                let nodes = self.band_objects(band, &mut refs);
                self.field_prefix = previous_prefix;
                self.field_source = previous_source;
                if nodes.is_empty() {
                    return Vec::new();
                }
                // The data band's `Filter` element (D014 / WP11, docs/FORMAT.md
                // §Filters): its `Expression` lowers (.NET dialect) into the
                // band's repeat record selection — truthy keeps the row.
                if let Some(filter) = child(band, "Filter") {
                    self.lower_data_band_filter(filter);
                }
                // Nested data bands → nested repeats: the mapping is final
                // (LOSS-MAP loss.band.detail-static, closure flow) — no ledger
                // entry. The band height is the row stride.
                let height = band_height_um(
                    attr(band, "Height")
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        .map(px96_um),
                    &nodes,
                );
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
                let is_header = band.tag_name().name() == "GroupHeaderBand";
                let condition = attr_non_empty(band, "Condition");
                // The break key rides the header band (FastReport defines the
                // grouping on the GroupHeaderBand's Condition); a footer band
                // pairs to its header level by name and inherits the key.
                let key = if is_header {
                    match condition.as_ref().and_then(|c| frx_group_key(c)) {
                        Some(key) => Some(self.canonical_root_path(&key)),
                        None => {
                            match condition {
                                Some(condition) => {
                                    // The condition does not lower to a
                                    // field-value key: the key row
                                    // stays and the band maps as a static
                                    // body section (the pre-WP8 destination).
                                    self.ledger
                                        .open(
                                            "loss.group.key",
                                            label.clone(),
                                            "group condition does not lower to a field-value key",
                                        )
                                        .with_payload(condition.to_string());
                                }
                                None => {
                                    self.ledger.open(
                                        "loss.group.key",
                                        label.clone(),
                                        "group header has no Condition",
                                    );
                                }
                            }
                            return self.static_band(band, &label);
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
                // detail band's.
                let (prefix, source) = match group_band_member(band, is_header) {
                    Some(member) => {
                        let index = match self.sources.resolve_head(&member) {
                            Some(index) => index,
                            None => self.sources.declare(
                                &mut self.data_sources,
                                &member,
                                "dataset",
                                Some(format!(
                                    "FastReport data source '{member}' referenced by '{name}'"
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
                let mut refs = Vec::new();
                let nodes = self.band_objects(band, &mut refs);
                self.field_prefix = previous_prefix;
                self.field_source = previous_source;
                let band_node = if nodes.is_empty() {
                    None
                } else {
                    let id = self.ids.alloc(non_empty(name).unwrap_or("group"));
                    Some(self.band_section_from(band, nodes, id))
                };
                self.group_shells.push(GroupShell {
                    header: is_header,
                    label,
                    key,
                    band: band_node,
                    // D018 / CE3: FastReport group pagination flags.
                    repeat_header: attr(band, "RepeatOnEachPage")
                        .map(|value| value != "false")
                        .unwrap_or(true),
                    start_new_page: attr(band, "StartNewPage").is_some_and(|value| value == "true"),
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
            "PageHeaderBand" | "PageFooterBand" => Vec::new(),
            other => {
                self.errors.push(ImportError::new(
                    "decode.construct-unknown",
                    non_empty(name).unwrap_or(other),
                    format!("band '{name}' (unsupported band '{other}') dropped"),
                ));
                Vec::new()
            }
        }
    }

    /// A framed band section: width = page content box, height = the band
    /// `Height` attribute (px@96) or `max(y + height)` of the children.
    fn band_section_from(&self, band: X<'_, '_>, nodes: Vec<Node>, id: rpt_core::NodeId) -> Node {
        let height = band_height_um(
            attr(band, "Height")
                .and_then(|v| v.trim().parse::<f64>().ok())
                .map(px96_um),
            &nodes,
        );
        band_section(id, nodes, height, self.content_w_um)
    }

    // Static band roles map to static sections: the flow mapping is final
    // (LOSS-MAP loss.band.static, closure flow) — no ledger entry.
    fn static_band(&mut self, band: X<'_, '_>, base: &str) -> Vec<Node> {
        self.static_band_role(band, base, None)
    }

    /// A static band with an optional **inert** provenance role (rpts-v2 §6):
    /// `reportHeader`/`reportFooter` label the imported band without any
    /// evaluation semantics.
    fn static_band_role(&mut self, band: X<'_, '_>, base: &str, role: Option<Role>) -> Vec<Node> {
        let mut refs = Vec::new();
        let nodes = self.band_objects(band, &mut refs);
        if nodes.is_empty() {
            return Vec::new();
        }
        let id = self.ids.alloc(base);
        let mut node = self.band_section_from(band, nodes, id);
        node.role = role;
        vec![node]
    }
}

fn page_setup<'a, 'input>(
    page: Option<X<'a, 'input>>,
    ledger: &mut LossLedger,
) -> Result<PageSetup, ImportError> {
    let (mut w, mut h) = (210.0_f64, 297.0_f64);
    let (mut top, mut right, mut bottom, mut left) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    let mut columns: Option<u32> = None;
    let Some(p) = page else {
        // The body side already failed with `import.no-body`; this arm only
        // keeps the helper total for callers that have a page-less source.
        ledger.diagnostic(
            "decode.page-default",
            "Report",
            "no <ReportPage> found; default A4 page used",
        );
        return Ok(PageSetup {
            size: PageSize::Preset(PresetSize::A4),
            margins: zero_margins(),
            running_header: None,
            running_footer: None,
            show_page_numbers: None,
            columns: None,
            grid: None,
        });
    };
    for (name, slot) in [("PaperWidth", &mut w), ("PaperHeight", &mut h)] {
        match attr(p, name) {
            Some(raw) => {
                *slot = raw.trim().parse::<f64>().map_err(|_| {
                    ImportError::new(
                        "decode.value-unparseable",
                        name,
                        format!("{name} '{raw}' unparseable"),
                    )
                })?;
            }
            None => {
                // The FastReport default page is A4.
                ledger.diagnostic(
                    "decode.page-default",
                    name,
                    format!("{name} attribute missing; A4 default assumed"),
                );
            }
        }
    }
    for (name, slot) in [
        ("TopMargin", &mut top),
        ("RightMargin", &mut right),
        ("BottomMargin", &mut bottom),
        ("LeftMargin", &mut left),
    ] {
        if let Some(raw) = attr(p, name) {
            *slot = raw.trim().parse::<f64>().map_err(|_| {
                ImportError::new(
                    "decode.value-unparseable",
                    name,
                    format!("{name} '{raw}' unparseable"),
                )
            })?;
        }
    }
    if let Some(count) = attr(p, "Columns")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|c| *c > 1)
    {
        columns = Some(count);
        // The paginator fills equal columns down-then-across; a declared
        // ColumnWidth has no IR equivalent.
        if attr_num(p, "ColumnWidth") > 0.0 {
            ledger.open(
                "loss.geometry.multi-column",
                "ColumnWidth",
                "ColumnWidth dropped (the paginator fills equal columns)",
            );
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
        columns,
        grid: None,
    })
}

fn zero_margins() -> Margins {
    Margins {
        top: mm(0.0),
        right: mm(0.0),
        bottom: mm(0.0),
        left: mm(0.0),
    }
}

// Font attribute: "Segoe UI, 24pt, style=Bold" / "Segoe UI, 9pt".
fn apply_font(raw: &str, style: &mut FrxStyle) {
    let parts: Vec<&str> = raw.split(',').collect();
    if parts.is_empty() {
        return;
    }
    style.font = Some(parts[0].trim().to_string());
    if parts.len() > 1 {
        let size_text = parts[1].trim().trim_end_matches("pt").trim();
        if let Ok(size) = size_text.parse::<f64>() {
            style.size = Some(size);
        }
    }
    for part in parts.iter().skip(2) {
        let part = part.trim();
        let style_text = part.strip_prefix("style=").unwrap_or(part);
        for flag in style_text.split(&[',', ' '][..]) {
            match flag.trim() {
                "Bold" => style.bold = Some(true),
                "Italic" => style.italic = Some(true),
                "Underline" => style.underline = Some(true),
                "Strikeout" => style.strike = Some(true),
                _ => {}
            }
        }
    }
}

fn align_from(v: Option<&str>) -> Option<String> {
    let align = match v.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("left") => "left",
        Some("center") => "center",
        Some("right") => "right",
        Some("justify") => "justify",
        _ => return None,
    };
    Some(align.to_string())
}

/// The lowering host for frx expressions (docs/EXPRESSIONS.md §2.5): bare and
/// dotted identifier chains map onto the cursor (`field`/`param`); aggregates
/// register a `totals[]` entry and return its id.
struct FrxExprHost<'a> {
    ctx: &'a mut Ctx,
    refs: Vec<String>,
}

impl crate::expr::Host for FrxExprHost<'_> {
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

impl FrxExprHost<'_> {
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
        if let Some(param) = self.ctx.catalog.resolve_param(candidate) {
            let name = param.strip_prefix('?').unwrap_or(candidate);
            return Some(Ok(mapped(format!("param(\"{name}\")"), param, end)));
        }
        if let Some(key) = self.ctx.catalog.resolve_key(candidate) {
            let path = self.ctx.bind_field(&key);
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
// (declared or not - undeclared heads bind with an approximation note),
// e.g. `Customers.ContactName` inside `[Customers.ContactName].Substring(0,1)`.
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

// A total/expression that references exactly one data-source-qualified field.
fn single_field_ref(expr: &str) -> Option<String> {
    let refs = scan_field_refs(expr);
    if refs.len() == 1 {
        Some(refs[0].clone())
    } else {
        None
    }
}

// A plain two-segment reference (`Source.Column` or `Relation.Column`): exact
// binding, no approximation.
fn plain_source_ref(token: &str) -> bool {
    let Some((head, tail)) = token.split_once('.') else {
        return false;
    };
    !head.is_empty()
        && !tail.contains('.')
        && tail.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn object_kind(local: &str) -> &'static str {
    match local {
        "PictureObject" => "picture",
        "ShapeObject" => "shape",
        "CheckBoxObject" => "checkbox",
        "BarcodeObject" => "barcode",
        "ZipCodeObject" => "zip code",
        "LineObject" => "line",
        "RichObject" => "rich text",
        "TableObject" => "table",
        "MatrixObject" => "matrix",
        _ => "object",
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

// Attribute that is present and non-blank (trimmed), mirroring `util::non_empty`.
fn attr_non_empty<'a, 'input>(n: X<'a, 'input>, name: &str) -> Option<&'a str> {
    attr(n, name).filter(|v| !v.trim().is_empty())
}

/// One part of a text object: a literal or a `[token]` (D014 / WP5).
enum TextPart {
    Literal(String),
    Token(String),
}

/// Interleaved split of a FastReport text: literals keep their order between
/// tokens.
fn split_parts(raw: &str) -> Vec<TextPart> {
    let mut parts = Vec::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    let mut literal = String::new();
    while i < chars.len() {
        if chars[i] == '[' {
            let mut depth = 1usize;
            let start = i + 1;
            let mut j = start;
            while j < chars.len() && depth > 0 {
                match chars[j] {
                    '[' => depth += 1,
                    ']' => depth -= 1,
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
/// The page-token template of a FastReport page-number token (WP6 Pagina).
fn page_token_template(token: &str) -> &'static str {
    match token.trim() {
        "PageNofM" => "{page} / {pages}",
        "TotalPages" | "PageCount" => "{pages}",
        _ => "{page}",
    }
}
/// A FastReport group `Condition`: one plain `[Source.Column]` (or `[Column]`)
/// token lowers to a row-relative key path; anything else stays `Open` with
/// its payload.
fn frx_group_key(condition: &str) -> Option<String> {
    let trimmed = condition.trim();
    let inner = trimmed.strip_prefix('[')?.strip_suffix(']')?;
    if inner.is_empty() || inner.contains('[') || inner.contains(']') {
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
        attr_non_empty(data_band, "DataSource")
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
            if current.tag_name().name() == "DataBand" {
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
