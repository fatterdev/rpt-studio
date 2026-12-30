//! Eclipse BIRT `.rptdesign` (ROM) → Project IR.
//!
//! ROM is XML in the `http://www.eclipse.org/birt/2005/design` namespace where
//! every value is a named `<property>` (or `<expression>`) child. The import is
//! **positioned** (schema `"1"`): items keep their `x`/`y`/`width`/`height`
//! properties as `frame {x, y, width, height}` in mm (`rpt-core::units`); body
//! items translate their absolute `x` into the paginator's stack shift
//! (`frame.y` = y − running cursor, negative when items overlap). Shapes:
//! - `page-setup/simple-master-page` → `pageSetup` (predefined types
//!   letter/legal/a4, custom height/width, margins child properties); only the
//!   first master page maps, extras are reported. `pageHeader`/`pageFooter`
//!   bands → sections with `role: "pageHeader"`/`"pageFooter"` stamped by the
//!   paginator on every page (label/text/data/text-data/auto-text;
//!   `auto-text` page-number/total-page → `showPageNumbers`).
//! - `data-sets` (resultSet structures) declare the field catalog (dataType →
//!   IR type); `scalar-parameter`s → `?P` fields; queryText/data sources are
//!   dropped, reported.
//! - Body items: `label`/`text`/`text-data` → text nodes (HTML content is
//!   tag-stripped, noted); `data`/`text-data` → bindings via the enclosing
//!   container's `columnBindings` (`dataSetRow["X"]` → field, `params["X"]` →
//!   `?X`, `Total.*` aggregates → single-field approximation); `table`/`list`
//!   → one `repeat` (cell boxes from the column widths / row heights; header
//!   and footer map to static sections around it); `grid`/`free-form` →
//!   section; `image`/`extended-item` are dropped, reported. Nested data
//!   regions map to nested repeats.
//! - Expressions: `row["X"]`/`dataSetRow["X"]` → binding; `params["X"].value` →
//!   `?X`; single-field compounds and `Total` aggregates bind to that field
//!   (approximated); the rest is dropped, reported. `highlightRules` and
//!   format strings are dropped, reported; named styles resolve into
//!   `styleHints`.

use std::collections::HashMap;

use rpt_core::v2::{
    ChartKind, ChartSeries, Field, FieldType as V2FieldType, GroupDef, Node, PageSetup, Role,
};
use rpt_core::{
    FieldType, Margins, NodeId, NodeKind, PageSize, PresetSize, SortDir, TotalKind, TotalScope,
    units,
};
type X<'a, 'input> = roxmltree::Node<'a, 'input>;

use crate::source::{self, Sources};
use crate::totals::TotalRegistry;
use crate::util::{
    IdAlloc, band_height_um, band_role_section, content_box_mm, decode_text, ensure_xml_nesting,
    frame_um, framed_section, js_string_literal, mm, non_empty, page_size, paper_size_mm,
    parse_size_mm, round1,
};
use crate::v2build;
use crate::{ImportError, ImportedProject, LossLedger, out_of_scope};

/// BIRT `Total.*` aggregate function → the fixed WP4 kind list (exact
/// semantics only). `Total.count` (non-null value count), `Total.stdDev`/
/// `Total.variance` (flavor undocumented in the ROM spec) and the
/// non-catalogued functions keep their `Open` rows.
fn birt_aggregate_kind(function: &str) -> Option<TotalKind> {
    Some(match function.to_ascii_lowercase().as_str() {
        "sum" => TotalKind::Sum,
        "avg" => TotalKind::Avg,
        "min" => TotalKind::Min,
        "max" => TotalKind::Max,
        "countdistinct" => TotalKind::CountDistinct,
        "runningsum" => TotalKind::RunningValue,
        _ => return None,
    })
}

pub struct BirtImportOptions {
    pub source_name: String,
}

/// Probe: `Ok(())` when the bytes parse as a BIRT design; `Err(reason)` otherwise.
pub fn probe_birt(bytes: &[u8]) -> Result<(), String> {
    let text = decode_text(bytes)?;
    ensure_xml_nesting(&text).map_err(|error| error.message)?;
    let doc = roxmltree::Document::parse(&text).map_err(|err| format!("XML parse error: {err}"))?;
    check_root(doc.root_element())
}

pub fn import_birt(
    bytes: &[u8],
    options: &BirtImportOptions,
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
    if local != "report" {
        return Err(format!("root element is '{local}', expected 'report'"));
    }
    let has_birt_ns = root
        .tag_name()
        .namespace()
        .is_some_and(|ns| ns.contains("birt") || ns.contains("eclipse"));
    let has_shape = child(root, "body").is_some() || child(root, "data-sets").is_some();
    if !has_birt_ns && !has_shape {
        return Err(
            "root element 'report' has neither a BIRT namespace nor a design shape".to_string(),
        );
    }
    Ok(())
}

// ROM containers mix value elements into item lists; only real report items
// are mapped.
fn is_item(el: &X<'_, '_>) -> bool {
    !matches!(
        el.tag_name().name(),
        "property"
            | "expression"
            | "list-property"
            | "structure"
            | "structure-property"
            | "simple-property-list"
            | "method"
    )
}

fn birt_data_type(data_type: &str) -> (FieldType, bool) {
    match data_type.trim() {
        "integer" | "float" | "decimal" => (FieldType::Number, false),
        "boolean" => (FieldType::Boolean, false),
        "date-time" | "date" | "time" => (FieldType::Date, false),
        "string" | "" => (FieldType::String, false),
        _ => (FieldType::String, true),
    }
}

enum Expr {
    Literal(String),
    Field(String),
    /// A mapped aggregate usage: the value is the `totals[]` entry with this
    /// id (the display node carries no binding).
    Total(String),
    /// A lowered formula script (D014 / WP5): the node binds the Rhai source.
    Script(String),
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
    fn add(
        &mut self,
        path: String,
        kind: FieldType,
        label: Option<String>,
        param: Option<(Option<String>, Option<serde_json::Value>, Option<bool>)>,
    ) -> bool {
        if path.trim().is_empty() || self.by_path.contains_key(&path) {
            return false;
        }
        self.by_path.insert(path.clone(), kind);
        let (prompt, default, multi) = param.unwrap_or((None, None, None));
        self.fields.push(v2build::field(
            path,
            kind,
            label.filter(|l| !l.trim().is_empty()),
            None,
            prompt,
            default,
            multi,
        ));
        true
    }

    /// Registers a fully built field (source/model projection or parameter
    /// declaration); the path key decides duplicates.
    fn push_field(&mut self, field: Field) -> bool {
        if field.path.trim().is_empty() || self.by_path.contains_key(&field.path) {
            return false;
        }
        self.by_path
            .insert(field.path.clone(), v2build::legacy_field_type(&field.kind));
        self.fields.push(field);
        true
    }
}

struct Ctx {
    ledger: LossLedger,
    catalog: FieldCatalog,
    totals: TotalRegistry,
    /// Declarative, inert data contract (rpts-v2 §9): the data-set query text
    /// the design declares, never executed (D006/D010).
    data_sources: v2build::DataSources,
    /// The declared data sets and their columns (CE2, D019).
    sources: Sources,
    /// Page content box in µm (frames are relative to it).
    content_w_um: i64,
    content_h_um: i64,
    ids: IdAlloc,
    styles: HashMap<String, rpt_core::NodeStyle>,
    style_missing_noted: Vec<String>,
    /// Source style attributes outside the closed `NodeStyle` struct already
    /// noted (`loss.style.map`, one row per distinct attribute — WP6).
    style_map_noted: std::collections::HashSet<String>,
    binding_scopes: Vec<HashMap<String, String>>,
    /// The data region's loop alias while its detail block lowers (WP4
    /// follow-up): `dataSetRow["X"]` / `row["X"]` references inside the
    /// detail bind `{alias}.{column}` — the FORMAT convention the runtime
    /// resolves loop-alias-first (docs/FORMAT.md "Evaluation semantics").
    /// Nested regions save and restore the outer prefix.
    field_prefix: Option<String>,
    /// The data source the loop alias belongs to while the region lowers: the
    /// column type and the model path resolve against it (CE2).
    field_source: Option<String>,
    region_stack: Vec<String>,
    html_text_noted: bool,
    highlight_rules_noted: bool,
    nested_region_noted: bool,
    /// Embedded media (D014 / WP9, docs/FORMAT.md §Images): `<embedded-images>`
    /// payloads become self-contained `data:` sources; image items resolve
    /// through `embedded_names`.
    asset_index: HashMap<String, String>,
    embedded_names: HashMap<String, String>,
    /// Structured failures collected during the walk (D018 / CE4): the import
    /// aborts after the walk and produces nothing.
    errors: Vec<ImportError>,
    /// `true` when the source declares an external style provider (`<theme>`):
    /// a style reference that misses the local sheet may resolve there.
    external_styles: bool,
}

/// Where a band starts inside its parent content box (µm) and the extent it
/// reports back to the flow cursor.
struct BandPlacement<'a> {
    left: i64,
    base_y: i64,
    total_out: &'a mut i64,
}

impl Ctx {
    fn collect_definitions(&mut self, root: X<'_, '_>) -> Result<(), ImportError> {
        if child(root, "data-sources").is_some_and(|ds| {
            ds.children()
                .any(|c| c.is_element() && c.tag_name().name().ends_with("data-source"))
        }) {
            // Connections stay with the host (D010).
            self.ledger.out_of_scope(
                "loss.data.connections",
                "data-sources",
                out_of_scope::HOST_DATA,
                "data source connection(s) dropped (IR carries no data-source info)",
            );
        }
        if child(root, "cubes").is_some() {
            self.ledger.out_of_scope(
                "loss.data.connections",
                "cubes",
                out_of_scope::HOST_DATA,
                "cube definitions dropped (IR has no cube support)",
            );
        }
        if child(root, "libraries").is_some() {
            // A `.rptlibrary` reference names definitions outside the file; the
            // importer receives one byte buffer and cannot resolve it, so the
            // import fails loudly instead of producing a partial report.
            return Err(ImportError::new(
                "import.external-library",
                "libraries",
                "library references cannot be resolved from a single file; inline the library or import the flattened report",
            ));
        }
        if child(root, "theme").is_some() {
            // A theme supplies named styles the file does not declare: style
            // references that miss the local sheet may resolve there.
            self.external_styles = true;
            self.ledger
                .open("loss.style.templates", "theme", "theme reference dropped");
        }

        self.collect_styles(root);
        self.collect_parameters(root);
        self.collect_datasets(root);
        self.collect_embedded_images(root);
        Ok(())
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

    /// `<embedded-images><image name= type= data=>` payloads join `assets[]`
    /// (base64 lives in the XML); the names resolve the `image` report items
    /// through `embedded_names`. A payload that is not an embeddable image
    /// keeps the `Open` row with the hash as the payload.
    fn collect_embedded_images(&mut self, root: X<'_, '_>) {
        let Some(images) = child(root, "embedded-images") else {
            return;
        };
        for image in children(images, "image") {
            let name = attr(image, "name").unwrap_or("").trim().to_string();
            let Some(name) = non_empty(&name) else {
                self.ledger.open(
                    "loss.kind.image",
                    "embedded-images",
                    "embedded image without a name dropped",
                );
                continue;
            };
            let data = prop(image, "data").map(str::trim).filter(|d| !d.is_empty());
            let Some(data) = data else {
                self.ledger.open(
                    "loss.kind.image",
                    name.to_string(),
                    "embedded image without data dropped",
                );
                continue;
            };
            let Some(bytes) = rpt_core::b64::decode(data) else {
                self.ledger
                    .open(
                        "loss.kind.image",
                        name.to_string(),
                        "embedded image payload does not decode as base64",
                    )
                    .with_payload(rpt_core::sha256_hex(data.as_bytes()));
                continue;
            };
            let mime = prop(image, "type")
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    rpt_model::ImageFormat::sniff(&bytes)
                        .mime_type()
                        .to_string()
                });
            if !mime.starts_with("image/") {
                let hash = rpt_core::sha256_hex(&bytes);
                self.ledger
                    .open(
                        "loss.kind.image",
                        name.to_string(),
                        format!(
                            "embedded image payload is a {mime} object, not an embeddable image"
                        ),
                    )
                    .with_payload(hash);
                continue;
            }
            let id = self.asset_for(&bytes, &mime);
            self.embedded_names.insert(name.to_string(), id);
        }
    }

    /// An `image` report item → an image leaf (D014 / WP9, docs/FORMAT.md
    /// §Images): the `imageName` property resolves through the embedded-image
    /// registry into `assets[]`; URL/dynamic sources carry no bytes in the
    /// file — the node is a placement without data (empty box, no row).
    fn image_nodes(&mut self, el: X<'_, '_>, name: &str, frame: rpt_core::Frame) -> Vec<Node> {
        let source = prop(el, "imageName")
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .and_then(|n| self.embedded_names.get(n).cloned());
        let mut node = v2build::image(
            self.ids.alloc(non_empty(name).unwrap_or("image")),
            source,
            frame,
        );
        node.style_hints = self.style_props(el).into_option();
        vec![node]
    }

    fn collect_styles(&mut self, root: X<'_, '_>) {
        let Some(styles) = child(root, "styles") else {
            return;
        };
        for s in styles
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "style")
        {
            let name = attr(s, "name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            if self.styles.contains_key(&name) {
                // Duplicate declaration: the deterministic resolution is the
                // first declaration (typed warning, not a coverage row).
                self.ledger.diagnostic(
                    "style.duplicate",
                    name.clone(),
                    format!("style '{name}' is declared more than once; using the first"),
                );
                continue;
            }
            let hints = self.style_props(s);
            self.styles.insert(name, hints);
        }
    }

    fn collect_parameters(&mut self, root: X<'_, '_>) {
        let Some(parameters) = child(root, "parameters") else {
            return;
        };
        let mut others = 0usize;
        for p in parameters.children().filter(|c| c.is_element()) {
            match p.tag_name().name() {
                "scalar-parameter" => {
                    let name = attr(p, "name").unwrap_or("").trim().to_string();
                    if name.is_empty() {
                        continue;
                    }
                    let data_type = prop(p, "dataType").unwrap_or("");
                    let (kind, approx) = birt_data_type(data_type);
                    if approx {
                        self.ledger.open(
                            "loss.param.types",
                            format!("?{name}"),
                            format!("parameter '{name}' dataType '{data_type}' treated as string"),
                        );
                    }
                    // WP6 Parametri: the literal `defaultValue` property is the
                    // scalar default (typed by `dataType`); a non-literal
                    // expression keeps its `Open` row. `paramType`
                    // "multi-value" marks the multi prompt.
                    let multi = prop(p, "paramType")
                        .map(|v| v.trim().eq_ignore_ascii_case("multi-value"))
                        .unwrap_or(false)
                        .then_some(true);
                    let default =
                        prop(p, "defaultValue").map(|raw| raw.trim().to_string()).and_then(|raw| {
                            match birt_default_literal(&raw, kind) {
                                Some(value) => Some(value),
                                None => {
                                    self.ledger
                                        .open(
                                            "loss.param.defaults",
                                            format!("?{name}"),
                                            format!(
                                                "default value {raw:?} of parameter '{name}' is not a literal; the prompt carries no default"
                                            ),
                                        )
                                        .with_payload(raw.clone());
                                    None
                                }
                            }
                        });
                    let param = Some((None::<String>, default, multi));
                    let label = prop(p, "displayName").or_else(|| prop(p, "helpText"));
                    self.catalog
                        .add(format!("?{name}"), kind, label.map(str::to_string), param);
                }
                _ => others += 1,
            }
        }
        if others > 0 {
            self.ledger.open(
                "loss.param.cascading",
                "parameters",
                format!(
                    "{others} non-scalar parameter declaration(s) dropped (cascading groups etc.)"
                ),
            );
        }
    }

    fn collect_datasets(&mut self, root: X<'_, '_>) {
        let Some(data_sets) = child(root, "data-sets") else {
            return;
        };
        let mut missing_types = 0usize;
        let mut query_noted = false;
        for ds in data_sets
            .children()
            .filter(|c| c.is_element() && c.tag_name().name().ends_with("data-set"))
        {
            let name = attr(ds, "name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            // The data-set query is declared inert in `dataSources[]`
            // (rpts-v2 §9): documentation, never executed (D010).
            let query = prop(ds, "queryText")
                .map(str::trim)
                .filter(|query| !query.is_empty())
                .map(str::to_string);
            let index = self.sources.declare(
                &mut self.data_sources,
                &name,
                "sql",
                Some(format!("BIRT data set '{name}'")),
                query,
            );
            if !query_noted {
                query_noted = true;
                // Execution stays with the host (D010); the query text itself
                // is declared inert in `dataSources[]`.
                self.ledger.out_of_scope(
                    "loss.data.connections",
                    "data-sets",
                    out_of_scope::HOST_DATA,
                    "data set query execution stays with the host (query text declared inert in dataSources)",
                );
            }
            for structure in structures(ds, "resultSet") {
                let Some(column_name) = structure_prop(structure, "columnName") else {
                    continue;
                };
                let column_name = column_name.trim();
                if column_name.is_empty() {
                    continue;
                }
                // BIRT's result-set column may declare an `alias`; the alias is
                // the row property expressions read (`dataSetRow["X"]`), so it
                // is the bindable name and the model segment. The column keeps
                // its declared type under the alias.
                let alias = structure_prop(structure, "alias")
                    .map(str::trim)
                    .filter(|alias| !alias.is_empty());
                let column = alias.unwrap_or(column_name);
                let data_type = structure_prop(structure, "dataType").unwrap_or("");
                let (kind, approx) = birt_data_type(data_type);
                if approx {
                    missing_types += 1;
                }
                // Columns are namespaced per data set (CE2): the same name in
                // two data sets stays two declarations.
                self.sources
                    .add_column(index, column, v2build::field_type(kind));
            }
        }
        if missing_types > 0 {
            self.ledger.open(
                "loss.format.field-types",
                "data-sets",
                format!(
                    "{missing_types} data set column(s) have an unsupported dataType; typed as string"
                ),
            );
        }
    }

    // Property-based style reading, shared by named styles and inline item
    // props. Destination: the closed `NodeStyle` struct (WP6) — unmapped
    // properties keep loud `Open` rows.
    fn style_props(&mut self, el: X<'_, '_>) -> rpt_core::NodeStyle {
        let mut style = rpt_core::NodeStyle::default();
        if let Some(v) = prop(el, "font-family").filter(|v| !v.trim().is_empty()) {
            style.font_family = Some(v.trim().to_string());
        }
        if let Some(v) = prop(el, "font-size").and_then(parse_size_mm) {
            style.font_size = Some(round1(v * 72.0 / 25.4));
        }
        if prop(el, "font-weight")
            .map(str::trim)
            .is_some_and(|v| v.eq_ignore_ascii_case("bold"))
        {
            style.bold = Some(true);
        }
        if prop(el, "font-style")
            .map(str::trim)
            .is_some_and(|v| v.eq_ignore_ascii_case("italic"))
        {
            style.italic = Some(true);
        }
        if let Some(v) = prop(el, "text-decoration").map(|v| v.trim().to_ascii_lowercase()) {
            match v.as_str() {
                "underline" => style.underline = Some(true),
                "line-through" => style.strike = Some(true),
                "none" => {}
                other => {
                    self.note_style_map(
                        "text-decoration",
                        format!("decoration {other:?} has no style token"),
                    );
                }
            }
        }
        if let Some(v) = prop(el, "text-align") {
            style.h_align = match v.trim().to_ascii_lowercase().as_str() {
                "left" => Some(rpt_core::HAlign::Left),
                "center" => Some(rpt_core::HAlign::Center),
                "right" => Some(rpt_core::HAlign::Right),
                "justify" => Some(rpt_core::HAlign::Justify),
                other => {
                    self.note_style_map(
                        "text-align",
                        format!("alignment {other:?} has no style token"),
                    );
                    None
                }
            };
        }
        if let Some(v) = prop(el, "vertical-align") {
            style.v_align = match v.trim().to_ascii_lowercase().as_str() {
                "top" => Some(rpt_core::VAlign::Top),
                "middle" => Some(rpt_core::VAlign::Middle),
                "bottom" => Some(rpt_core::VAlign::Bottom),
                other => {
                    self.note_style_map(
                        "vertical-align",
                        format!("alignment {other:?} has no style token"),
                    );
                    None
                }
            };
        }
        if let Some(v) = prop(el, "color").filter(|v| !v.trim().is_empty()) {
            style.color = Some(v.trim().to_string());
        }
        if let Some(v) = prop(el, "background-color").filter(|v| !v.trim().is_empty()) {
            style.background = Some(v.trim().to_string());
        }
        // Forced breaks: `page-break-before/after` map onto the struct fields.
        for (name, slot) in [
            ("page-break-before", &mut style.break_before),
            ("page-break-after", &mut style.break_after),
        ] {
            match prop(el, name).map(|v| v.trim().to_ascii_lowercase()) {
                Some(v) if v == "always" => *slot = Some(rpt_core::BreakMode::Page),
                Some(v) if v == "avoid" => *slot = Some(rpt_core::BreakMode::Avoid),
                Some(v) if v != "auto" && !v.is_empty() => {
                    self.note_style_map(name, format!("page-break value {v:?} has no token"));
                }
                _ => {}
            }
        }
        // Padding per side.
        let pad = |name: &str| -> Option<f64> { prop(el, name).and_then(parse_size_mm) };
        let has_padding = [
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ]
        .iter()
        .any(|n| prop_el(el, n).is_some());
        if has_padding {
            style.padding = Some(rpt_core::StylePadding {
                top: pad("padding-top"),
                right: pad("padding-right"),
                bottom: pad("padding-bottom"),
                left: pad("padding-left"),
            });
        }
        // Style properties outside the struct: loud `Open` rows (WP6 rule).
        // Content/structure properties (text, resultSetColumn, ...) are not
        // style and stay silent here.
        const UNMAPPED_STYLE: [&str; 10] = [
            "margin-top",
            "margin-bottom",
            "margin-left",
            "margin-right",
            "line-height",
            "page-break-inside",
            "master-page",
            "show-if-blank",
            "number-align",
            "number-format",
        ];
        for name in UNMAPPED_STYLE {
            if prop_el(el, name).is_some() {
                self.note_style_map(
                    name,
                    format!("BIRT style property {name:?} has no style token"),
                );
            }
        }
        style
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

    // styleName reference merged under the item's own inline properties.
    fn style_hints(&mut self, el: X<'_, '_>) -> Option<rpt_core::NodeStyle> {
        let mut style = rpt_core::NodeStyle::default();
        if let Some(name) = prop(el, "styleName").filter(|v| !v.trim().is_empty()) {
            match self.styles.get(name) {
                Some(named) => style = named.clone(),
                None => {
                    if self.external_styles {
                        // The theme may declare the style: a typed warning names
                        // the unresolved reference (never a coverage row).
                        if !self.style_missing_noted.iter().any(|n| n == name) {
                            self.style_missing_noted.push(name.to_string());
                            self.ledger.diagnostic(
                                "style.external",
                                name,
                                format!(
                                    "style '{name}' is not declared in the file; the theme reference may supply it"
                                ),
                            );
                        }
                    } else {
                        self.errors.push(ImportError::new(
                            "style.reference-unknown",
                            name,
                            format!("style '{name}' is not declared by the report"),
                        ));
                    }
                }
            }
        }
        // Inline properties override the named style field by field.
        let inline = self.style_props(el);
        fn merge<T>(over: Option<T>, base: &mut Option<T>) {
            if over.is_some() {
                *base = over;
            }
        }
        merge(inline.font_family, &mut style.font_family);
        merge(inline.font_size, &mut style.font_size);
        merge(inline.bold, &mut style.bold);
        merge(inline.italic, &mut style.italic);
        merge(inline.underline, &mut style.underline);
        merge(inline.strike, &mut style.strike);
        merge(inline.color, &mut style.color);
        merge(inline.background, &mut style.background);
        merge(inline.h_align, &mut style.h_align);
        merge(inline.v_align, &mut style.v_align);
        merge(inline.break_before, &mut style.break_before);
        merge(inline.break_after, &mut style.break_after);
        merge(inline.padding, &mut style.padding);
        if !structures(el, "highlightRules").is_empty() && !self.highlight_rules_noted {
            self.highlight_rules_noted = true;
            self.ledger.open(
                "loss.style.conditional",
                "highlightRules",
                "highlight rules (conditional styling) ignored",
            );
        }
        style.into_option()
    }

    /// The `format` property of a data item (WP6 Formato): a recognized
    /// pattern translates to a closed `FieldFormat`; anything else keeps the
    /// `Open` row and the raw value renders.
    fn data_item_format(&mut self, el: X<'_, '_>, owner: &str) -> Option<rpt_core::FieldFormat> {
        let raw = prop(el, "format")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())?;
        match crate::pattern::translate(raw.trim()) {
            Some(format) => Some(format),
            None => {
                self.ledger
                    .open(
                        "loss.format.patterns",
                        owner.to_string(),
                        format!(
                            "format {raw:?} is outside the closed token grammar; the raw value renders"
                        ),
                    )
                    .with_payload(raw.clone());
                None
            }
        }
    }

    /// WP6 Formato: the display format attaches to the catalog field the node
    /// binds (first mapping wins; a conflicting second format stays `Open`).
    fn attach_format(&mut self, path: &str, format: Option<rpt_core::FieldFormat>) {
        let Some(format) = format else {
            return;
        };
        let format = v2build::field_format(format);
        let conflict = match self.catalog.fields.iter_mut().find(|f| f.path == path) {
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
                path.to_string(),
                "conflicting display formats map onto the same field; the first mapping wins",
            );
        }
    }

    // Container-scoped column bindings: columnName → expression.
    fn push_bindings(&mut self, container: X<'_, '_>) {
        let mut scope = HashMap::new();
        for structure in structures(container, "columnBindings") {
            let Some(column) = structure_prop(structure, "columnName") else {
                continue;
            };
            let Some(expression) = structure_expr(structure, "expression") else {
                continue;
            };
            scope.insert(column.trim().to_string(), expression.trim().to_string());
        }
        self.binding_scopes.push(scope);
    }

    fn pop_bindings(&mut self) {
        self.binding_scopes.pop();
    }

    // BIRT identifiers are case-sensitive (IBM BIRT docs: data set field names
    // and `row["..."]` column references must match the declared case), so the
    // binding scope lookup stays exact: a case-mismatched column does not hit
    // another column's binding and falls through to usage-declared binding.
    fn resolve_data(&mut self, column: &str, owner: &str, refs: &mut Vec<String>) -> Expr {
        let binding = self
            .binding_scopes
            .last()
            .and_then(|scope| scope.get(column).cloned());
        match binding {
            Some(expression) => self.map_expression(&expression, owner, refs),
            None => {
                // No container binding: the column name itself is the field path.
                Expr::Field(self.bind_field(column))
            }
        }
    }

    fn ensure_field(&mut self, name: &str) -> String {
        let path = name.trim().to_string();
        if !self.catalog.contains(&path) {
            // A reference to an undeclared field: the usage declares it (CE2);
            // the source column types it when one declares it (exact spelling
            // only — BIRT field names are case-sensitive), else string.
            let kind = self
                .sources
                .unique_kind(&path)
                .map(|kind| v2build::legacy_field_type(&kind))
                .unwrap_or(FieldType::String);
            self.catalog.add(path.clone(), kind, None, None);
        }
        path
    }

    /// Bind a data-set column: inside a data region the path carries the loop
    /// alias (`{alias}.{column}`), the FORMAT convention the runtime and the
    /// sample-data generator resolve row-relative. BIRT column names are
    /// case-sensitive (IBM BIRT docs: `row["quantityOrdered"]` is an error when
    /// the data set declares `quantityOrdered`), so the declared-column lookup
    /// is exact-only: a case mismatch is usage-declared, never mapped to the
    /// declared column. A declared column keeps its kind and model path (CE2);
    /// a column the data set uses without declaring joins the source model
    /// (string).
    fn bind_field(&mut self, name: &str) -> String {
        let column = name.trim().to_string();
        let path = match &self.field_prefix {
            Some(alias) => format!("{alias}.{column}"),
            None => column.clone(),
        };
        if !self.catalog.contains(&path) {
            match self.field_source.clone() {
                Some(source_id) => {
                    let kind = match self.sources.kind_of_source(&source_id, &column) {
                        Some(kind) => kind,
                        None => {
                            if let Some(index) = self.sources.index_of(&source_id) {
                                self.sources.add_column(index, &column, V2FieldType::String);
                            }
                            V2FieldType::String
                        }
                    };
                    let alias = self.field_prefix.clone().unwrap_or_default();
                    self.catalog
                        .push_field(source::projected_field(&alias, &source_id, &column, kind));
                }
                None => {
                    let kind = self
                        .sources
                        .unique_kind(&column)
                        .map(|kind| v2build::legacy_field_type(&kind))
                        .unwrap_or(FieldType::String);
                    self.catalog.add(path.clone(), kind, None, None);
                }
            }
        }
        path
    }

    /// A parameter used without a declaration (CE2): the usage declares it as
    /// a real catalog entry with its prompt, so the host prompts for it.
    fn ensure_param(&mut self, name: &str) -> String {
        let name = name.trim();
        let path = format!("?{name}");
        if !self.catalog.contains(&path) {
            self.catalog.push_field(source::parameter_field(
                name,
                V2FieldType::String,
                None,
                None,
                None,
            ));
        }
        path
    }

    fn map_expression(&mut self, raw: &str, owner: &str, refs: &mut Vec<String>) -> Expr {
        let expr = raw.trim();
        if expr.is_empty() {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                owner,
                format!("empty expression on object '{owner}'"),
            ));
            return Expr::Dropped;
        }
        if let Some(literal) = js_string_literal(expr) {
            return Expr::Literal(literal);
        }
        if let Some(name) = bracket_ref(expr, "dataSetRow[") {
            return Expr::Field(self.bind_field(name));
        }
        if let Some(name) = bracket_ref(expr, "row[") {
            return Expr::Field(self.bind_field(name));
        }
        if let Some(name) = params_ref(expr) {
            return Expr::Field(self.ensure_param(name));
        }
        // Whole-formula aggregates (D014 / WP4): `Total.fn(dataSetRow["X"])`
        // lowers into `totals[]` — the node is a display node, no ledger row.
        if let Some(mapped) = self.map_aggregate(expr, owner, raw) {
            return mapped;
        }
        // D014 / WP5: compounds lower to whole Rhai (JS dialect) and compile
        // on the engine without evaluating; failures keep the family rows.
        let scanned = scan_refs(expr);
        let (outcome, host_refs) = {
            let mut host = BirtExprHost {
                ctx: self,
                refs: Vec::new(),
            };
            let lowered = crate::expr::parser::lower_expression(expr, JS_DIALECT, &mut host);
            (
                lowered.map(|script| crate::expr::compiles(&script).then_some(script)),
                host.refs,
            )
        };
        match outcome {
            Ok(Some(script)) => {
                *refs = host_refs;
                Expr::Script(script)
            }
            Ok(None) => {
                self.birt_expr_failure(
                    owner,
                    raw,
                    "the lowered script does not compile on the Rhai engine",
                    &scanned,
                );
                Expr::Dropped
            }
            Err(failure) => {
                self.birt_expr_failure(owner, raw, &failure.reason_message(), &scanned);
                Expr::Dropped
            }
        }
    }

    /// The ledger row of a birt lowering failure (ring-3 OutOfScope, or the
    /// compound/aggregate family rows).
    fn birt_expr_failure(&mut self, owner: &str, raw: &str, message: &str, scanned: &ScannedRefs) {
        if message.starts_with("foreignRuntime:") || message.starts_with("nativeLibrary:") {
            let (reason, detail) = message.split_once(": ").unwrap_or((message, ""));
            self.ledger.out_of_scope(
                "loss.kind.foreign",
                owner.to_string(),
                reason,
                format!("expression '{raw}': {detail}"),
            );
            return;
        }
        let catalog = if scanned.aggregates > 0 {
            "loss.total.summary"
        } else {
            "loss.formula.compound"
        };
        self.ledger
            .open(
                catalog,
                owner.to_string(),
                format!("expression '{raw}' dropped by object '{owner}' ({message})"),
            )
            .with_payload(raw.to_string());
    }

    /// Whole-formula aggregate detection: `Total.fn(arg)` with `fn` in the fixed
    /// kind list and a single plain field argument.
    fn map_aggregate(&mut self, expr: &str, owner: &str, raw: &str) -> Option<Expr> {
        if !expr.starts_with("Total.") {
            return None;
        }
        let open = expr.find('(')?;
        let close = expr.rfind(')')?;
        if close < open || close != expr.len() - 1 {
            return None;
        }
        let function = expr["Total.".len()..open].trim();
        let argument = expr[open + 1..close].trim();
        let kind = birt_aggregate_kind(function)?;
        let Some(field) = bracket_ref(argument, "dataSetRow[")
            .or_else(|| bracket_ref(argument, "row["))
            .map(str::trim)
            .filter(|f| !f.is_empty())
        else {
            self.ledger
                .open(
                    "loss.formula.compound",
                    owner,
                    format!(
                        "aggregate '{raw}' does not aggregate a single field; evaluate it in the data pipeline"
                    ),
                )
                .with_payload(raw.to_string());
            return Some(Expr::Dropped);
        };
        let path = self.ensure_field(field);
        let shape = format!("{}|{}|report|", kind.as_str(), path);
        let id = self
            .totals
            .ensure(&shape, Some(owner), kind, &path, TotalScope::Report, None);
        Some(Expr::Total(id))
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

    fn tag_text_nodes(
        &mut self,
        content: &str,
        html: bool,
        base: &str,
        el: X<'_, '_>,
        frame: rpt_core::Frame,
    ) -> Vec<Node> {
        let trimmed = content.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let text = if html {
            if !self.html_text_noted {
                self.html_text_noted = true;
                self.ledger.open(
                    "loss.kind.rich-text",
                    "content",
                    "HTML text blocks tag-stripped to plain text",
                );
            }
            strip_tags(trimmed)
        } else {
            trimmed.to_string()
        };
        let text = text.trim();
        if text.is_empty() {
            return Vec::new();
        }
        let hints = self.style_hints(el);
        let mut node = v2build::text(self.ids.alloc(base), text, frame);
        node.style_hints = hints;
        vec![node]
    }

    fn report_items(
        &mut self,
        container: X<'_, '_>,
        refs: &mut Vec<String>,
        cursor: &mut i64,
    ) -> Vec<Node> {
        let mut out = Vec::new();
        for item in container
            .children()
            .filter(|c| c.is_element() && is_item(c))
        {
            out.extend(self.report_item(item, refs, cursor));
        }
        out
    }

    /// Millimetres from a size property (`x`/`y`/`width`/`height`), 0 when
    /// absent or not a length (e.g. `100%` — the frame is still written).
    fn size_mm(el: X<'_, '_>, name: &str) -> f64 {
        prop(el, name).and_then(parse_size_mm).unwrap_or(0.0)
    }

    /// The positioned frame of a body item. `y` is absolute within the parent
    /// box; it translates to the paginator's stack shift (`y − cursor`,
    /// negative when items overlap) and the cursor advances to the item's
    /// absolute bottom edge.
    fn item_frame(el: X<'_, '_>, cursor: &mut i64) -> rpt_core::Frame {
        let left = units::mm_to_um(Self::size_mm(el, "x"));
        let top = units::mm_to_um(Self::size_mm(el, "y"));
        let width = units::mm_to_um(Self::size_mm(el, "width"));
        let height = units::mm_to_um(Self::size_mm(el, "height"));
        let y = top - *cursor;
        *cursor = top + height;
        frame_um(left, y, width, height)
    }

    fn report_item(
        &mut self,
        el: X<'_, '_>,
        refs: &mut Vec<String>,
        cursor: &mut i64,
    ) -> Vec<Node> {
        let name = attr(el, "name").unwrap_or("");
        match el.tag_name().name() {
            "label" => {
                let Some(text) = prop(el, "text") else {
                    return Vec::new();
                };
                let base = non_empty(name).unwrap_or("text");
                let frame = Self::item_frame(el, cursor);
                self.tag_text_nodes(text, false, base, el, frame)
            }
            "text" => {
                let Some(content) = prop(el, "content") else {
                    return Vec::new();
                };
                let html = !prop(el, "contentType")
                    .map(str::trim)
                    .is_some_and(|t| t.eq_ignore_ascii_case("plain"));
                let base = non_empty(name).unwrap_or("text");
                let frame = Self::item_frame(el, cursor);
                self.tag_text_nodes(content, html, base, el, frame)
            }
            "text-data" => {
                let frame = Self::item_frame(el, cursor);
                if let Some(value_exp) = prop(el, "valueExp") {
                    return self.expression_item(value_exp, name, el, refs, frame);
                }
                if let Some(column) = prop(el, "resultSetColumn") {
                    return self.data_item(column, name, el, refs, frame);
                }
                if let Some(content) = prop(el, "content") {
                    return self.tag_text_nodes(
                        content,
                        true,
                        non_empty(name).unwrap_or("text"),
                        el,
                        frame,
                    );
                }
                Vec::new()
            }
            "data" => {
                let Some(column) = prop(el, "resultSetColumn") else {
                    return Vec::new();
                };
                let frame = Self::item_frame(el, cursor);
                self.data_item(column, name, el, refs, frame)
            }
            "auto-text" => {
                let frame = Self::item_frame(el, cursor);
                let kind = prop(el, "type").unwrap_or("").trim();
                let hints = self.style_hints(el);
                // WP6 Pagina: the auto-text becomes a `{page}`/`{pages}`
                // template text node; the runtime cursor renders it.
                match kind {
                    "page-number" => {
                        let mut node = v2build::text(
                            self.ids.alloc(non_empty(name).unwrap_or("auto-text")),
                            "{page}",
                            frame,
                        );
                        node.style_hints = hints;
                        vec![node]
                    }
                    "total-page" => {
                        let mut node = v2build::text(
                            self.ids.alloc(non_empty(name).unwrap_or("auto-text")),
                            "{pages}",
                            frame,
                        );
                        node.style_hints = hints;
                        vec![node]
                    }
                    other => {
                        self.ledger.open(
                            "loss.format.page-numbers",
                            non_empty(name).unwrap_or("auto-text"),
                            format!("auto-text '{name}' (type '{other}') dropped"),
                        );
                        Vec::new()
                    }
                }
            }
            "table" => self.table(el, name, cursor),
            "list" => self.list(el, name, cursor),
            "grid" => self.grid(el, name, cursor),
            "free-form" => {
                let frame = Self::item_frame(el, cursor);
                let mut local = 0_i64;
                let nodes = self.report_items(el, refs, &mut local);
                if nodes.is_empty() {
                    Vec::new()
                } else {
                    vec![framed_section(
                        self.ids.alloc(non_empty(name).unwrap_or("section")),
                        nodes,
                        frame,
                    )]
                }
            }
            "image" => self.image_nodes(el, name, Self::item_frame(el, cursor)),
            "extended-item" => {
                let kind = attr(el, "extensionName").unwrap_or("unknown");
                if kind == "Chart" {
                    // D014 / WP10 (docs/FORMAT.md §Chart): the model parse
                    // (the box consumes the cursor like every item).
                    return self.chart_item(el, name, Self::item_frame(el, cursor));
                }
                let _ = Self::item_frame(el, cursor);
                // D018 / CE4: an extension outside the supported set is an
                // unknown construct, not a chart capability gap - a mutated or
                // hand-edited `extensionName` fails the import loudly instead
                // of landing in the ledger as a chart row.
                self.errors.push(ImportError::new(
                    "decode.construct-unknown",
                    non_empty(name).unwrap_or("extended-item"),
                    format!("object '{name}' (extended item '{kind}') is not supported"),
                ));
                Vec::new()
            }
            other => {
                let _ = Self::item_frame(el, cursor);
                self.errors.push(ImportError::new(
                    "decode.construct-unknown",
                    non_empty(name).unwrap_or(other),
                    format!("object '{name}' (unsupported item '{other}') dropped"),
                ));
                Vec::new()
            }
        }
    }

    /// One `<extended-item extensionName="Chart">` → a chart leaf (D014 /
    /// WP10, docs/FORMAT.md §Chart): the closed shape parses the chart engine
    /// model (`xmlRepresentation`) when the source carries one —
    /// `ChartWithAxes` whose `<Type>` is Bar/Line with the first `Axis` as
    /// the category (one plain `row["X"]` definition) and the later axes as
    /// the value series (one plain `row["Y"]` definition with an aggregate
    /// function in the closed finalizable list), or `ChartWithoutAxes` → pie
    /// (the series' `Grouping/GroupKey` is the category, its `Series` data
    /// definition the value). A chart item with **no model at all** (the
    /// corpus carries one) lowers to the explicit empty chart (`chart:
    /// {empty: true}`, D018 / CE6): the runtime draws the bare axes and warns
    /// `chart.empty`, and a typed `decode.chart-empty` diagnostic names the
    /// source gap - never a coverage row. A model that does not parse is a
    /// malformed source and fails the import with a typed `ImportError`.
    /// Anything the model shows outside the closed shape keeps its `Open` row
    /// with the payload.
    fn chart_item(&mut self, el: X<'_, '_>, name: &str, frame: rpt_core::Frame) -> Vec<Node> {
        let owner = non_empty(name).unwrap_or("extended-item").to_string();
        let model_raw = prop(el, "xmlRepresentation")
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string);
        let Some(model_raw) = model_raw else {
            self.ledger.diagnostic(
                "decode.chart-empty",
                owner.clone(),
                format!(
                    "chart '{owner}' carries no chart model (no xmlRepresentation); lowered as an explicit empty chart"
                ),
            );
            let id = self.ids.alloc(name);
            let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame);
            node.chart = Some(v2build::chart_empty());
            return vec![node];
        };
        // The model is an XML document inside the CDATA (it may open with an
        // XML declaration - strip it before parsing).
        let model_xml = match model_raw.find("?>") {
            Some(idx) => model_raw[idx + 2..].trim_start(),
            None => model_raw.as_str(),
        };
        let doc = match roxmltree::Document::parse(model_xml) {
            Ok(doc) => doc,
            Err(err) => {
                self.errors.push(ImportError::new(
                    "decode.chart-model",
                    owner.clone(),
                    format!("chart '{owner}' chart model does not parse: {err}"),
                ));
                return Vec::new();
            }
        };
        let root = doc.root_element();
        let mut open = |reason: String, payload: String| -> Vec<Node> {
            self.ledger
                .open("loss.kind.chart", owner.clone(), reason)
                .with_payload(payload);
            Vec::new()
        };
        fn kids<'a, 'input>(n: X<'a, 'input>, tag: &str) -> Vec<X<'a, 'input>> {
            n.children()
                .filter(|c| c.is_element() && c.tag_name().name() == tag)
                .collect()
        }
        fn first<'a, 'input>(n: X<'a, 'input>, tag: &str) -> Option<X<'a, 'input>> {
            kids(n, tag).into_iter().next()
        }
        let kind = match root.tag_name().name() {
            "ChartWithAxes" => {
                let type_text = first(root, "Type")
                    .map(|t| t.text().map(str::trim).unwrap_or_default().to_string());
                match type_text.as_deref() {
                    Some(t) if t.eq_ignore_ascii_case("Bar") => ChartKind::Bar,
                    Some(t) if t.eq_ignore_ascii_case("Line") => ChartKind::Line,
                    other => {
                        return open(
                            format!(
                                "chart '{owner}' model type {other:?} is outside the closed set (bar/line); the shape never widens silently"
                            ),
                            type_text.unwrap_or_default(),
                        );
                    }
                }
            }
            "ChartWithoutAxes" => ChartKind::Pie,
            other => {
                return open(
                    format!(
                        "chart '{owner}' model root '{other}' is outside the closed shapes (ChartWithAxes/ChartWithoutAxes)"
                    ),
                    other.to_string(),
                );
            }
        };
        birt_chart_leaf(self, &owner, kind, root, frame)
    }

    fn expression_item(
        &mut self,
        raw: &str,
        name: &str,
        el: X<'_, '_>,
        refs: &mut Vec<String>,
        frame: rpt_core::Frame,
    ) -> Vec<Node> {
        let owner = non_empty(name).unwrap_or("text-data").to_string();
        let display_format = self.data_item_format(el, &owner);
        match self.map_expression(raw, &owner, refs) {
            Expr::Literal(content) => self.tag_text_nodes(
                &content,
                false,
                non_empty(name).unwrap_or("text"),
                el,
                frame,
            ),
            Expr::Field(path) => {
                refs.push(path.clone());
                let hints = self.style_hints(el);
                vec![self.bound_node(
                    non_empty(name).unwrap_or("field"),
                    &path,
                    hints,
                    display_format,
                    frame,
                )]
            }
            Expr::Script(script) => {
                let hints = self.style_hints(el);
                vec![self.script_node(non_empty(name).unwrap_or("field"), &script, hints, frame)]
            }
            Expr::Total(total_id) => {
                let hints = self.style_hints(el);
                let id = self.ids.alloc(non_empty(name).unwrap_or("field"));
                let field_path = self.totals.field_path_of(&total_id).map(str::to_string);
                if let Some(field_path) = field_path {
                    self.attach_format(&field_path, display_format);
                }
                let mut node = self.display_node(id, hints, frame);
                node.total_id = Some(total_id);
                vec![node]
            }
            Expr::Dropped => Vec::new(),
        }
    }

    fn data_item(
        &mut self,
        column: &str,
        name: &str,
        el: X<'_, '_>,
        refs: &mut Vec<String>,
        frame: rpt_core::Frame,
    ) -> Vec<Node> {
        let owner = non_empty(name).unwrap_or("data").to_string();
        let display_format = self.data_item_format(el, &owner);
        match self.resolve_data(column, &owner, refs) {
            Expr::Field(path) => {
                refs.push(path.clone());
                let hints = self.style_hints(el);
                vec![self.bound_node(
                    non_empty(name).unwrap_or("field"),
                    &path,
                    hints,
                    display_format,
                    frame,
                )]
            }
            Expr::Script(script) => {
                let hints = self.style_hints(el);
                vec![self.script_node(non_empty(name).unwrap_or("field"), &script, hints, frame)]
            }
            Expr::Total(total_id) => {
                let hints = self.style_hints(el);
                let id = self.ids.alloc(non_empty(name).unwrap_or("field"));
                let field_path = self.totals.field_path_of(&total_id).map(str::to_string);
                if let Some(field_path) = field_path {
                    self.attach_format(&field_path, display_format);
                }
                let mut node = self.display_node(id, hints, frame);
                node.total_id = Some(total_id);
                vec![node]
            }
            Expr::Literal(content) => self.tag_text_nodes(
                &content,
                false,
                non_empty(name).unwrap_or("text"),
                el,
                frame,
            ),
            Expr::Dropped => {
                self.ledger
                    .open(
                        "loss.formula.compound",
                        owner.clone(),
                        format!(
                            "data item '{owner}' (column '{column}') has no mappable binding; dropped"
                        ),
                    )
                    .with_payload(column.to_string());
                Vec::new()
            }
        }
    }

    // A table maps to up to four body nodes: header rows, static detail rows,
    // the field-holding rows flattened into one `repeat` (row stride = the
    // dynamic block height) and footer rows. Cell boxes come from the column
    // widths / row heights; the absolute `y` becomes the paginator stack shift
    // like every other body item.
    fn table(&mut self, t: X<'_, '_>, name: &str, cursor: &mut i64) -> Vec<Node> {
        let label = non_empty(name).unwrap_or("table").to_string();
        self.push_region(&label);
        self.push_bindings(t);
        let shells = self.collect_groups(t, &label);
        let left = units::mm_to_um(Self::size_mm(t, "x"));
        let top = units::mm_to_um(Self::size_mm(t, "y"));
        let delta = top - *cursor;
        let mut total = 0_i64;
        let nodes = self.table_at(
            t,
            name,
            &label,
            BandPlacement {
                left,
                base_y: delta,
                total_out: &mut total,
            },
            &shells,
        );
        *cursor = top + total;
        self.pop_bindings();
        self.pop_region();
        nodes
    }

    /// Table core: the placement anchors the emitted nodes inside the parent
    /// content box and receives the table extent.
    fn table_at(
        &mut self,
        t: X<'_, '_>,
        name: &str,
        label: &str,
        place: BandPlacement<'_>,
        group_shells: &[(String, Option<String>, SortDir)],
    ) -> Vec<Node> {
        // Column widths / row heights in µm.
        let col_mm: Vec<f64> = children(t, "column")
            .iter()
            .map(|c| Self::size_mm(*c, "width"))
            .collect();
        let col_x: Vec<i64> = {
            let mut acc = 0_i64;
            col_mm
                .iter()
                .map(|w| {
                    let x = acc;
                    acc += units::mm_to_um(*w);
                    x
                })
                .collect()
        };
        let total_w: i64 = {
            let explicit = Self::size_mm(t, "width");
            if explicit > 0.0 {
                units::mm_to_um(explicit)
            } else {
                col_mm.iter().map(|w| units::mm_to_um(*w)).sum()
            }
        };
        let row_h = |row: &X| units::mm_to_um(Self::size_mm(*row, "height"));
        let header_rows = child(t, "header")
            .map(|b| children(b, "row"))
            .unwrap_or_default();
        let footer_rows = child(t, "footer")
            .map(|b| children(b, "row"))
            .unwrap_or_default();
        let header_h: i64 = header_rows.iter().map(&row_h).sum();
        let footer_h: i64 = footer_rows.iter().map(&row_h).sum();

        let header = self.map_rows(child(t, "header"), &col_x, &col_mm);
        // The detail block binds under the loop alias (`{alias}.{column}`,
        // WP4 follow-up): the repeat built below carries the same alias —
        // `sanitize_alias` of the region scope — so the row scope resolves
        // the bindings. A nested region replaces the prefix while it lowers
        // and restores it after. Header/footer rows stay outside the scope:
        // they hoist to static sections that render once.
        let (outer_source_id, outer_alias) = self.region_scope(t);
        let outer_prefix = self.field_prefix.replace(outer_alias);
        let outer_source = self.field_source.replace(outer_source_id);
        let (static_detail, dynamic, static_h, dyn_h, first_dyn) =
            self.detail_rows(t, &col_x, &col_mm);
        self.field_prefix = outer_prefix;
        self.field_source = outer_source;
        let footer = self.map_rows(child(t, "footer"), &col_x, &col_mm);

        *place.total_out = header_h + static_h + dyn_h + footer_h;

        if dynamic.is_empty() {
            if header.is_empty() && static_detail.is_empty() && footer.is_empty() {
                return Vec::new();
            }
            // Table with no field cells → static content: the flow mapping is
            // final (LOSS-MAP loss.band.detail-static, closure flow) — no
            // ledger entry.
            let mut nodes = header;
            nodes.extend(static_detail);
            nodes.extend(footer);
            let height = band_height_um(None, &nodes);
            return vec![framed_section(
                self.ids.alloc(non_empty(name).unwrap_or("table")),
                nodes,
                frame_um(place.left, place.base_y, total_w, height),
            )];
        }
        let mut out = Vec::new();
        if !header.is_empty() {
            // Header rows → static content: flow mapping is final (LOSS-MAP
            // loss.band.static, closure flow) — no ledger entry.
            let height = band_height_um(None, &header);
            out.push(framed_section(
                self.ids.alloc(&format!("{label}-header")),
                header,
                frame_um(place.left, place.base_y, total_w, height),
            ));
        }
        if !static_detail.is_empty() {
            let height = band_height_um(None, &static_detail);
            out.push(framed_section(
                self.ids.alloc(&format!("{label}-static")),
                static_detail,
                frame_um(place.left, place.base_y + header_h, total_w, height),
            ));
        }
        let groups = self.build_group_defs(t, label, group_shells, &col_x, &col_mm, true);
        out.extend(self.repeat_node(
            name,
            label,
            dynamic,
            t,
            frame_um(
                place.left,
                place.base_y + header_h + static_h + first_dyn,
                total_w,
                dyn_h,
            ),
            groups,
        ));
        if !footer.is_empty() {
            // Footer rows → static content: flow mapping is final (LOSS-MAP
            // loss.band.static, closure flow) — no ledger entry.
            let height = band_height_um(None, &footer);
            out.push(framed_section(
                self.ids.alloc(&format!("{label}-footer")),
                footer,
                frame_um(
                    place.left,
                    place.base_y + header_h + static_h + dyn_h,
                    total_w,
                    height,
                ),
            ));
        }
        out
    }

    fn list(&mut self, l: X<'_, '_>, name: &str, cursor: &mut i64) -> Vec<Node> {
        let label = non_empty(name).unwrap_or("list").to_string();
        self.push_region(&label);
        self.push_bindings(l);
        let shells = self.collect_groups(l, &label);
        let left = units::mm_to_um(Self::size_mm(l, "x"));
        let top = units::mm_to_um(Self::size_mm(l, "y"));
        let delta = top - *cursor;
        let width = units::mm_to_um(Self::size_mm(l, "width"));
        let mut total = 0_i64;
        let nodes = self.list_at(
            l,
            name,
            &label,
            BandPlacement {
                left,
                base_y: delta,
                total_out: &mut total,
            },
            width,
            &shells,
        );
        *cursor = top + total;
        self.pop_bindings();
        self.pop_region();
        nodes
    }

    /// List core: blocks of items (header / detail / footer) become a static
    /// section, one `repeat` and a static section; item frames shift to be
    /// block-relative.
    fn list_at(
        &mut self,
        l: X<'_, '_>,
        name: &str,
        label: &str,
        place: BandPlacement<'_>,
        width: i64,
        group_shells: &[(String, Option<String>, SortDir)],
    ) -> Vec<Node> {
        let mut header_refs = Vec::new();
        let mut header_cursor = 0_i64;
        let header = child(l, "header")
            .map(|b| self.report_items(b, &mut header_refs, &mut header_cursor))
            .unwrap_or_default();
        // The detail block binds under the loop alias (WP4 follow-up): the
        // repeat built below carries the same alias — `sanitize_alias` of the
        // region scope. Header/footer blocks stay outside the scope.
        let (outer_source_id, outer_alias) = self.region_scope(l);
        let outer_prefix = self.field_prefix.replace(outer_alias);
        let outer_source = self.field_source.replace(outer_source_id);
        let mut detail_refs = Vec::new();
        let mut detail_cursor = 0_i64;
        let detail = child(l, "detail")
            .map(|b| self.report_items(b, &mut detail_refs, &mut detail_cursor))
            .unwrap_or_default();
        self.field_prefix = outer_prefix;
        self.field_source = outer_source;
        let mut footer_refs = Vec::new();
        let mut footer_cursor = 0_i64;
        let footer = child(l, "footer")
            .map(|b| self.report_items(b, &mut footer_refs, &mut footer_cursor))
            .unwrap_or_default();
        let block_extent = |nodes: &[Node]| -> i64 {
            let pairs = nodes.iter().filter_map(|n| {
                let f = n.frame.as_ref()?;
                Some((f.y.as_f64(), f.height.as_f64()))
            });
            units::mm_to_um(rpt_core::units::max_y_plus_height_mm(pairs))
        };
        let header_h = block_extent(&header);
        let detail_h = block_extent(&detail);
        let footer_h = block_extent(&footer);
        *place.total_out = header_h + detail_h + footer_h;

        if detail_refs.is_empty() {
            if header.is_empty() && detail.is_empty() && footer.is_empty() {
                return Vec::new();
            }
            // List with no field refs → static content: the flow mapping is
            // final (LOSS-MAP loss.band.detail-static, closure flow) — no
            // ledger entry.
            let mut nodes = header;
            nodes.extend(detail);
            nodes.extend(footer);
            let height = band_height_um(None, &nodes);
            return vec![framed_section(
                self.ids.alloc(non_empty(name).unwrap_or("list")),
                nodes,
                frame_um(place.left, place.base_y, width, height),
            )];
        }
        let mut out = Vec::new();
        if !header.is_empty() {
            let height = band_height_um(None, &header);
            out.push(framed_section(
                self.ids.alloc(&format!("{label}-header")),
                header,
                frame_um(place.left, place.base_y, width, height),
            ));
        }
        let groups = self.build_group_defs(l, label, group_shells, &[], &[], false);
        out.extend(self.repeat_node(
            name,
            label,
            detail,
            l,
            frame_um(place.left, place.base_y + header_h, width, detail_h),
            groups,
        ));
        if !footer.is_empty() {
            let height = band_height_um(None, &footer);
            out.push(framed_section(
                self.ids.alloc(&format!("{label}-footer")),
                footer,
                frame_um(
                    place.left,
                    place.base_y + header_h + detail_h,
                    width,
                    height,
                ),
            ));
        }
        out
    }

    fn grid(&mut self, g: X<'_, '_>, name: &str, cursor: &mut i64) -> Vec<Node> {
        let label = non_empty(name).unwrap_or("grid").to_string();
        self.push_region(&label);
        let left = units::mm_to_um(Self::size_mm(g, "x"));
        let top = units::mm_to_um(Self::size_mm(g, "y"));
        let delta = top - *cursor;
        let mut total = 0_i64;
        let nodes = self.grid_at(g, name, &label, left, delta, &mut total);
        *cursor = top + total;
        self.pop_region();
        nodes
    }

    fn grid_at(
        &mut self,
        g: X<'_, '_>,
        name: &str,
        _label: &str,
        left: i64,
        base_y: i64,
        total_out: &mut i64,
    ) -> Vec<Node> {
        let col_mm: Vec<f64> = children(g, "column")
            .iter()
            .map(|c| Self::size_mm(*c, "width"))
            .collect();
        let col_x: Vec<i64> = {
            let mut acc = 0_i64;
            col_mm
                .iter()
                .map(|w| {
                    let x = acc;
                    acc += units::mm_to_um(*w);
                    x
                })
                .collect()
        };
        let rows = children(g, "row");
        let row_h: Vec<i64> = rows
            .iter()
            .map(|r| units::mm_to_um(Self::size_mm(*r, "height")))
            .collect();
        let total_w: i64 = col_mm.iter().map(|w| units::mm_to_um(*w)).sum();
        let mut nodes = Vec::new();
        let mut acc_y = 0_i64;
        for (i, row) in rows.iter().enumerate() {
            for (j, cell) in children(*row, "cell").iter().enumerate() {
                let mut cell_refs = Vec::new();
                let mut cell_cursor = 0_i64;
                let box_ = CellBox {
                    x: col_x.get(j).copied().unwrap_or(0),
                    y: acc_y,
                    w: units::mm_to_um(col_mm.get(j).copied().unwrap_or(0.0)),
                    h: row_h[i],
                };
                for item in cell.children().filter(|c| c.is_element() && is_item(c)) {
                    nodes.extend(self.cell_item(item, &box_, &mut cell_refs, &mut cell_cursor));
                }
                let _ = cell_refs;
            }
            acc_y += row_h[i];
        }
        *total_out = acc_y;
        if nodes.is_empty() {
            Vec::new()
        } else {
            vec![framed_section(
                self.ids.alloc(non_empty(name).unwrap_or("grid")),
                nodes,
                frame_um(left, base_y, total_w, acc_y),
            )]
        }
    }

    /// One item inside a table/grid cell: explicit geometry wins, the cell box
    /// fills the gaps (cell position = column offset + row offset).
    fn cell_item(
        &mut self,
        el: X<'_, '_>,
        cell: &CellBox,
        refs: &mut Vec<String>,
        _cursor: &mut i64,
    ) -> Vec<Node> {
        let name = attr(el, "name").unwrap_or("");
        let w = {
            let explicit = Self::size_mm(el, "width");
            if explicit > 0.0 {
                units::mm_to_um(explicit)
            } else {
                cell.w
            }
        };
        let h = {
            let explicit = Self::size_mm(el, "height");
            if explicit > 0.0 {
                units::mm_to_um(explicit)
            } else {
                cell.h
            }
        };
        let frame = frame_um(
            cell.x + units::mm_to_um(Self::size_mm(el, "x")),
            cell.y + units::mm_to_um(Self::size_mm(el, "y")),
            w,
            h,
        );
        match el.tag_name().name() {
            "label" => {
                let Some(text) = prop(el, "text") else {
                    return Vec::new();
                };
                self.tag_text_nodes(text, false, non_empty(name).unwrap_or("text"), el, frame)
            }
            "text" => {
                let Some(content) = prop(el, "content") else {
                    return Vec::new();
                };
                let html = !prop(el, "contentType")
                    .map(str::trim)
                    .is_some_and(|t| t.eq_ignore_ascii_case("plain"));
                self.tag_text_nodes(content, html, non_empty(name).unwrap_or("text"), el, frame)
            }
            "text-data" => {
                if let Some(value_exp) = prop(el, "valueExp") {
                    return self.expression_item(value_exp, name, el, refs, frame);
                }
                if let Some(column) = prop(el, "resultSetColumn") {
                    return self.data_item(column, name, el, refs, frame);
                }
                if let Some(content) = prop(el, "content") {
                    return self.tag_text_nodes(
                        content,
                        true,
                        non_empty(name).unwrap_or("text"),
                        el,
                        frame,
                    );
                }
                Vec::new()
            }
            "data" => {
                let Some(column) = prop(el, "resultSetColumn") else {
                    return Vec::new();
                };
                self.data_item(column, name, el, refs, frame)
            }
            "auto-text" => {
                let kind = prop(el, "type").unwrap_or("").trim();
                let hints = self.style_hints(el);
                // WP6 Pagina: cell auto-text becomes a template text node.
                match kind {
                    "page-number" => {
                        let mut node = v2build::text(
                            self.ids.alloc(non_empty(name).unwrap_or("auto-text")),
                            "{page}",
                            frame,
                        );
                        node.style_hints = hints;
                        vec![node]
                    }
                    "total-page" => {
                        let mut node = v2build::text(
                            self.ids.alloc(non_empty(name).unwrap_or("auto-text")),
                            "{pages}",
                            frame,
                        );
                        node.style_hints = hints;
                        vec![node]
                    }
                    other => {
                        self.ledger.open(
                            "loss.format.page-numbers",
                            non_empty(name).unwrap_or("auto-text"),
                            format!("auto-text '{name}' (type '{other}') dropped"),
                        );
                        Vec::new()
                    }
                }
            }
            // Nested data regions / containers inside a cell keep their own
            // prop-driven geometry (local origin, no cursor).
            "table" | "list" | "grid" | "free-form" => {
                let mut local = 0_i64;
                match el.tag_name().name() {
                    "table" => self.table(el, name, &mut local),
                    "list" => self.list(el, name, &mut local),
                    "grid" => self.grid(el, name, &mut local),
                    _ => {
                        let local_nodes = self.report_items(el, refs, &mut local);
                        if local_nodes.is_empty() {
                            Vec::new()
                        } else {
                            vec![framed_section(
                                self.ids.alloc(non_empty(name).unwrap_or("section")),
                                local_nodes,
                                frame,
                            )]
                        }
                    }
                }
            }
            "image" => self.image_nodes(el, name, frame),
            "extended-item" => {
                let kind = attr(el, "extensionName").unwrap_or("unknown");
                if kind == "Chart" {
                    // D014 / WP10 (docs/FORMAT.md §Chart): the model parse in
                    // the cell context (prop-driven geometry, local origin).
                    return self.chart_item(el, name, frame);
                }
                // D018 / CE4: unknown extension, typed failure (see the body
                // walk above).
                self.errors.push(ImportError::new(
                    "decode.construct-unknown",
                    non_empty(name).unwrap_or("extended-item"),
                    format!("object '{name}' (extended item '{kind}') is not supported"),
                ));
                Vec::new()
            }
            other => {
                self.errors.push(ImportError::new(
                    "decode.construct-unknown",
                    non_empty(name).unwrap_or(other),
                    format!("object '{name}' (unsupported item '{other}') dropped"),
                ));
                Vec::new()
            }
        }
    }

    fn push_region(&mut self, label: &str) {
        self.region_stack.push(label.to_string());
    }

    fn pop_region(&mut self) {
        self.region_stack.pop();
    }

    /// The (collection, alias) pair a data region binds, without ledger rows:
    /// the container's `dataSet` property, else the `data` placeholder.
    /// [`Self::repeat_node`] derives the same pair and adds the row
    /// where the repeat is actually built; the detail-scope pass needs the
    /// alias before the region lowers (WP4 follow-up).
    /// The (source id, alias) pair a data region binds (CE2, D019): the
    /// container's `dataSet` property (declared on demand), else the first
    /// declared data set, else a source declared from the region's own
    /// columns. Never a placeholder. BIRT data set names are case-sensitive,
    /// so the lookup is exact-only (`sources.index_of`): a case-mismatched
    /// `dataSet` reference is a distinct usage-declared source, never bound to
    /// the declared data set.
    fn region_scope(&mut self, container: X<'_, '_>) -> (String, String) {
        let index = match prop(container, "dataSet").filter(|v| !v.trim().is_empty()) {
            Some(ds) => match self.sources.index_of(ds.trim()) {
                Some(index) => index,
                None => self.sources.declare(
                    &mut self.data_sources,
                    ds.trim(),
                    "dataset",
                    Some(format!(
                        "BIRT data set '{}' referenced by a region",
                        ds.trim()
                    )),
                    None,
                ),
            },
            None => match self.sources.first_index() {
                Some(index) => index,
                None => self.sources.declare(
                    &mut self.data_sources,
                    "region-rows",
                    "dataset",
                    Some("rows of a data region".to_string()),
                    None,
                ),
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
        self.sources.stamp_model_paths(&mut self.catalog.fields);
    }

    fn repeat_node(
        &mut self,
        name: &str,
        label: &str,
        children: Vec<Node>,
        container: X<'_, '_>,
        frame: rpt_core::Frame,
        groups: Vec<GroupDef>,
    ) -> Vec<Node> {
        if self.region_stack.len() > 1 && !self.nested_region_noted {
            self.nested_region_noted = true;
            // Nested data regions → nested repeats: the mapping is final
            // (LOSS-MAP loss.band.detail-static, closure flow) — no ledger
            // entry.
        }
        let (collection, alias) = self.region_scope(container);
        let _ = label;
        let id = self.ids.alloc(non_empty(name).unwrap_or(label));
        let node = v2build::node(id, NodeKind::Repeat)
            .with_children(children)
            .with_frame(frame)
            .with_repeat(v2build::repeat(collection, alias, groups, None));
        vec![node]
    }

    /// Map the rows of one block (header/footer): each cell becomes a box at
    /// its column offset / row offset, extents from the column width / row
    /// height (µm; determined geometry, 0 when the source has none).
    fn map_rows(&mut self, rows_el: Option<X<'_, '_>>, col_x: &[i64], col_mm: &[f64]) -> Vec<Node> {
        let Some(rows_el) = rows_el else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for row in children(rows_el, "row") {
            let row_h = units::mm_to_um(Self::size_mm(row, "height"));
            for (j, cell) in children(row, "cell").iter().enumerate() {
                let mut cell_refs = Vec::new();
                let mut cell_cursor = 0_i64;
                let box_ = CellBox {
                    x: col_x.get(j).copied().unwrap_or(0),
                    y: 0,
                    w: units::mm_to_um(col_mm.get(j).copied().unwrap_or(0.0)),
                    h: row_h,
                };
                for item in cell.children().filter(|c| c.is_element() && is_item(c)) {
                    out.extend(self.cell_item(item, &box_, &mut cell_refs, &mut cell_cursor));
                }
            }
        }
        out
    }

    /// Detail rows split into static (hoisted) and field-holding (dynamic)
    /// cells; dynamic cells position relative to the first dynamic row (the
    /// repeat row box). Returns the nodes plus the block heights and the
    /// first dynamic row offset in µm.
    fn detail_rows(
        &mut self,
        t: X<'_, '_>,
        col_x: &[i64],
        col_mm: &[f64],
    ) -> (Vec<Node>, Vec<Node>, i64, i64, i64) {
        let mut hoisted: Vec<Node> = Vec::new();
        let mut dynamic: Vec<Node> = Vec::new();
        let mut static_h = 0_i64;
        let mut dyn_h = 0_i64;
        let mut first_dyn: Option<i64> = None;
        let mut acc = 0_i64;
        for row in child(t, "detail")
            .map(|d| children(d, "row"))
            .unwrap_or_default()
        {
            let row_h = units::mm_to_um(Self::size_mm(row, "height"));
            let mut row_refs = Vec::new();
            let mut row_nodes: Vec<Node> = Vec::new();
            for (j, cell) in children(row, "cell").iter().enumerate() {
                let mut cell_refs = Vec::new();
                let mut cell_cursor = 0_i64;
                let box_ = CellBox {
                    x: col_x.get(j).copied().unwrap_or(0),
                    y: acc,
                    w: units::mm_to_um(col_mm.get(j).copied().unwrap_or(0.0)),
                    h: row_h,
                };
                for item in cell.children().filter(|c| c.is_element() && is_item(c)) {
                    row_nodes.extend(self.cell_item(item, &box_, &mut cell_refs, &mut cell_cursor));
                }
                row_refs.extend(cell_refs);
            }
            if row_nodes.is_empty() {
                acc += row_h;
                continue;
            }
            if row_refs.is_empty() {
                hoisted.extend(row_nodes);
                static_h += row_h;
            } else {
                if first_dyn.is_none() {
                    first_dyn = Some(acc);
                }
                let rel = acc - first_dyn.unwrap_or(0);
                for mut node in row_nodes {
                    shift_frame_y(&mut node, rel);
                    dynamic.push(node);
                }
                dyn_h += row_h;
            }
            acc += row_h;
        }
        (hoisted, dynamic, static_h, dyn_h, first_dyn.unwrap_or(0))
    }

    /// The data region's groups (WP8, docs/FORMAT.md §Groups): each `<group>`
    /// element lowers when its `keyExpr` is one `row["Column"]` reference — the
    /// key is row-relative; anything else keeps its `Open` row with the payload.
    /// The `sort-direction` property maps per level (BIRT sorts group instances
    /// ascending by default). Shells return in nesting order; the bands map in
    /// `table_at` where the column geometry is known.
    fn collect_groups(
        &mut self,
        container: X<'_, '_>,
        label: &str,
    ) -> Vec<(String, Option<String>, SortDir)> {
        let Some(groups) = child(container, "groups") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for group in groups
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "group")
        {
            let gname = attr(group, "name").unwrap_or("unnamed").to_string();
            let key = prop(group, "keyExpr")
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .and_then(birt_row_key);
            let sort_dir = match prop(group, "sort-direction").map(str::trim) {
                Some("desc") => SortDir::Desc,
                Some("none") => SortDir::None,
                _ => SortDir::Asc,
            };
            if let Some(key_path) = key {
                out.push((gname, Some(key_path), sort_dir));
            } else {
                let raw = prop(group, "keyExpr").unwrap_or("");
                self.ledger
                    .open(
                        "loss.group.key",
                        format!("{label}.{gname}"),
                        format!(
                            "data region '{label}': group '{gname}' key expression does not lower to a field-value key"
                        ),
                    )
                    .with_payload(raw.trim().to_string());
            }
        }
        out
    }

    /// Build the IR groups of one data region (WP8): the group `<header>` /
    /// `<footer>` rows map with the column geometry into the bands; group
    /// bands on a list (no columns) keep an row.
    fn build_group_defs(
        &mut self,
        container: X<'_, '_>,
        label: &str,
        shells: &[(String, Option<String>, SortDir)],
        col_x: &[i64],
        col_mm: &[f64],
        with_columns: bool,
    ) -> Vec<GroupDef> {
        let Some(groups) = child(container, "groups") else {
            return Vec::new();
        };
        let elements = groups
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "group")
            .collect::<Vec<_>>();
        let mut out = Vec::new();
        for (index, shell) in shells.iter().enumerate() {
            let Some(key_path) = &shell.1 else {
                continue;
            };
            let Some(group) = elements.get(index) else {
                continue;
            };
            let (header, footer) = if with_columns {
                // Group bands render inside the repeat with the boundary row
                // active: their `dataSetRow`/`row` refs bind the same loop
                // alias as the detail content (WP4 follow-up).
                let (outer_source_id, outer_alias) = self.region_scope(container);
                let outer_prefix = self.field_prefix.replace(outer_alias);
                let outer_source = self.field_source.replace(outer_source_id);
                let header = self.map_rows(child(*group, "header"), col_x, col_mm);
                let footer = self.map_rows(child(*group, "footer"), col_x, col_mm);
                self.field_prefix = outer_prefix;
                self.field_source = outer_source;
                (header, footer)
            } else {
                (Vec::new(), Vec::new())
            };
            let header = if header.is_empty() {
                None
            } else {
                if !with_columns {
                    self.ledger.open(
                        "loss.group.bands",
                        format!("{label}.{}", shell.0),
                        "list group band content has no column geometry; dropped",
                    );
                }
                let height = band_height_um(None, &header);
                Some(framed_section(
                    self.ids.alloc(&format!("{label}-{}-header", shell.0)),
                    header,
                    frame_um(
                        0,
                        0,
                        col_mm.iter().map(|w| units::mm_to_um(*w)).sum(),
                        height,
                    ),
                ))
            };
            let footer = if footer.is_empty() {
                None
            } else {
                let height = band_height_um(None, &footer);
                Some(framed_section(
                    self.ids.alloc(&format!("{label}-{}-footer", shell.0)),
                    footer,
                    frame_um(
                        0,
                        0,
                        col_mm.iter().map(|w| units::mm_to_um(*w)).sum(),
                        height,
                    ),
                ))
            };
            // D018 / CE3: BIRT group pagination properties.
            let repeat_header = prop(*group, "repeatHeader")
                .map(|value| value.trim() != "false")
                .unwrap_or(true);
            let start_new_page = matches!(
                prop(*group, "pageBreakBefore").map(str::trim),
                Some("always" | "before" | "true")
            );
            out.push(GroupDef {
                id: crate::totals::sanitize_total_id(&format!(
                    "{}-{}",
                    crate::totals::sanitize_total_id(label),
                    crate::totals::sanitize_total_id(&shell.0)
                )),
                key_path: key_path.clone(),
                period: None,
                sort_dir: shell.2.clone(),
                // BIRT re-prints a spanning group's header by default.
                repeat_header,
                keep_together: None,
                visible_groups_per_page: None,
                start_new_page: Some(start_new_page),
                union: None,
                min_height_to_start_new_page: None,
                reset_page_number: None,
                header,
                footer,
            });
        }
        out
    }

    // Page bands become role sections (`pageHeader`/`pageFooter`): the paginator
    // stamps them on every page at their frame position (header at the top of
    // the content box, footer at the bottom). Items map per element with their
    // own frames; auto-text page kinds flip `showPageNumbers`.
    fn page_band(&mut self, band: Option<X<'_, '_>>, which: Running, out: &mut Vec<Node>) {
        let Some(band) = band else {
            return;
        };
        if !band.children().any(|c| c.is_element() && is_item(&c)) {
            return;
        }
        let mut refs = Vec::new();
        let mut cursor = 0_i64;
        let nodes = self.report_items(band, &mut refs, &mut cursor);
        if nodes.is_empty() {
            return;
        }
        let src_h = prop(band, "height")
            .and_then(parse_size_mm)
            .map(units::mm_to_um);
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
        sources: Sources::default(),
        content_w_um: 0,
        content_h_um: 0,
        ids: IdAlloc::default(),
        styles: HashMap::new(),
        style_map_noted: std::collections::HashSet::new(),
        style_missing_noted: Vec::new(),
        binding_scopes: Vec::new(),
        field_prefix: None,
        field_source: None,
        region_stack: Vec::new(),
        html_text_noted: false,
        highlight_rules_noted: false,
        nested_region_noted: false,
        asset_index: HashMap::new(),
        embedded_names: HashMap::new(),
        errors: Vec::new(),
        external_styles: false,
    };

    ctx.collect_definitions(root)?;

    let (header_band, footer_band) = {
        let setup = child(root, "page-setup");
        if let Some(p) = &setup {
            let extras = children(*p, "simple-master-page");
            if extras.len() > 1 {
                ctx.ledger.open(
                    "loss.geometry.extra-pages",
                    "page-setup",
                    format!(
                        "{} extra master page(s) dropped (IR v0 has a single page setup)",
                        extras.len() - 1
                    ),
                );
            }
        }
        (
            setup
                .and_then(|p| child(p, "simple-master-page").and_then(|m| child(m, "page-header"))),
            setup
                .and_then(|p| child(p, "simple-master-page").and_then(|m| child(m, "page-footer"))),
        )
    };

    let page_setup = page_setup(root, &mut ctx.ledger)?;
    let (content_w_mm, content_h_mm) = content_box_mm(&page_setup);
    ctx.content_w_um = units::mm_to_um(content_w_mm);
    ctx.content_h_um = units::mm_to_um(content_h_mm);

    let mut out: Vec<Node> = Vec::new();
    // Page bands are stamped on every page by the paginator (role sections);
    // body items keep their absolute positions as stack shifts.
    ctx.page_band(header_band, Running::Header, &mut out);
    let Some(body) = child(root, "body") else {
        return Err(ImportError::new(
            "import.no-body",
            "report",
            "no <body> found; the source is not a printable report",
        ));
    };
    {
        let mut refs = Vec::new();
        let mut cursor = 0_i64;
        out.extend(ctx.report_items(body, &mut refs, &mut cursor));
    }
    ctx.page_band(footer_band, Running::Footer, &mut out);

    // CE2 (D019): the declared data sets project into the IR after the region
    // walk — usage-added columns included.
    ctx.finish_sources();

    let mut document = v2build::node(NodeId::new("root").expect("literal id"), NodeKind::Section)
        .with_frame(frame_um(0, 0, ctx.content_w_um, 0));
    if !out.is_empty() {
        document.children = Some(out);
    }

    let meta = v2build::meta(
        "birt",
        source_name.to_string(),
        prop(root, "title")
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string),
    );

    let page_setup = PageSetup {
        running_header: None,
        running_footer: None,
        show_page_numbers: None,
        ..page_setup
    };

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
        variables: Vec::new(),
        decisions: Vec::new(),
    });
    v2build::finish(ir, ledger, source_name)
}

fn page_setup<'a, 'input>(
    root: X<'a, 'input>,
    ledger: &mut LossLedger,
) -> Result<PageSetup, ImportError> {
    let (mut w, mut h) = (215.9_f64, 279.4_f64);
    let (mut top, mut right, mut bottom, mut left) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    let Some(master) = child(root, "page-setup").and_then(|p| child(p, "simple-master-page"))
    else {
        // `<page-setup>` is optional in BIRT: the documented importer default
        // is Letter (typed warning, not a coverage row).
        ledger.diagnostic(
            "decode.page-default",
            "page-setup",
            "no page setup found; letter (BIRT default) assumed",
        );
        return Ok(default_page_setup());
    };
    let page_type = prop(master, "type")
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    match page_type.as_str() {
        "" | "custom" => {
            let width = prop(master, "width").and_then(parse_size_mm);
            let height = prop(master, "height").and_then(parse_size_mm);
            match (width, height) {
                (Some(wv), Some(hv)) => {
                    w = wv;
                    h = hv;
                }
                _ => {
                    ledger.diagnostic(
                        "decode.page-default",
                        "simple-master-page",
                        "master page has neither a page type nor a custom size; letter assumed",
                    );
                }
            }
        }
        other => {
            let Some((wv, hv)) = paper_size_mm(other) else {
                return Err(ImportError::new(
                    "decode.value-unsupported",
                    "simple-master-page",
                    format!("page type '{other}' is not a supported paper size"),
                ));
            };
            w = wv;
            h = hv;
        }
    }
    if let Some(margins) = prop_el(master, "margins") {
        for (name, slot) in [
            ("top", &mut top),
            ("right", &mut right),
            ("bottom", &mut bottom),
            ("left", &mut left),
        ] {
            if let Some(v) = prop(margins, name) {
                *slot = parse_size_mm(v).ok_or_else(|| {
                    ImportError::new(
                        "decode.value-unparseable",
                        format!("margins.{name}"),
                        format!("margins/{name} '{v}' unparseable"),
                    )
                })?;
            }
        }
    }
    let columns: Option<u32> = prop(master, "columns")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|c| *c > 1);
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

fn default_page_setup() -> PageSetup {
    PageSetup {
        size: PageSize::Preset(PresetSize::Letter),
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
    }
}

/// A table/grid cell box in µm, relative to the container top/left (`x` =
/// column offset, `y` = row offset, extents from the column width / row
/// height).
struct CellBox {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}

/// Shifts a node's frame origin vertically by µm (row-relative placement
/// inside the repeat row box). Nested frames stay untouched: they are
/// relative to their own parent box.
fn shift_frame_y(node: &mut Node, dy_um: i64) {
    if let Some(frame) = node.frame.as_mut() {
        let y_um = (frame.y.as_f64() * 1000.0).round() as i64 + dy_um;
        if let Some(signed) = rpt_core::MmSigned::from_f64(y_um as f64 / 1000.0) {
            frame.y = signed;
        }
    }
}

// Plain fast paths: the whole expression is one reference.
fn bracket_ref<'a>(body: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = body.strip_prefix(prefix)?.strip_suffix(']')?;
    let name = rest.trim().strip_prefix('"')?.strip_suffix('"')?;
    let name = name.trim();
    (!name.is_empty() && !name.contains('"')).then_some(name)
}

fn params_ref(body: &str) -> Option<&str> {
    let rest = body.strip_prefix("params[")?;
    let end = rest.find(']')?;
    let name = rest[..end].trim().trim_matches('"').trim();
    if name.is_empty() {
        return None;
    }
    let tail = rest[end + 1..].trim();
    if tail.is_empty() || tail == ".value" {
        return Some(name);
    }
    None
}

struct ScannedRefs {
    fields: Vec<String>,
    params: Vec<String>,
    aggregates: usize,
}

// References inside compound JavaScript expressions, in first-seen order.
fn scan_refs(body: &str) -> ScannedRefs {
    let mut out = ScannedRefs {
        fields: Vec::new(),
        params: Vec::new(),
        aggregates: 0,
    };
    let scan = |marker: &str, sink: &mut dyn FnMut(&str)| {
        let mut i = 0usize;
        while let Some(pos) = body[i..].find(marker) {
            let start = i + pos + marker.len();
            match body[start..].find(['"', '\'']) {
                Some(open) => {
                    let after = &body[start + open + 1..];
                    match after.find(['"', '\'']) {
                        Some(close) => {
                            sink(after[..close].trim());
                            i = start + open + 1 + close + 1;
                        }
                        None => break,
                    }
                }
                None => break,
            }
        }
    };
    scan("dataSetRow[", &mut |name| {
        if !name.is_empty() && !out.fields.iter().any(|f| f == name) {
            out.fields.push(name.to_string());
        }
    });
    scan("row[", &mut |name| {
        if !name.is_empty() && !out.fields.iter().any(|f| f == name) {
            out.fields.push(name.to_string());
        }
    });
    scan("params[", &mut |name| {
        if !name.is_empty() && !out.params.iter().any(|p| p == name) {
            out.params.push(name.to_string());
        }
    });
    let mut rest = body;
    while let Some(pos) = rest.find("Total.") {
        out.aggregates += 1;
        rest = &rest[pos + "Total.".len()..];
    }
    out
}

// Minimal HTML flattening: drop tags, keep text, decode the common entities.
fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut chars = html.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            for c2 in chars.by_ref() {
                if c2 == '>' {
                    break;
                }
            }
            continue;
        }
        if c == '&' {
            let rest: String = chars.clone().take(8).collect();
            let entity = match rest.find(';') {
                Some(end) => &rest[..end],
                None => "",
            };
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                _ => None,
            };
            if let Some(d) = decoded {
                out.push(d);
                for _ in 0..=entity.len() {
                    chars.next();
                }
                continue;
            }
        }
        out.push(c);
    }
    out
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

// ROM helpers: values live in named <property>/<expression> children.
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

fn prop_el<'a, 'input>(n: X<'a, 'input>, name: &str) -> Option<X<'a, 'input>> {
    n.children().find(|c| {
        c.is_element() && c.tag_name().name() == "property" && attr(*c, "name") == Some(name)
    })
}

fn prop<'a, 'input>(n: X<'a, 'input>, name: &str) -> Option<&'a str> {
    prop_el(n, name).and_then(|el| el.text())
}

fn structures<'a, 'input>(n: X<'a, 'input>, list_name: &str) -> Vec<X<'a, 'input>> {
    n.children()
        .find(|c| {
            c.is_element()
                && c.tag_name().name() == "list-property"
                && attr(*c, "name") == Some(list_name)
        })
        .map(|lp| {
            lp.children()
                .filter(|c| c.is_element() && c.tag_name().name() == "structure")
                .collect()
        })
        .unwrap_or_default()
}

fn structure_prop<'a, 'input>(s: X<'a, 'input>, name: &str) -> Option<&'a str> {
    prop(s, name)
}

fn structure_expr<'a, 'input>(s: X<'a, 'input>, name: &str) -> Option<String> {
    s.children()
        .find(|c| {
            c.is_element() && c.tag_name().name() == "expression" && attr(*c, "name") == Some(name)
        })
        .and_then(|el| el.text())
        .map(str::to_string)
}

/// The JS lowering dialect (docs/EXPRESSIONS.md): ternary, member calls,
/// 0-based string indices; BIRT `Total.*` aggregates are handled by the host.
const JS_DIALECT: crate::expr::parser::Dialect = crate::expr::parser::Dialect {
    keywords: &[],
    caret_power: false,
    amp_concat: false,
    ternary: true,
    hash_dates: false,
    member_calls: true,
    statements: false,
    basic: false,
    one_based_strings: false,
    token_dotnet: false,
};

/// The lowering host for BIRT JavaScript expressions (docs/EXPRESSIONS.md
/// §2.5): `dataSetRow["X"]` / `row["X"]` / `params["X"]` map onto the cursor,
/// and `Total.fn(...)` registers the WP4 aggregate.
struct BirtExprHost<'a> {
    ctx: &'a mut Ctx,
    refs: Vec<String>,
}

impl crate::expr::Host for BirtExprHost<'_> {
    fn map_ref(
        &mut self,
        at: usize,

        src: &[char],
    ) -> Option<Result<crate::expr::parser::Mapped, crate::expr::LowerError>> {
        let rest: String = src[at..].iter().collect();
        let trimmed = rest.trim_start();
        let skipped = rest.len() - trimmed.len();
        for marker in ["dataSetRow[", "row[", "params["] {
            let Some(name_part) = trimmed.strip_prefix(marker) else {
                continue;
            };
            let Some(close) = name_part.find(']') else {
                continue;
            };
            let inner = name_part[..close]
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .trim();
            let name = inner
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| inner.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(inner)
                .trim();
            if name.is_empty() {
                continue;
            }
            let mut end = at + skipped + marker.chars().count() + close + 1;
            // params["X"].value consumes the member access too.
            let after = name_part[close + 1..].trim_start();
            if marker == "params[" && after.starts_with(".value") {
                end += after.find(".value").map(|i| i + 6).unwrap_or(0);
            }
            let mapped = match marker {
                "params[" => {
                    let path = self.ctx.ensure_param(name);
                    crate::expr::parser::Mapped {
                        script: format!("param(\"{name}\")"),
                        path,
                        end,
                    }
                }
                _ => {
                    let path = self.ctx.bind_field(name);
                    self.refs.push(path.clone());
                    crate::expr::parser::Mapped {
                        script: format!("field(\"{path}\")"),
                        path,
                        end,
                    }
                }
            };
            return Some(Ok(mapped));
        }
        None
    }

    fn register_aggregate(
        &mut self,
        kind: rpt_core::TotalKind,
        field_path: &str,
        hint: &str,
    ) -> String {
        let shape = format!("{}|{}|report|", kind.as_str(), field_path);
        let id = self.ctx.totals.ensure(
            &shape,
            Some(&crate::totals::sanitize_total_id(&format!("expr-{hint}"))),
            kind,
            field_path,
            rpt_core::TotalScope::Report,
            None,
        );
        self.refs.push(field_path.to_string());
        id
    }
}

/// A BIRT literal default typed by the declared `FieldType`; non-literals
/// return `None` (the caller keeps the `Open` row).
fn birt_default_literal(raw: &str, kind: FieldType) -> Option<serde_json::Value> {
    match kind {
        FieldType::Number => raw.parse::<f64>().ok().map(|v| {
            serde_json::Number::from_f64(v)
                .map(serde_json::Value::Number)
                .unwrap_or(serde_json::Value::String(raw.to_string()))
        }),
        FieldType::Boolean => raw.parse::<bool>().ok().map(serde_json::Value::Bool),
        FieldType::String | FieldType::Date => Some(serde_json::Value::String(raw.to_string())),
    }
}

/// A BIRT `row["Column"]` key expression: the one shape that lowers to a
/// row-relative field path. Anything else (calculations, `params[...]`,
/// concatenated references) stays `Open` with its payload.
fn birt_row_key(expr: &str) -> Option<String> {
    let rest = expr.trim().strip_prefix("row[")?;
    if !rest.ends_with(']') || !rest.starts_with('"') {
        return None;
    }
    let inner = &rest[1..rest.len() - 2];
    if inner.is_empty() || inner.contains('"') {
        return None;
    }
    Some(inner.to_string())
}

/// The category/series resolution of a parsed BIRT chart model (docs/
/// FORMAT.md §Chart): the category reads one plain `row["X"]` definition and
/// every value series one plain `row["Y"]` definition with an aggregate
/// function in the closed finalizable kind list — anything else keeps the
/// `Open` row with the payload.
fn birt_chart_leaf(
    ctx: &mut Ctx,
    owner: &str,
    kind: ChartKind,
    root: X<'_, '_>,
    frame: rpt_core::Frame,
) -> Vec<Node> {
    let mut open = |reason: String, payload: String| -> Vec<Node> {
        ctx.ledger
            .open("loss.kind.chart", owner.to_string(), reason)
            .with_payload(payload);
        Vec::new()
    };
    fn kids<'a, 'input>(n: X<'a, 'input>, tag: &str) -> Vec<X<'a, 'input>> {
        n.children()
            .filter(|c| c.is_element() && c.tag_name().name() == tag)
            .collect()
    }
    let text_of =
        |n: X<'_, '_>| -> String { n.text().map(str::trim).unwrap_or_default().to_string() };
    let category;
    let series_defs: Vec<X<'_, '_>>;
    if kind == ChartKind::Pie {
        // The slice keys ride the series' grouping; the value the series'
        // data definition.
        series_defs = kids(root, "SeriesDefinitions")
            .into_iter()
            .flat_map(|sd| kids(sd, "SeriesDefinition"))
            .collect();
        category = series_defs.first().and_then(|sd| {
            sd.descendants()
                .find(|d| d.is_element() && d.tag_name().name() == "Definition")
                .map(text_of)
        });
    } else {
        // The first Axis is the category axis; the later axes carry the
        // value series.
        let axes: Vec<X<'_, '_>> = kids(root, "Axis");
        category = axes.first().and_then(|axis| {
            axis.descendants()
                .find(|d| d.is_element() && d.tag_name().name() == "Definition")
                .map(text_of)
        });
        series_defs = axes
            .iter()
            .skip(1)
            .flat_map(|axis| kids(*axis, "SeriesDefinitions"))
            .flat_map(|sd| kids(sd, "SeriesDefinition"))
            .collect();
    }
    let Some(category) = category.and_then(|raw| {
        bracket_ref(raw.trim(), "row[")
            .or_else(|| bracket_ref(raw.trim(), "dataSetRow["))
            .map(str::to_string)
    }) else {
        return open(
            format!(
                "chart '{owner}' category does not read one plain row field; the closed shape buckets by a field value per source row"
            ),
            String::new(),
        );
    };
    if series_defs.is_empty() {
        return open(
            format!(
                "chart '{owner}' carries no value series; nothing renders without inventing one"
            ),
            String::new(),
        );
    }
    let mut series: Vec<ChartSeries> = Vec::new();
    for def in &series_defs {
        let Some(data_definition) = def
            .descendants()
            .find(|d| d.is_element() && d.tag_name().name() == "DataDefinition")
        else {
            return open(
                format!(
                    "chart '{owner}' series carries no data definition; the closed shape aggregates one field"
                ),
                String::new(),
            );
        };
        let value_raw = data_definition
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == "Definition")
            .map(text_of)
            .unwrap_or_default();
        let agg_raw = data_definition
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == "AggregateFunction")
            .map(text_of);
        let Some(path) = bracket_ref(value_raw.trim(), "row[")
            .or_else(|| bracket_ref(value_raw.trim(), "dataSetRow["))
            .map(str::to_string)
        else {
            return open(
                format!(
                    "chart '{owner}' series value does not read one plain row field; the closed shape aggregates a field value"
                ),
                value_raw.clone(),
            );
        };
        let Some(agg) = agg_raw.as_deref().and_then(birt_aggregate_kind) else {
            return open(
                format!(
                    "chart '{owner}' series value carries no aggregate function in the closed kind list; the closed shape aggregates per category"
                ),
                agg_raw.unwrap_or_default(),
            );
        };
        series.push(ChartSeries { path, agg });
    }
    // A pie renders one ring: a multi-series source pie is outside the closed
    // shape (the def never drops series silently).
    if kind == ChartKind::Pie && series.len() != 1 {
        return open(
            format!(
                "chart '{owner}' is a pie with {} series; a pie renders one ring",
                series.len()
            ),
            format!("{} series", series.len()),
        );
    }
    // The category/series fields join the catalog like every reference.
    ctx.ensure_field(&category);
    for s in &series {
        ctx.ensure_field(&s.path);
    }
    let id = ctx.ids.alloc(owner);
    let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame);
    node.chart = Some(v2build::chart(kind, category, series));
    vec![node]
}
