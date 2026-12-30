//! JasperReports JRXML (≤6.x shape) → Project IR.
//!
//! JRXML is XML with a `<jasperReport>` root (no namespace; units are pixels at
//! 72 dpi ≈ points). The import is **positioned** (schema `"1"`): bands become
//! framed sections, every `<reportElement>` becomes a `frame {x, y, width,
//! height}` in millimetres (`rpt-core::units`, px@72 → µm → mm at 3 decimals).
//! Shapes:
//! - Root attributes pageWidth/pageHeight + margins → `pageSetup` (px → mm,
//!   preset only within 0.5 mm); `columnCount > 1` → `pageSetup.columns`
//!   (down-then-across; `columnSpacing` dropped, noted).
//! - `<field>`/`<parameter>` declarations (root or `<mainDataset>`) fill the
//!   field catalog (`?P` paths for parameters; Jasper built-in parameters are
//!   skipped, reported). `queryString` is dropped, but its first `FROM` table
//!   seeds the detail repeat's collection, noted as inferred.
//! - Bands become framed sections in declaration order (title, pageHeader,
//!   columnHeader, detail, columnFooter, summary; group bands around detail):
//!   page bands → sections with `role: "pageHeader"`/`"pageFooter"` stamped by
//!   the paginator on every page (`$V{PAGE_NUMBER}` → `showPageNumbers`;
//!   decorative drawings are dropped, noted); `<detail>` → one `repeat` whose
//!   row stride is the band height; a detail holding no field references maps
//!   to static content instead.
//! - Expressions: `$F{X}` → binding; `$P{X}` → `?X`; `$V{PAGE_NUMBER}` → page
//!   numbers, other `$V{X}` → the variable's single-field expression
//!   (approximated) or dropped; quoted Java string literals → text; compounds
//!   bind when exactly one field is referenced (approximated), else dropped.
//! - Named `<style>`s resolve through parent chains into `styleHints`;
//!   conditional styles, format patterns and PDF font attributes are dropped,
//!   reported.

use std::collections::HashMap;

use rpt_core::v2::{
    ChartKind, ChartSeries, Field, FieldType as V2FieldType, GroupDef, Node, PageSetup, Role,
};
use rpt_core::{FieldType, Margins, NodeId, NodeKind, SortDir, TotalKind, TotalScope, units};
type X<'a, 'input> = roxmltree::Node<'a, 'input>;

use crate::source::{self, Sources};
use crate::totals::TotalRegistry;
use crate::util::{
    IdAlloc, band_height_um, band_role_section, band_section, content_box_mm, decode_text,
    ensure_xml_nesting, frame_um, framed_section, mm, non_empty, page_size, round1, sanitize_alias,
};
use crate::v2build;
use crate::{ImportError, ImportedProject, LossLedger, out_of_scope};

pub struct JrxmlImportOptions {
    pub source_name: String,
}

/// Probe: `Ok(())` when the bytes parse as a JRXML report; `Err(reason)` otherwise.
pub fn probe_jrxml(bytes: &[u8]) -> Result<(), String> {
    let text = decode_text(bytes)?;
    ensure_xml_nesting(&text).map_err(|error| error.message)?;
    let doc = roxmltree::Document::parse(&text).map_err(|err| format!("XML parse error: {err}"))?;
    check_root(doc.root_element())
}

pub fn import_jrxml(
    bytes: &[u8],
    options: &JrxmlImportOptions,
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

fn check_root(root: roxmltree::Node<'_, '_>) -> Result<(), String> {
    let local = root.tag_name().name();
    if local != "jasperReport" {
        return Err(format!(
            "root element is '{local}', expected 'jasperReport'"
        ));
    }
    Ok(())
}

// Jasper injects these at fill time; they are framework machinery, not data.
const BUILTIN_PARAMETERS: [&str; 12] = [
    "REPORT_CONNECTION",
    "REPORT_DATA_SOURCE",
    "REPORT_PARAMETERS_MAP",
    "REPORT_LOCALE",
    "REPORT_TIME_ZONE",
    "REPORT_RESOURCE_BUNDLE",
    "REPORT_SCRIPTLET",
    "REPORT_URL_HANDLER",
    "REPORT_MAX_COUNT",
    "SORT_FIELDS",
    "FILTER",
    "JASPER_REPORTS_CONTEXT",
];

fn jasper_class(class: &str) -> (FieldType, bool) {
    match class.trim() {
        "java.lang.Boolean" => (FieldType::Boolean, false),
        "java.lang.Integer"
        | "java.lang.Long"
        | "java.lang.Double"
        | "java.lang.Float"
        | "java.lang.Short"
        | "java.lang.Byte"
        | "java.math.BigDecimal"
        | "java.math.BigInteger"
        | "java.lang.Number" => (FieldType::Number, false),
        "java.util.Date"
        | "java.sql.Date"
        | "java.sql.Time"
        | "java.sql.Timestamp"
        | "java.util.Calendar"
        | "java.time.LocalDate"
        | "java.time.LocalDateTime"
        | "java.time.LocalTime"
        | "java.time.ZonedDateTime" => (FieldType::Date, false),
        "java.lang.String" | "java.lang.Object" | "java.lang.Character" | "" => {
            (FieldType::String, false)
        }
        _ => (FieldType::String, true),
    }
}

// JRXML page geometry is in pixels at 72 dpi (1 px = 1 pt = 25.4/72 mm).
fn px_to_mm(px: f64) -> f64 {
    px * 25.4 / 72.0
}

/// Jasper variable `calculation` → the fixed WP4 kind list. Exact semantics
/// only: Count (non-null value count), Variance/StandardDeviation (flavor
/// undocumented in the JR spec) and First/System stay out — they keep their
/// `Open` rows rather than matching a kind they do not have.
fn variable_kind(calculation: &str) -> Option<TotalKind> {
    let calc = calculation.trim();
    if calc.is_empty() || calc.eq_ignore_ascii_case("Nothing") {
        return None;
    }
    Some(match calc.to_ascii_lowercase().as_str() {
        "sum" => TotalKind::Sum,
        "average" => TotalKind::Avg,
        "lowest" => TotalKind::Min,
        "highest" => TotalKind::Max,
        "distinctcount" => TotalKind::CountDistinct,
        _ => return None,
    })
}

/// Jasper variable `resetType` → total scope. The default (no attribute) is
/// Report. Group/column resets need the repeat groups (WP8) — `None` keeps
/// the row Open.
fn variable_scope(reset_type: &str) -> Option<TotalScope> {
    let reset = reset_type.trim();
    if reset.is_empty() || reset.eq_ignore_ascii_case("Report") {
        return Some(TotalScope::Report);
    }
    if reset.eq_ignore_ascii_case("Page") {
        return Some(TotalScope::Page);
    }
    None
}

// Frames convert through the units module: px@72 → integer µm (exact 3-decimal mm).
fn px72_um(px: f64) -> i64 {
    units::px72_to_um(px)
}

enum Expr {
    Literal(String),
    Field(String),
    /// A mapped aggregate usage: the value is the `totals[]` entry with this
    /// id (the display node carries no binding).
    Total(String),
    /// A lowered formula script (D014 / WP5): the node binds the Rhai source.
    Script(String),
    /// A `{page}`/`{pages}` template token (WP6 Pagina): renders as a text
    /// node and substitutes via the runtime cursor.
    PageToken(&'static str),
    Dropped,
}

#[derive(Clone)]
struct VarInfo {
    expr: String,
    calculation: String,
    reset_type: String,
}

#[derive(Default, Clone)]
struct StyleAttr {
    font_name: Option<String>,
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

impl StyleAttr {
    /// The closed `NodeStyle` projection of a resolved attribute set (WP6):
    /// the struct is the destination, the attribute set is only merge glue.
    fn into_node_style(self) -> rpt_core::NodeStyle {
        rpt_core::NodeStyle {
            font_family: self.font_name,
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

fn merge_style(parent: StyleAttr, own: StyleAttr) -> StyleAttr {
    StyleAttr {
        font_name: own.font_name.or(parent.font_name),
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
    /// Declarative, inert data contract (rpts-v2 §9): the `queryString` the
    /// design declares, never executed (D006/D010).
    data_sources: v2build::DataSources,
    /// The declared sources and their columns (CE2, D019).
    sources: Sources,
    /// Page content box in µm (frames are relative to it; band width = its width).
    content_w_um: i64,
    content_h_um: i64,
    /// `columnCount > 1` → the paginator fills down-then-across.
    columns: Option<u32>,
    ids: IdAlloc,
    styles: HashMap<String, StyleAttr>,
    style_missing_noted: Vec<String>,
    /// Source style attributes outside the closed `NodeStyle` struct already
    /// noted (`loss.style.map`, one row per distinct attribute — WP6).
    style_map_noted: std::collections::HashSet<String>,
    variables: HashMap<String, VarInfo>,
    /// Declarations the import cannot lower (D018: fail loudly, never drop).
    errors: Vec<ImportError>,
    /// `true` when the source declares an external style provider
    /// (`<template>`): a style reference that misses the local sheet may
    /// resolve there.
    external_styles: bool,
    conditional_styles_noted: bool,
    markup_noted: bool,
    pdf_fonts_noted: bool,
    /// Embedded media (D014 / WP9, docs/FORMAT.md §Images): data-URI image
    /// expressions become self-contained `data:` image sources.
    asset_index: HashMap<String, String>,
    collection: Option<String>,
    /// The declared `<field>` columns, held until the query parse names the
    /// main dataset (CE2).
    declared_fields: Vec<(String, V2FieldType)>,
    /// The detail repeat's loop alias while its content lowers (D014 WP4
    /// follow-up): `$F{}` references inside the detail band bind
    /// `{alias}.{column}` — the FORMAT convention the runtime resolves
    /// loop-alias-first (docs/FORMAT.md "Evaluation semantics"). Row fields
    /// bound bare would fall through to the data root and render unbound.
    field_prefix: Option<String>,
    /// The data source the loop alias belongs to while the band lowers: the
    /// column type and the model path resolve against it (CE2).
    field_source: Option<String>,
    /// Row filter (D014 / WP11, docs/FORMAT.md §Filters): `<filterExpression>`
    /// lowers (Java dialect) into the detail repeat's record selection — a
    /// formula that does not lower keeps the
    /// Open row with the payload and the repeat renders the full collection.
    filter: Option<rpt_core::Expr>,
}

impl Ctx {
    /// The lowered record selection of `<filterExpression>` (D014 / WP11,
    /// docs/FORMAT.md §Filters): a Java-dialect expression lowers direct into
    /// the detail repeat's row filter (truthy keeps the row — the source
    /// condition is the keep condition). Ring-3 constructs carry their
    /// OutOfScope reason; anything else that does not lower keeps the
    /// Open row with the source payload — the repeat renders the full
    /// collection, never a truncated condition.
    fn lower_filter_expression(&mut self, el: X<'_, '_>) -> Option<rpt_core::Expr> {
        let raw = text(el).trim().to_string();
        if raw.is_empty() {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                "filterExpression",
                "filterExpression has an empty body",
            ));
            return None;
        }
        let lowered = {
            let mut host = JrxmlExprHost {
                ctx: self,
                depth: 0,
                refs: Vec::new(),
            };
            crate::expr::parser::lower_expression(&raw, JAVA_DIALECT, &mut host)
        };
        match lowered {
            Ok(script) if crate::expr::compiles(&script) => {
                Some(crate::expr::expr_binding(&script))
            }
            Ok(_) => {
                self.ledger
                    .open(
                        "loss.filter.expression",
                        "filterExpression",
                        "filterExpression does not lower to a compiling script; the repeat renders the full collection",
                    )
                    .with_payload(raw);
                None
            }
            Err(failure) => match failure {
                crate::expr::LowerError::OutOfScope { reason, detail } => {
                    self.ledger.out_of_scope(
                        "loss.kind.foreign",
                        "filterExpression",
                        reason,
                        format!("filterExpression '{raw}': {detail}"),
                    );
                    None
                }
                crate::expr::LowerError::Open(message) => {
                    self.ledger
                        .open(
                            "loss.filter.expression",
                            "filterExpression",
                            format!(
                                "filterExpression does not lower to Rhai ({message}); the repeat renders the full collection"
                            ),
                        )
                        .with_payload(raw);
                    None
                }
            },
        }
    }

    fn collect_definitions(&mut self, root: X<'_, '_>) {
        let imports = children(root, "import").len();
        if imports > 0 {
            self.ledger.out_of_scope(
                "loss.kind.foreign",
                "import",
                out_of_scope::FOREIGN_RUNTIME,
                format!("{imports} import declaration(s) dropped"),
            );
        }
        if child(root, "template").is_some() {
            // A template supplies named styles the file does not declare:
            // style references that miss the local sheet may resolve there.
            self.external_styles = true;
            self.ledger.open(
                "loss.style.templates",
                "template",
                "style template imports dropped",
            );
        }
        let report_fonts = children(root, "reportFont").len();
        if report_fonts > 0 {
            self.ledger.open(
                "loss.style.templates",
                "reportFont",
                format!("{report_fonts} legacy reportFont declaration(s) dropped"),
            );
        }
        if child(root, "scriptlet").is_some() {
            self.ledger.out_of_scope(
                "loss.kind.foreign",
                "scriptlet",
                out_of_scope::FOREIGN_RUNTIME,
                "scriptlets dropped",
            );
        }
        if child(root, "dataset").is_some() {
            self.ledger.open(
                "loss.kind.table-cell",
                "dataset",
                "component <dataset> declarations dropped (report-level <subDataset> declarations declare sources and models)",
            );
        }
        if let Some(count) = attr(root, "columnCount").and_then(|v| v.trim().parse::<u32>().ok())
            && count > 1
        {
            self.columns = Some(count);
            // The paginator fills equal columns down-then-across; a declared
            // columnSpacing has no IR equivalent.
            let spacing = attr(root, "columnSpacing")
                .and_then(parse_num)
                .unwrap_or(0.0);
            if spacing > 0.0 {
                self.ledger.open(
                    "loss.geometry.multi-column",
                    "columnSpacing",
                    "columnSpacing dropped (the paginator fills equal columns)",
                );
            }
        }
        for (flag, label) in [("isTitleNewPage", "title"), ("isSummaryNewPage", "summary")] {
            if attr(root, flag)
                .map(str::trim)
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            {
                self.ledger.open(
                    "loss.geometry.page-breaks",
                    flag,
                    format!("{flag}: {label} new-page behavior dropped (single flow)"),
                );
            }
        }

        let main = child(root, "mainDataset");

        let mut param_els = children(root, "parameter");
        if let Some(m) = main {
            param_els.extend(children(m, "parameter"));
        }
        for p in param_els {
            let name = attr(p, "name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            let class = attr(p, "class").unwrap_or("");
            let multi = matches!(
                class.trim(),
                "java.util.List" | "java.util.Collection" | "java.util.AbstractList"
            )
            .then_some(true);
            let (kind, approx) = jasper_class(class);
            if approx && multi.is_none() {
                self.ledger.open(
                    "loss.param.types",
                    format!("?{name}"),
                    format!("parameter '{name}' class '{class}' treated as string"),
                );
            }
            // WP6 Parametri: a literal `defaultValueExpression` becomes the
            // scalar default; a non-literal keeps its `Open` row.
            let default = child(p, "defaultValueExpression")
                .map(|d| text(d).trim().to_string())
                .filter(|s| !s.is_empty())
                .map(|expr| match java_string_literal(&expr) {
                    Some(literal) => Some(serde_json::Value::String(literal)),
                    None => {
                        let trimmed = expr.trim();
                        if trimmed.parse::<f64>().is_ok() {
                            serde_json::Number::from_f64(trimmed.parse::<f64>().unwrap())
                                .map(serde_json::Value::Number)
                        } else if trimmed == "true" || trimmed == "false" {
                            Some(serde_json::Value::Bool(trimmed == "true"))
                        } else {
                            self.ledger
                                .open(
                                    "loss.param.defaults",
                                    format!("?{name}"),
                                    format!(
                                        "default value expression of parameter '{name}' is not a literal; the prompt carries no default"
                                    ),
                                )
                                .with_payload(trimmed.to_string());
                            None
                        }
                    }
                })
                .unwrap_or(None);
            // CE2: Jasper's framework-injected parameters are first-class
            // declarations too — the prompt is the parameter name and the
            // framework type/default/list shape ride the same `fields[]`
            // attributes; the host supplies the value at fill time.
            if BUILTIN_PARAMETERS.contains(&name.as_str()) {
                self.catalog.push_field(source::parameter_field(
                    &name,
                    v2build::field_type(kind),
                    None,
                    default,
                    multi,
                ));
                continue;
            }
            let param = Some((None::<String>, default, multi));
            self.catalog.add(format!("?{name}"), kind, None, param);
        }

        let mut field_els = children(root, "field");
        if let Some(m) = main {
            field_els.extend(children(m, "field"));
        }
        for f in field_els {
            let name = attr(f, "name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            let class = attr(f, "class").unwrap_or("");
            let (kind, approx) = jasper_class(class);
            if approx {
                self.ledger.open(
                    "loss.format.field-types",
                    name.clone(),
                    format!("field '{name}' class '{class}' treated as string"),
                );
            }
            // Declared fields collect per source (CE2); the source is declared
            // after the query parse (its id is the FROM table when the query
            // carries one).
            self.declared_fields.push((name, v2build::field_type(kind)));
        }

        let mut var_els = children(root, "variable");
        if let Some(m) = main {
            var_els.extend(children(m, "variable"));
        }
        for v in var_els {
            let name = attr(v, "name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            let expr = child(v, "variableExpression")
                .map(text)
                .unwrap_or("")
                .trim()
                .to_string();
            let calculation = attr(v, "calculation").unwrap_or("").trim().to_string();
            let reset_type = attr(v, "resetType").unwrap_or("").trim().to_string();
            // D018 / CE3: every declaration is preserved. A non-aggregate
            // variable becomes a first-class executable definition; an
            // aggregate lowers into `totals[]` (WP4) or fails the import
            // loudly when its argument has no total shape.
            self.variables.insert(
                name,
                VarInfo {
                    expr,
                    calculation,
                    reset_type,
                },
            );
        }

        self.collect_styles(root);

        // The main dataset (CE2, D019): its id is the FROM table when the
        // query names one, else the declared `<mainDataset name>`, else the
        // report name. The source is always declared — the repeat binds a real
        // `dataSources[]` entry, never a placeholder.
        let query =
            child(root, "queryString").or_else(|| main.and_then(|m| child(m, "queryString")));
        let query_text = query
            .map(text)
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_string);
        let dataset_id = query_text
            .as_deref()
            .and_then(from_table)
            .or_else(|| main.and_then(|m| attr(m, "name")).map(str::to_string))
            .or_else(|| attr(root, "name").map(str::to_string))
            .unwrap_or_else(|| "report".to_string());
        let index = self.sources.declare(
            &mut self.data_sources,
            &dataset_id,
            "sql",
            Some(format!("JasperReports dataset '{dataset_id}'")),
            query_text.clone(),
        );
        for (name, kind) in std::mem::take(&mut self.declared_fields) {
            self.sources.add_column(index, &name, kind);
        }
        self.collection = Some(self.sources.id(index).to_string());
        if query_text.is_some() {
            // Execution stays with the host (D010); the query text itself is
            // declared inert in `dataSources[]` (rpts-v2 §9).
            self.ledger.out_of_scope(
                "loss.data.connections",
                "queryString",
                out_of_scope::HOST_DATA,
                "queryString execution stays with the host (text declared inert in dataSources)",
            );
        }

        // Report-level sub-datasets (D019 / DM4): each `<subDataset name>` is a
        // declared source with its own field contract and model. The detail
        // repeat keeps binding the main dataset; sub-dataset fields stay
        // bindable under their own alias. A sub-dataset that declares no field
        // keeps its source (query only) and no model — never an invented shape.
        for sub in children(root, "subDataset") {
            let name = attr(sub, "name").unwrap_or("").trim();
            if name.is_empty() {
                continue;
            }
            let sub_query = child(sub, "queryString")
                .map(text)
                .map(str::trim)
                .filter(|q| !q.is_empty())
                .map(str::to_string);
            let index = self.sources.declare(
                &mut self.data_sources,
                name,
                "sql",
                Some(format!("JasperReports subdataset '{name}'")),
                sub_query,
            );
            for f in children(sub, "field") {
                let fname = attr(f, "name").unwrap_or("").trim().to_string();
                if fname.is_empty() {
                    continue;
                }
                let class = attr(f, "class").unwrap_or("");
                let (kind, approx) = jasper_class(class);
                if approx {
                    self.ledger.open(
                        "loss.format.field-types",
                        format!("{name}.{fname}"),
                        format!(
                            "subdataset '{name}' field '{fname}' class '{class}' treated as string"
                        ),
                    );
                }
                self.sources
                    .add_column(index, &fname, v2build::field_type(kind));
            }
        }

        // The record selection lowers after the query parse: its `$F{}`
        // references carry the detail loop alias (WP4 follow-up), so the
        // runtime filter evaluates them per row (docs/FORMAT.md §Filters).
        if let Some(filter) = child(root, "filterExpression") {
            let alias = self.detail_alias_quiet();
            self.field_prefix = Some(alias);
            self.field_source = self.collection.clone();
            self.filter = self.lower_filter_expression(filter);
            self.field_prefix = None;
            self.field_source = None;
        }
    }

    fn collect_styles(&mut self, root: X<'_, '_>) {
        let styles = children(root, "style");
        if styles.is_empty() {
            return;
        }
        if styles
            .iter()
            .any(|s| child(*s, "conditionalStyle").is_some())
            && !self.conditional_styles_noted
        {
            self.conditional_styles_noted = true;
            self.ledger.open(
                "loss.style.conditional",
                "conditionalStyle",
                "conditional styles ignored (IR carries no conditional styling)",
            );
        }
        let mut raw: Vec<(String, Option<String>, StyleAttr)> = Vec::new();
        for s in styles {
            let name = attr(s, "name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            if raw.iter().any(|(n, _, _)| n == &name) {
                // Duplicate declaration: the deterministic resolution is the
                // first declaration (typed warning, not a coverage row).
                self.ledger.diagnostic(
                    "style.duplicate",
                    name.clone(),
                    format!("style '{name}' is declared more than once; using the first"),
                );
                continue;
            }
            let parent = attr(s, "parent")
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(str::to_string);
            raw.push((name, parent, self.style_attrs(s)));
        }
        let mut resolved_styles: Vec<(String, StyleAttr)> = Vec::new();
        for (name, _, _) in &raw {
            let mut visited = vec![name.clone()];
            match self.resolve_chain(name, &raw, &mut visited) {
                Ok(resolved) => resolved_styles.push((name.clone(), resolved)),
                Err(error) => self.errors.push(error),
            }
        }
        for (name, resolved) in resolved_styles {
            self.styles.insert(name, resolved);
        }
    }

    fn resolve_chain(
        &mut self,
        name: &str,
        raw: &[(String, Option<String>, StyleAttr)],
        visited: &mut Vec<String>,
    ) -> Result<StyleAttr, ImportError> {
        let Some((_, parent, own)) = raw.iter().find(|(n, _, _)| n == name) else {
            return Ok(StyleAttr::default());
        };
        let Some(parent) = parent else {
            return Ok(own.clone());
        };
        if visited.contains(parent) {
            return Err(ImportError::new(
                "style.cycle",
                name,
                format!("style '{name}': parent chain '{parent}' is cyclic"),
            ));
        }
        if !raw.iter().any(|(n, _, _)| n == parent) {
            return Err(ImportError::new(
                "style.parent-unknown",
                name,
                format!("style '{name}': parent '{parent}' is not declared"),
            ));
        }
        visited.push(parent.clone());
        let parent_attrs = self.resolve_chain(parent, raw, visited)?;
        Ok(merge_style(parent_attrs, own.clone()))
    }

    fn style_attrs(&mut self, el: X<'_, '_>) -> StyleAttr {
        let mut a = StyleAttr::default();
        if let Some(v) = attr_non_empty(el, "fontName") {
            a.font_name = Some(v.to_string());
        }
        if let Some(size) = attr(el, "fontSize")
            .or_else(|| attr(el, "size"))
            .and_then(parse_num)
        {
            a.size = Some(size);
        }
        a.bold = bool_attr(attr(el, "isBold"));
        a.italic = bool_attr(attr(el, "isItalic"));
        a.underline = bool_attr(attr(el, "isUnderline"));
        a.strike = bool_attr(attr(el, "isStrikeThrough"));
        a.align = align_from(attr(el, "hTextAlign"));
        if let Some(v) = attr_non_empty(el, "forecolor") {
            a.color = Some(v.to_string());
        }
        if let Some(v) = attr_non_empty(el, "backcolor") {
            a.background = Some(v.to_string());
        }
        a
    }

    // style reference → textElement/font overrides → reportElement colors
    // → `<box>` padding/pen → the closed NodeStyle struct (WP6).
    fn style_hints(&mut self, el: X<'_, '_>) -> Option<rpt_core::NodeStyle> {
        let mut a = StyleAttr::default();
        if let Some(name) = attr_non_empty(el, "style") {
            match self.styles.get(name) {
                Some(resolved) => a = resolved.clone(),
                None => {
                    if !self.style_missing_noted.iter().any(|n| n == name) {
                        self.style_missing_noted.push(name.to_string());
                        if self.external_styles {
                            // A `<template>` may declare the style: a typed
                            // warning names the unresolved reference.
                            self.ledger.diagnostic(
                                "style.external",
                                name,
                                format!(
                                    "style '{name}' is not declared in the file; the template reference may supply it"
                                ),
                            );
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
        }
        if let Some(te) = child(el, "textElement") {
            if let Some(m) = attr_non_empty(te, "markup")
                && !m.eq_ignore_ascii_case("none")
                && !self.markup_noted
            {
                self.markup_noted = true;
                self.ledger.open(
                    "loss.kind.rich-text",
                    "markup",
                    "markup text (rich text) treated as plain text",
                );
            }
            if let Some(align) = align_from(attr(te, "textAlignment")) {
                a.align = Some(align);
            }
            if let Some(v) = attr_non_empty(te, "verticalAlignment") {
                a.v_align = match v.trim().to_ascii_lowercase().as_str() {
                    "top" => Some(rpt_core::VAlign::Top),
                    "middle" => Some(rpt_core::VAlign::Middle),
                    "bottom" => Some(rpt_core::VAlign::Bottom),
                    other => {
                        self.note_style_map(
                            "verticalAlignment",
                            format!("alignment {other:?} has no style token"),
                        );
                        None
                    }
                };
            }
            if let Some(f) = child(te, "font") {
                if !self.pdf_fonts_noted
                    && (attr(f, "pdfFontName").is_some()
                        || attr(f, "pdfEncoding").is_some()
                        || attr(f, "isPdfEmbedded").is_some_and(|v| v.eq_ignore_ascii_case("true")))
                {
                    self.pdf_fonts_noted = true;
                    // Embedding stays out of core (D011); the print path is the browser.
                    self.ledger.out_of_scope(
                        "loss.font.pdf",
                        "font",
                        out_of_scope::FONT_LICENSE,
                        "PDF font attributes (pdfFontName/pdfEncoding/isPdfEmbedded) dropped",
                    );
                }
                if let Some(v) = attr_non_empty(f, "fontName") {
                    a.font_name = Some(v.to_string());
                }
                if let Some(size) = attr(f, "size")
                    .or_else(|| attr(f, "fontSize"))
                    .and_then(parse_num)
                {
                    a.size = Some(size);
                }
                if let Some(b) = bool_attr(attr(f, "isBold")) {
                    a.bold = Some(b);
                }
                if let Some(b) = bool_attr(attr(f, "isItalic")) {
                    a.italic = Some(b);
                }
                if let Some(b) = bool_attr(attr(f, "isUnderline")) {
                    a.underline = Some(b);
                }
                if let Some(b) = bool_attr(attr(f, "isStrikeThrough")) {
                    a.strike = Some(b);
                }
            }
        }
        let mut box_el = None;
        if let Some(re) = child(el, "reportElement") {
            if let Some(v) = attr_non_empty(re, "forecolor") {
                a.color = Some(v.to_string());
            }
            if let Some(v) = attr_non_empty(re, "backcolor") {
                a.background = Some(v.to_string());
            }
            box_el = child(re, "box");
        }
        let mut style = a.into_node_style();
        // `<box>`: padding + per-side border pen (WP6 struct fields the
        // map era dropped silently).
        if let Some(box_el) = box_el {
            {
                let pad_num = |name: &str| -> Option<f64> {
                    child(box_el, name).and_then(|p| parse_num(text(p)))
                };
                style.padding = Some(rpt_core::StylePadding {
                    top: pad_num("topPadding"),
                    right: pad_num("rightPadding"),
                    bottom: pad_num("bottomPadding"),
                    left: pad_num("leftPadding"),
                });
                let pen_of = |name: &str| -> Option<rpt_core::BorderSide> {
                    child(box_el, name)
                        .and_then(|side| child(side, "pen"))
                        .map(|pen| rpt_core::BorderSide {
                            width: attr(pen, "lineWidth").and_then(parse_num),
                            style: attr(pen, "lineStyle").map(|s| {
                                match s.trim().to_ascii_lowercase().as_str() {
                                    "dashed" => rpt_core::BorderLineStyle::Dashed,
                                    "dotted" => rpt_core::BorderLineStyle::Dotted,
                                    "double" => rpt_core::BorderLineStyle::Double,
                                    _ => rpt_core::BorderLineStyle::Solid,
                                }
                            }),
                            color: attr_non_empty(pen, "lineColor").map(str::to_string),
                        })
                };
                style.border_top = pen_of("topPen");
                style.border_right = pen_of("rightPen");
                style.border_bottom = pen_of("bottomPen");
                style.border_left = pen_of("leftPen");
            }
        }
        // Unmapped style attributes: loud `Open` rows (WP6 rule). Rotation
        // and paragraph spacing have no tokens in the struct.
        if attr_non_empty(el, "rotation").is_some() {
            self.note_style_map("rotation", "rotated text has no style token".to_string());
        }
        style.into_option()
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

    /// A `<imageExpression>` carrying a `data:image/…;base64,…` URI decodes
    /// into `assets[]`. Classpath/URL expressions return `None`: the file
    /// does not carry the bytes, so the node stays a placement without data
    /// (empty box — no row, docs/FORMAT.md §Images).
    fn image_data_asset(&mut self, el: X<'_, '_>) -> Option<String> {
        let expr = child(el, "imageExpression").map(|e| text(e).trim().to_string())?;
        let rest = expr.strip_prefix("data:image/")?;
        let (media_tail, payload) = rest.split_once(',')?;
        let (media_subtype, encoding) = media_tail.split_once(';').unwrap_or((media_tail, ""));
        if !encoding.eq_ignore_ascii_case("base64") {
            return None;
        }
        let bytes = rpt_core::b64::decode(payload)?;
        Some(self.asset_for(&bytes, &format!("image/{media_subtype}")))
    }

    /// The `pattern` attribute of a textField (WP6 Formato): a recognized
    /// Java token translates to a closed `FieldFormat`; anything else keeps
    /// the `Open` row and the raw value renders.
    fn text_field_format(&mut self, el: X<'_, '_>) -> Option<rpt_core::FieldFormat> {
        let Some(pattern) = attr(el, "pattern").map(str::trim).filter(|p| !p.is_empty()) else {
            if child(el, "patternExpression").is_some() {
                self.ledger
                    .open(
                        "loss.format.patterns",
                        "patternExpression".to_string(),
                        "dynamic pattern expressions have no stored token; the raw value renders",
                    )
                    .with_payload(
                        child(el, "patternExpression")
                            .map(|c| text(c).trim().to_string())
                            .unwrap_or_default(),
                    );
            }
            return None;
        };
        match crate::pattern::translate(pattern) {
            Some(format) => Some(format),
            None => {
                self.ledger
                    .open(
                        "loss.format.patterns",
                        pattern.to_string(),
                        format!(
                            "pattern {pattern:?} is outside the closed token grammar; the raw value renders"
                        ),
                    )
                    .with_payload(pattern.to_string());
                None
            }
        }
    }

    // The positioned frame of one band element: its `<reportElement>` box in
    // px@72, relative to the parent band/frame content box. Absent attributes
    // are 0 — the frame is still written (the positioned invariant).
    fn element_frame(&self, el: X<'_, '_>) -> rpt_core::Frame {
        let Some(re) = child(el, "reportElement") else {
            return frame_um(0, 0, 0, 0);
        };
        let num = |name: &str| attr(re, name).and_then(parse_num).unwrap_or(0.0);
        frame_um(
            px72_um(num("x")),
            px72_um(num("y")),
            px72_um(num("width")),
            px72_um(num("height")),
        )
    }

    // Band box: width = page content box, height = the `<band>` height (px@72).
    fn band_frame(&self, band: X<'_, '_>) -> Option<i64> {
        attr(band, "height").and_then(parse_num).map(px72_um)
    }

    fn band_elements(
        &mut self,
        band: X<'_, '_>,
        running: bool,
        refs: &mut Vec<String>,
    ) -> Vec<Node> {
        let mut out = Vec::new();
        for el in band.children().filter(|c| c.is_element()) {
            // Element properties are not report objects: frames and bands carry
            // their geometry, text style, expressions and sort/filter settings
            // as child elements.
            if matches!(
                el.tag_name().name(),
                "reportElement"
                    | "box"
                    | "textElement"
                    | "graphicElement"
                    | "anchorName"
                    | "property"
                    | "printWhenExpression"
                    | "font"
                    | "paragraph"
                    | "textRun"
                    | "style"
                    | "conditionalStyle"
                    | "pattern"
                    | "patternExpression"
                    | "sortField"
                    | "filterExpression"
                    | "variableExpression"
                    | "initialValueExpression"
                    | "defaultValueExpression"
                    | "connectionExpression"
                    | "dataSourceExpression"
                    | "subreportExpression"
                    | "returnValue"
                    | "subreportParameter"
                    | "datasetRun"
                    | "datasetParameter"
                    | "text"
                    | "textFieldExpression"
                    | "imageExpression"
                    | "expression"
            ) {
                continue;
            }
            out.extend(self.band_element(el, running, refs));
        }
        out
    }

    fn band_element(&mut self, el: X<'_, '_>, running: bool, refs: &mut Vec<String>) -> Vec<Node> {
        let key = element_key(el).unwrap_or("");
        // `printWhenExpression` is show-when-true (Java expression): the WP7
        // visibility guard is hide-when-truthy, so the lowered script negates
        // — `!(…)` on a single expression (docs/FORMAT.md §Visibility). A
        // failed lowering keeps the `loss.cond.suppress` row and the
        // unresolved marker (`expr: null` — the object stays hidden, never
        // always-visible).
        let guard: Option<Option<String>> =
            child(el, "reportElement").and_then(|re| child(re, "printWhenExpression")).map(
                |pe| {
                    let raw = text(pe).trim();
                    let source_ref = object_ref(el, key);
                    match self.visibility_script(raw, refs) {
                        Ok(script) => Some(format!("!({script})")),
                        Err(failure) => {
                            match &failure {
                                crate::expr::LowerError::OutOfScope { reason, detail } => {
                                    self.ledger.out_of_scope(
                                        "loss.kind.foreign",
                                        source_ref.clone(),
                                        reason,
                                        format!("print-when expression '{raw}' of object {source_ref}: {detail}"),
                                    );
                                }
                                crate::expr::LowerError::Open(message) => {
                                    self.ledger
                                        .open(
                                            "loss.cond.suppress",
                                            source_ref.clone(),
                                            format!(
                                                "conditional print expression on object {source_ref} does not lower to Rhai ({message}); the object stays hidden"
                                            ),
                                        )
                                        .with_payload(raw.to_string());
                                }
                            }
                            None
                        }
                    }
                },
            );
        let mut out = match el.tag_name().name() {
            "staticText" => self.static_text(el, key),
            "textField" => self.text_field(el, key, refs),
            "frame" => {
                let nodes = self.band_elements(el, running, refs);
                if nodes.is_empty() {
                    Vec::new()
                } else {
                    let base = non_empty(key).unwrap_or("frame");
                    let frame = self.element_frame(el);
                    vec![framed_section(self.ids.alloc(base), nodes, frame)]
                }
            }
            "elementGroup" => {
                let mut out = Vec::new();
                for inner in el.children().filter(|c| c.is_element()) {
                    out.extend(self.band_element(inner, running, refs));
                }
                out
            }
            "subreport" => self.subreport(el, key),
            "image" => {
                // D014 / WP9 (docs/FORMAT.md §Images): the image placement
                // lowers to an image node. Jasper sources reference images by
                // classpath/URL expression — bytes the file does not carry —
                // so the node is a placement without data (the empty
                // box; the runtime warns). A data-URI expression carries real
                // bytes and lowers into `assets[]`.
                let base = non_empty(key).unwrap_or("image");
                let frame = self.element_frame(el);
                let hints = self.style_hints(el);
                let source = self.image_data_asset(el);
                let id = self.ids.alloc(base);
                let mut node = v2build::image(id, source, frame);
                node.style_hints = hints;
                vec![node]
            }
            "line" | "rectangle" | "ellipse" => {
                self.ledger.open(
                    "loss.geometry.shapes",
                    object_ref(el, key),
                    format!("object {} dropped", object_label(el, key)),
                );
                Vec::new()
            }
            "break" => {
                self.ledger.open(
                    "loss.geometry.page-breaks",
                    "break",
                    "page break dropped (the paginator owns page breaks)",
                );
                Vec::new()
            }
            "barChart" | "lineChart" | "pieChart" => self.chart_element(el, key),
            "crosstab" | "chart" | "componentElement" => {
                // WP10 splits the call-site per construct family: a Jasper
                // `<crosstab>` (row/column groups with buckets, headers,
                // measures) is a pivot tree outside the closed 1×1×1 shape —
                // its own row, never a chart loss.
                let catalog = if el.tag_name().name() == "crosstab" {
                    "loss.kind.crosstab"
                } else {
                    "loss.kind.chart"
                };
                self.ledger.open(
                    catalog,
                    object_ref(el, key),
                    format!("object {} dropped", object_label(el, key)),
                );
                Vec::new()
            }
            other => {
                self.errors.push(ImportError::new(
                    "decode.construct-unknown",
                    non_empty(key).unwrap_or(other).to_string(),
                    format!(
                        "object '{}' (unsupported element '{other}') dropped",
                        non_empty(key).unwrap_or(other)
                    ),
                ));
                Vec::new()
            }
        };
        // One guard per node the element emitted (an elementGroup flattens to
        // several nodes; they hide together — WP7, docs/FORMAT.md §Visibility).
        if let Some(guard) = guard {
            let guard = guard.map(|source| rpt_core::Expr {
                lang: "rhai".to_string(),
                source,
            });
            for node in &mut out {
                node.hide_when = Some(guard.clone());
            }
        }
        out
    }

    /// The lowered Rhai of one `printWhenExpression` (D014 / WP7): the whole
    /// Java expression lowers on the engine (single expression — the negation
    /// `!(…)` stays valid) and compiles at import. Aggregates inside register
    /// their `totals[]` entry, rolled back on failure.
    fn visibility_script(
        &mut self,
        raw: &str,
        refs: &mut Vec<String>,
    ) -> Result<String, crate::expr::LowerError> {
        if raw.is_empty() {
            return Err(crate::expr::LowerError::Open(
                "EMPTY-BODY print-when expression".to_string(),
            ));
        }
        let checkpoint = self.totals.clone();
        let (outcome, host_refs) = {
            let mut host = JrxmlExprHost {
                ctx: self,
                depth: 0,
                refs: Vec::new(),
            };
            let lowered = crate::expr::parser::lower_expression(raw, JAVA_DIALECT, &mut host);
            (
                lowered.map(|script| crate::expr::compiles(&script).then_some(script)),
                host.refs,
            )
        };
        match outcome {
            Ok(Some(script)) => {
                refs.extend(host_refs);
                Ok(script)
            }
            Ok(None) => {
                self.totals = checkpoint;
                Err(crate::expr::LowerError::Open(
                    "the lowered script does not compile on the Rhai engine".to_string(),
                ))
            }
            Err(failure) => {
                self.totals = checkpoint;
                Err(failure)
            }
        }
    }

    fn static_text(&mut self, el: X<'_, '_>, key: &str) -> Vec<Node> {
        let Some(t) = child(el, "text") else {
            return Vec::new();
        };
        let content = text(t).trim().to_string();
        if content.is_empty() {
            return Vec::new();
        }
        let hints = self.style_hints(el);
        let id = self.ids.alloc(non_empty(key).unwrap_or("text"));
        let mut node = v2build::text(id, content, self.element_frame(el));
        node.style_hints = hints;
        vec![node]
    }

    fn text_field(&mut self, el: X<'_, '_>, key: &str, refs: &mut Vec<String>) -> Vec<Node> {
        let owner = non_empty(key).unwrap_or("textField").to_string();
        let Some(expr_el) = child(el, "textFieldExpression") else {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                owner.clone(),
                format!("object '{owner}' has no expression; dropped"),
            ));
            return Vec::new();
        };
        let display_format = self.text_field_format(el);
        let class = attr(expr_el, "class");
        let raw = text(expr_el);
        let frame = self.element_frame(el);
        match self.map_expression(raw, &owner, class, refs) {
            Expr::Literal(content) => {
                if content.trim().is_empty() {
                    return Vec::new();
                }
                let hints = self.style_hints(el);
                let id = self.ids.alloc(non_empty(key).unwrap_or("text"));
                let mut node = v2build::text(id, content, frame);
                node.style_hints = hints;
                vec![node]
            }
            Expr::Field(path) => {
                refs.push(path.clone());
                let hints = self.style_hints(el);
                vec![self.bound_node(
                    non_empty(key).unwrap_or("field"),
                    &path,
                    hints,
                    display_format,
                    frame,
                )]
            }
            Expr::Script(script) => {
                let hints = self.style_hints(el);
                vec![self.script_node(non_empty(key).unwrap_or("field"), &script, hints, frame)]
            }
            Expr::Total(total_id) => {
                let hints = self.style_hints(el);
                let id = self.ids.alloc(non_empty(key).unwrap_or("field"));
                // The display shows the total of a field: its format applies.
                let field_path = self.totals.field_path_of(&total_id).map(str::to_string);
                if let Some(field_path) = field_path {
                    self.attach_format(&field_path, display_format);
                }
                let mut node = self.display_node(id, hints, frame);
                node.total_id = Some(total_id);
                vec![node]
            }
            Expr::PageToken(template) => {
                let hints = self.style_hints(el);
                let mut node = v2build::text(
                    self.ids.alloc(non_empty(key).unwrap_or("text")),
                    template,
                    frame,
                );
                node.style_hints = hints;
                vec![node]
            }
            Expr::Dropped => Vec::new(),
        }
    }

    /// A script binding: a ield node whose data source is the lowered
    /// expression (no ieldPath next to the script — docs/FORMAT.md).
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

    fn subreport(&mut self, el: X<'_, '_>, key: &str) -> Vec<Node> {
        let raw = child(el, "subreportExpression")
            .map(text)
            .unwrap_or("")
            .trim()
            .to_string();
        let target = java_string_literal(&raw)
            .or_else(|| non_empty(key).map(str::to_string))
            .unwrap_or_else(|| "subreport".to_string());
        self.ledger.open(
            "loss.kind.subreport",
            target.clone(),
            format!("subreport '{target}' is external (.jasper file); rendered as a placeholder"),
        );
        let id = self.ids.alloc(non_empty(key).unwrap_or("subreport"));
        vec![v2build::text(
            id,
            format!("[subreport: {target}]"),
            self.element_frame(el),
        )]
    }

    /// One Jasper chart element → a chart leaf (D014 / WP10, docs/FORMAT.md
    /// §Chart). The closed shape: `<barChart>`/`<lineChart>` with a
    /// `<categoryDataset>` whose `<categorySeries>` items read one plain
    /// `$F{Category}` key and one plain `$F{Value}` value per series, or
    /// `<pieChart>` with a `<valueDataset>` (`$F{Key}` slices, `$F{Value}`
    /// values). The aggregation is Sum: the Jasper category dataset
    /// accumulates its values per row (`addValue` semantics), so a category's
    /// point is the sum of its rows. Everything else (3-D variants, dynamic
    /// `$F{…}` series keys, compound/value expressions, the other chart kinds
    /// and `<componentElement>` components) keeps its `Open` row with
    /// the payload.
    fn chart_element(&mut self, el: X<'_, '_>, key: &str) -> Vec<Node> {
        let owner = object_ref(el, key);
        let kind = match el.tag_name().name() {
            "barChart" => ChartKind::Bar,
            "lineChart" => ChartKind::Line,
            _ => ChartKind::Pie,
        };
        let frame = self.element_frame(el);
        let dataset = if kind == ChartKind::Pie {
            child(el, "valueDataset")
        } else {
            child(el, "categoryDataset")
        };
        let Some(dataset) = dataset else {
            if !el.children().any(|c| c.is_element()) {
                // An element with no content at all: the explicit empty chart
                // (D018 / CE6) keeps the placement and names the source gap
                // as a typed diagnostic.
                self.ledger.diagnostic(
                    "decode.chart-empty",
                    owner.clone(),
                    format!(
                        "chart '{owner}' carries no dataset or content; lowered as an explicit empty chart"
                    ),
                );
                let id = self.ids.alloc(&owner);
                let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame);
                node.chart = Some(v2build::chart_empty());
                return vec![node];
            }
            return chart_open(
                &mut self.ledger,
                &owner,
                format!(
                    "chart '{owner}' carries no dataset element; nothing renders without inventing one"
                ),
                String::new(),
            );
        };
        // The series: one value field per `<categorySeries>` (bar/line) or
        // the pie's key/value pair. A dynamic series key (`$F{…}`) would
        // multiply series at fill time — outside the closed shape.
        let category: Option<&str>;
        if kind == ChartKind::Pie {
            category = child(dataset, "keyExpression").map(text);
            let value = child(dataset, "valueExpression").map(text);
            let Some((cat_raw, value_raw)) = category.zip(value) else {
                return chart_open(
                    &mut self.ledger,
                    &owner,
                    format!(
                        "chart '{owner}' pie dataset does not read one plain key/value pair; the closed shape aggregates one field"
                    ),
                    String::new(),
                );
            };
            let (Some(category_path), Some(value_path)) =
                (jrxml_field_key(cat_raw), jrxml_field_key(value_raw))
            else {
                return chart_open(
                    &mut self.ledger,
                    &owner,
                    format!(
                        "chart '{owner}' pie key/value is not a plain field reference; the closed shape aggregates a field value"
                    ),
                    format!("{} | {}", cat_raw.trim(), value_raw.trim()),
                );
            };
            self.ensure_field(&category_path, None);
            self.ensure_field(&value_path, None);
            let id = self.ids.alloc(&owner);
            let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame);
            node.chart = Some(v2build::chart(
                kind,
                category_path,
                vec![ChartSeries {
                    path: value_path,
                    agg: rpt_core::TotalKind::Sum,
                }],
            ));
            return vec![node];
        }
        match jrxml_category_series(self, &owner, kind, dataset, frame) {
            Ok(nodes) => nodes,
            Err((reason, payload)) => chart_open(&mut self.ledger, &owner, reason, payload),
        }
    }

    fn map_expression(
        &mut self,
        raw: &str,
        owner: &str,
        class_hint: Option<&str>,
        refs: &mut Vec<String>,
    ) -> Expr {
        let expr = raw.trim();
        if expr.is_empty() {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                owner,
                format!("empty expression on object '{owner}'"),
            ));
            return Expr::Dropped;
        }
        if let Some(literal) = java_string_literal(expr) {
            return Expr::Literal(literal);
        }
        if let Some(name) = plain_ref(expr, "$F{") {
            return Expr::Field(self.bind_field(name, class_hint));
        }
        if let Some(name) = plain_ref(expr, "$P{") {
            return Expr::Field(self.ensure_param(name));
        }
        if let Some(name) = plain_ref(expr, "$P!{") {
            // String-injection parameters feed the query, not the layout (D010).
            self.ledger.out_of_scope(
                "loss.data.connections",
                format!("$P!{{{name}}}"),
                out_of_scope::HOST_DATA,
                format!("string-injection parameter '$P!{{{name}}}' dropped by object '{owner}'"),
            );
            return Expr::Dropped;
        }
        if let Some(name) = plain_ref(expr, "$V{") {
            return self.map_variable_usage(name, owner);
        }
        let found = scan_refs(expr);
        if !found.injects.is_empty() {
            // $P!{} string-injection stays with the host (D010).
            self.ledger.out_of_scope(
                "loss.data.connections",
                format!("$P!{{{}}}", found.injects.join(",")),
                out_of_scope::HOST_DATA,
                format!("string-injection parameter dropped by object '{owner}'"),
            );
            return Expr::Dropped;
        }
        // D014 / WP5: compounds lower to whole Rhai (Java dialect) and compile
        // on the engine without evaluating; failures keep the compound row.
        let (outcome, host_refs) = {
            let mut host = JrxmlExprHost {
                ctx: self,
                depth: 0,
                refs: Vec::new(),
            };
            let lowered = crate::expr::parser::lower_expression(expr, JAVA_DIALECT, &mut host);
            (
                lowered.map(|script| crate::expr::compiles(&script).then_some(script)),
                host.refs,
            )
        };
        match outcome {
            Ok(Some(script)) => {
                refs.extend(host_refs);
                Expr::Script(script)
            }
            Ok(None) => {
                self.ledger
                    .open(
                        "loss.formula.compound",
                        owner,
                        format!(
                            "expression '{raw}' dropped by object '{owner}' (the lowered script does not compile on the Rhai engine)"
                        ),
                    )
                    .with_payload(raw.to_string());
                Expr::Dropped
            }
            Err(failure) => {
                self.expr_failure(owner, raw, &failure.reason_message());
                Expr::Dropped
            }
        }
    }

    /// The ledger row of a jrxml lowering failure (ring-3 OutOfScope, or the
    /// compound family Open row).
    fn expr_failure(&mut self, owner: &str, raw: &str, message: &str) {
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
        self.ledger
            .open(
                "loss.formula.compound",
                owner.to_string(),
                format!("expression '{raw}' dropped by object '{owner}' ({message})"),
            )
            .with_payload(raw.to_string());
    }

    fn map_variable_usage(&mut self, name: &str, owner: &str) -> Expr {
        if name == "PAGE_NUMBER" {
            return Expr::PageToken("{page}");
        }
        if name == "REPORT_COUNT" || name == "PAGE_COUNT" {
            // Built-in record counters are exact row counts (Jasper counts the
            // records of the main dataset): a report-scope count of the detail
            // rows, per page for PAGE_COUNT. `rowNumber`-style counters with a
            // column dimension (COLUMN_*) keep their print-state rows.
            let scope = if name == "REPORT_COUNT" {
                TotalScope::Report
            } else {
                TotalScope::Page
            };
            let shape = format!("count||{}|", scope.as_str());
            let id = self
                .totals
                .ensure(&shape, None, TotalKind::Count, "", scope, None);
            return Expr::Total(id);
        }
        if matches!(name, "COLUMN_NUMBER" | "COLUMN_COUNT") {
            self.ledger
                .open(
                    "loss.formula.print-state",
                    owner,
                    format!(
                        "'$V{{{name}}}' dropped by object '{owner}' (built-in counter; IR has no counters)"
                    ),
                )
                .with_payload(format!("$V{{{name}}}"));
            return Expr::Dropped;
        }
        let Some(var) = self.variables.get(name).cloned() else {
            self.errors.push(ImportError::new(
                "decode.reference-unknown",
                owner,
                format!("'$V{{{name}}}' used by object '{owner}' is not declared"),
            ));
            return Expr::Dropped;
        };
        // D018 / CE3: a non-aggregate variable is first-class — the usage is
        // the engine call by id, whatever its expression shape.
        let kind = variable_kind(&var.calculation);
        if kind.is_none() {
            let id = crate::totals::sanitize_total_id(name);
            return Expr::Script(format!("variable(\"{id}\")"));
        }
        let Some(field) = plain_ref(var.expr.trim(), "$F{") else {
            // An aggregate over a compound expression has no total shape; the
            // import fails loudly rather than dropping the variable.
            self.errors.push(ImportError::new(
                "import.unsupported-construct",
                format!("variable {name}"),
                format!(
                    "variable '{name}' aggregates a non-field expression ({}); the import cannot lower it",
                    var.expr
                ),
            ));
            return Expr::Dropped;
        };
        let path = self.ensure_field(field, None);
        // Aggregates with a resolvable scope lower into totals[] (WP4); the
        // scope rides on the declaration's resetType. Group/column resets need
        // the repeat groups (WP8) and stay Open. calculation="Nothing" over a
        // plain field is an exact alias: the binding needs no note.
        let kind = variable_kind(&var.calculation);
        let scope = variable_scope(&var.reset_type);
        match (kind, scope) {
            (Some(kind), Some(scope)) => {
                let shape = format!("{}|{}|{}|", kind.as_str(), path, scope.as_str());
                let id = self
                    .totals
                    .ensure(&shape, Some(name), kind, &path, scope, None);
                Expr::Total(id)
            }
            (Some(_kind), None) => {
                self.ledger
                    .open(
                        "loss.total.summary",
                        owner,
                        format!(
                            "variable '{name}' (calculation {}, resetType {}) needs the repeat groups; evaluate it in the data pipeline",
                            var.calculation, var.reset_type
                        ),
                    )
                    .with_payload(format!("$V{{{name}}}"));
                Expr::Dropped
            }
            (None, _) => {
                let calc = if var.calculation.is_empty()
                    || var.calculation.eq_ignore_ascii_case("Nothing")
                {
                    String::new()
                } else {
                    format!(" (calculation {})", var.calculation)
                };
                if !calc.is_empty() {
                    self.ledger
                        .open(
                            "loss.total.summary",
                            owner,
                            format!(
                                "variable '{name}'{calc} aggregates outside the total kind list; evaluate it in the data pipeline"
                            ),
                        )
                        .with_payload(format!("$V{{{name}}}"));
                    return Expr::Dropped;
                }
                Expr::Field(path)
            }
        }
    }

    /// JasperReports field names are case-sensitive (Java expressions; the
    /// compiler validates `$F{...}` against the dataset's name-keyed field map
    /// and reports "Field not found" on a case mismatch). Resolution is
    /// therefore exact: exact declared spellings stay verbatim and a
    /// case-mismatched reference remains a usage-declared field, never
    /// canonicalized onto a declared column.
    fn ensure_field(&mut self, name: &str, class_hint: Option<&str>) -> String {
        let path = name.trim().to_string();
        if !self.catalog.contains(&path) {
            // A report-scope reference to an undeclared field: the usage
            // declares it (CE2); the class hint types it, else the declared
            // source column does, else the string degradation.
            let kind = class_hint
                .map(jasper_class)
                .map(|(kind, _)| kind)
                .or_else(|| {
                    self.sources
                        .unique_kind(&path)
                        .map(|kind| v2build::legacy_field_type(&kind))
                })
                .unwrap_or(FieldType::String);
            self.catalog.add(path.clone(), kind, None, None);
        }
        path
    }

    /// Bind a data column: inside a repeat the path carries the loop alias
    /// (`{alias}.{column}`), the FORMAT convention the runtime and the
    /// sample-data generator resolve row-relative. The declared column keeps
    /// its kind and model path (CE2): the field carries `sourceId` and
    /// `modelPath`, and a column the source uses without declaring joins the
    /// source model (the class hint, else string).
    ///
    /// JasperReports field names are case-sensitive: resolution is exact, so
    /// an exact declared column keeps its spelling/model path and a
    /// case-mismatched reference joins the source as a usage-declared column
    /// under its authored spelling instead of being mapped to a declared one.
    fn bind_field(&mut self, name: &str, class_hint: Option<&str>) -> String {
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
                            let kind = class_hint
                                .map(jasper_class)
                                .map(|(kind, _)| kind)
                                .unwrap_or(FieldType::String);
                            if let Some(index) = self.sources.index_of(&source_id) {
                                self.sources
                                    .add_column(index, &column, v2build::field_type(kind));
                            }
                            v2build::field_type(kind)
                        }
                    };
                    let alias = self.field_prefix.clone().unwrap_or_default();
                    self.catalog
                        .push_field(source::projected_field(&alias, &source_id, &column, kind));
                }
                None => {
                    let kind = class_hint
                        .map(jasper_class)
                        .map(|(kind, _)| kind)
                        .or_else(|| {
                            self.sources
                                .unique_kind(&column)
                                .map(|kind| v2build::legacy_field_type(&kind))
                        })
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

    /// The collection the detail repeat binds (CE2): the declared main-dataset
    /// source id, canonicalized through the exact declared-source lookup. The
    /// collection is never a placeholder.
    fn detail_collection_quiet(&self) -> String {
        let collection = self
            .collection
            .clone()
            .unwrap_or_else(|| "report".to_string());
        match self.sources.index_of(&collection) {
            Some(index) => self.sources.id(index).to_string(),
            None => collection,
        }
    }

    /// The loop alias of the detail collection: the declared source alias
    /// (canonical declared spelling, exact lookup), falling back to the
    /// sanitized collection id.
    fn detail_alias_quiet(&self) -> String {
        let collection = self.detail_collection_quiet();
        match self.sources.index_of(&collection) {
            Some(index) => self.sources.alias(index).to_string(),
            None => sanitize_alias(&collection),
        }
    }

    fn detail_collection(&mut self) -> String {
        self.detail_collection_quiet()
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

    // Page bands become role sections (`pageHeader`/`pageFooter`): the
    // paginator stamps them on every page at their frame position (header at
    // the top of the content box, footer at the bottom). Objects map per
    // element with their own frames; page-number tokens flip
    // `showPageNumbers`; decorative drawings are dropped, noted.
    fn page_band(&mut self, band: Option<X<'_, '_>>, which: Running, out: &mut Vec<Node>) {
        let Some(band) = band else {
            return;
        };
        if band.children().find(|c| c.is_element()).is_none() {
            return;
        }
        let mut refs = Vec::new();
        let nodes = self.band_elements(band, true, &mut refs);
        if nodes.is_empty() {
            return;
        }
        let height = band_height_um(self.band_frame(band), &nodes);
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
        columns: None,
        ids: IdAlloc::default(),
        styles: HashMap::new(),
        style_missing_noted: Vec::new(),
        style_map_noted: std::collections::HashSet::new(),
        variables: HashMap::new(),
        errors: Vec::new(),
        external_styles: false,
        conditional_styles_noted: false,
        markup_noted: false,
        pdf_fonts_noted: false,
        asset_index: HashMap::new(),
        collection: None,
        declared_fields: Vec::new(),
        field_prefix: None,
        field_source: None,
        filter: None,
    };

    ctx.collect_definitions(root);
    let page_setup = page_setup_attrs(root, &mut ctx.ledger)?;
    let (content_w_mm, content_h_mm) = content_box_mm(&page_setup);
    ctx.content_w_um = units::mm_to_um(content_w_mm);
    ctx.content_h_um = units::mm_to_um(content_h_mm);

    let mut out: Vec<Node> = Vec::new();

    if let Some(band) = child(root, "title").and_then(|t| child(t, "band")) {
        let mut refs = Vec::new();
        let nodes = ctx.band_elements(band, false, &mut refs);
        if !nodes.is_empty() {
            let height = band_height_um(ctx.band_frame(band), &nodes);
            out.push(
                band_section(ctx.ids.alloc("title"), nodes, height, ctx.content_w_um)
                    .with_role(Role::ReportHeader),
            );
        }
    }
    ctx.page_band(
        child(root, "pageHeader").and_then(|p| child(p, "band")),
        Running::Header,
        &mut out,
    );
    if let Some(band) = child(root, "columnHeader").and_then(|c| child(c, "band")) {
        let mut refs = Vec::new();
        let nodes = ctx.band_elements(band, false, &mut refs);
        if !nodes.is_empty() {
            // Column headers → static content: the flow mapping is final
            // (LOSS-MAP loss.band.static, closure flow) — no ledger entry.
            let height = band_height_um(ctx.band_frame(band), &nodes);
            out.push(band_section(
                ctx.ids.alloc("column-header"),
                nodes,
                height,
                ctx.content_w_um,
            ));
        }
    }

    let groups = children(root, "group");
    // WP8 (docs/FORMAT.md §Groups): `<group>` elements in declaration order =
    // nesting order (outermost first). A group lowers when its
    // `groupExpression` is one plain `$F{field}` reference — the key is
    // row-relative; anything else keeps its `Open` row with the payload. The
    // bands collect into the group (they print at the boundaries the
    // paginator emits) instead of static body sections.
    let mut group_keys: Vec<Option<String>> = Vec::new();
    for g in &groups {
        let label = attr_non_empty(*g, "name").unwrap_or("unnamed");
        let key = child(*g, "groupExpression")
            .map(text)
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .and_then(jrxml_field_key);
        group_keys.push(key.clone());
        // D018 / CE3: the group pagination flags are first-class (see
        // `build_group_defs`); no ledger row.
        if key.is_none() {
            match child(*g, "groupExpression").map(text).map(str::trim) {
                Some(expr) if !expr.is_empty() => {
                    ctx.ledger
                        .open(
                            "loss.group.key",
                            label,
                            format!(
                                "group '{label}' key expression does not lower to a field-value key"
                            ),
                        )
                        .with_payload(expr.to_string());
                }
                _ => {
                    ctx.ledger.open(
                        "loss.group.key",
                        label,
                        format!("group '{label}' has no groupExpression"),
                    );
                }
            }
        }
    }
    // Bands per group: (header, footer) node lists; both optional. Group
    // bands render inside the repeat with the boundary row active — their
    // `$F{}` references bind the same loop alias as the detail content.
    let detail_alias = ctx.detail_alias_quiet();
    let mut group_bands: Vec<(Option<Node>, Option<Node>)> =
        (0..groups.len()).map(|_| (None, None)).collect();
    for (index, g) in groups.iter().enumerate() {
        ctx.field_prefix = Some(detail_alias.clone());
        ctx.field_source = ctx.collection.clone();
        let header = take_group_band(&mut ctx, *g, "groupHeader", "header");
        let footer = take_group_band(&mut ctx, *g, "groupFooter", "footer");
        ctx.field_prefix = None;
        ctx.field_source = None;
        group_bands[index] = (header, footer);
    }

    let mut detail_children: Vec<Node> = Vec::new();
    let mut detail_refs: Vec<String> = Vec::new();
    let mut detail_height: Option<i64> = None;
    // The detail band's `$F{}` references bind the same loop alias: the repeat
    // built below carries `detail_alias_quiet()` — the value `detail_alias`
    // already holds — so the row scope resolves them.
    for d in children(root, "detail") {
        if let Some(band) = child(d, "band") {
            ctx.field_prefix = Some(detail_alias.clone());
            ctx.field_source = ctx.collection.clone();
            detail_children.extend(ctx.band_elements(band, false, &mut detail_refs));
            ctx.field_prefix = None;
            ctx.field_source = None;
            detail_height = ctx.band_frame(band);
        }
    }
    if !detail_children.is_empty() {
        if detail_refs.is_empty() {
            // Detail with no field refs → static content: the flow mapping is
            // final (LOSS-MAP loss.band.detail-static, closure flow) — no
            // ledger entry.
            let height = band_height_um(detail_height, &detail_children);
            let id = ctx.ids.alloc("detail");
            out.push(band_section(id, detail_children, height, ctx.content_w_um));
            // Groups (and their bands) without a detail repeat cannot attach.
            drop_unattached_groups(&mut ctx, &groups, &group_keys, &group_bands);
        } else {
            let collection = ctx.detail_collection();
            let alias = ctx.detail_alias_quiet();
            let id = ctx.ids.alloc("detail");
            let height = band_height_um(detail_height, &detail_children);
            let defs = build_group_defs(&mut ctx, &groups, &group_keys, &mut group_bands);
            let filter = ctx.filter.take();
            let node = v2build::node(id, NodeKind::Repeat)
                .with_children(detail_children)
                .with_frame(frame_um(0, 0, ctx.content_w_um, height))
                .with_repeat(v2build::repeat(collection, alias, defs, filter));
            out.push(node);
        }
    }
    // A lowered record selection without a detail repeat cannot attach: the
    // row stays (WP11 — never a silent drop).
    if ctx.filter.is_some() {
        ctx.ledger.open(
            "loss.filter.expression",
            "filterExpression",
            "filterExpression lowered but the report has no detail repeat; dropped",
        );
        ctx.filter = None;
    }
    if let Some(band) = child(root, "columnFooter").and_then(|c| child(c, "band")) {
        let mut refs = Vec::new();
        let nodes = ctx.band_elements(band, false, &mut refs);
        if !nodes.is_empty() {
            // Column footers → static content: the flow mapping is final
            // (LOSS-MAP loss.band.static, closure flow) — no ledger entry.
            let height = band_height_um(ctx.band_frame(band), &nodes);
            out.push(band_section(
                ctx.ids.alloc("column-footer"),
                nodes,
                height,
                ctx.content_w_um,
            ));
        }
    }
    if let Some(band) = child(root, "summary").and_then(|s| child(s, "band")) {
        let mut refs = Vec::new();
        let nodes = ctx.band_elements(band, false, &mut refs);
        if !nodes.is_empty() {
            let height = band_height_um(ctx.band_frame(band), &nodes);
            out.push(
                band_section(ctx.ids.alloc("summary"), nodes, height, ctx.content_w_um)
                    .with_role(Role::ReportFooter),
            );
        }
    }
    ctx.page_band(
        child(root, "pageFooter").and_then(|p| child(p, "band")),
        Running::Footer,
        &mut out,
    );
    if let Some(band) = child(root, "lastPageFooter").and_then(|p| child(p, "band")) {
        // The page footer mapped only when the regular one is absent: the role
        // section would otherwise be stamped twice.
        let footer_present = out.iter().any(|n| n.role == Some(Role::PageFooter));
        if !footer_present {
            ctx.page_band(Some(band), Running::Footer, &mut out);
            if out.iter().any(|n| n.role == Some(Role::PageFooter)) {
                ctx.ledger.open(
                    "loss.band.last-page",
                    "lastPageFooter",
                    "lastPageFooter mapped as the page footer (applies to every page)",
                );
            }
        } else {
            ctx.ledger.open(
                "loss.band.last-page",
                "lastPageFooter",
                "lastPageFooter dropped (pageFooter is already mapped; IR has no last-page-only footer)",
            );
        }
    }

    for (section, label) in [
        (
            "noData",
            "noData band dropped (IR has no empty-data branch)",
        ),
        (
            "background",
            "background band dropped (IR carries no page background)",
        ),
    ] {
        if let Some(band) = child(root, section).and_then(|c| child(c, "band"))
            && band.children().any(|c| c.is_element())
        {
            ctx.ledger
                .open("loss.band.nodata-background", section, label);
        }
    }

    let mut document = v2build::node(NodeId::new("root").expect("literal id"), NodeKind::Section)
        .with_frame(frame_um(0, 0, ctx.content_w_um, 0));
    if !out.is_empty() {
        document.children = Some(out);
    }

    // D018 / CE3: every non-aggregate variable is a first-class executable
    // definition (used or not); aggregate declarations already lowered into
    // `totals[]` at their usages.
    let declared: Vec<(String, VarInfo)> = {
        let mut entries: Vec<(String, VarInfo)> = ctx
            .variables
            .iter()
            .map(|(name, info)| (name.clone(), info.clone()))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    };
    let mut variables: Vec<rpt_core::v2::VariableDef> = Vec::new();
    for (name, var) in declared {
        if variable_kind(&var.calculation).is_some() {
            continue;
        }
        let id = crate::totals::sanitize_total_id(&name);
        let mut refs = Vec::new();
        let expr = ctx.map_expression(&var.expr, &format!("variable {name}"), None, &mut refs);
        let expr = match expr {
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
            Expr::Literal(text) => rpt_core::Expr {
                lang: "rhai".to_string(),
                source: serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".to_string()),
            },
            _ => {
                ctx.errors.push(ImportError::new(
                    "import.unsupported-construct",
                    format!("variable {name}"),
                    format!("variable '{name}' expression could not be lowered"),
                ));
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
    if !ctx.errors.is_empty() {
        let mut errors = std::mem::take(&mut ctx.errors);
        return Err(errors.remove(0));
    }

    // CE2 (D019): the declared main dataset projects into the IR after the
    // band walk — usage-added columns included.
    ctx.finish_sources();

    let meta = v2build::meta("jrxml", source_name.to_string(), None);

    let page_setup = PageSetup {
        running_header: None,
        running_footer: None,
        show_page_numbers: None,
        columns: ctx.columns,
        ..page_setup
    };

    let Ctx {
        ledger,
        catalog,
        totals,
        data_sources,
        ..
    } = ctx;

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

/// One group band (header/footer, WP8): the band content maps like a body
/// band but the node returns for the `repeats[].groups` registry instead of
/// the document body — it prints at the group boundaries the paginator emits.
/// `None` when the group carries no such band (or it maps empty).
fn take_group_band(ctx: &mut Ctx, group: X<'_, '_>, wrapper: &str, label: &str) -> Option<Node> {
    let band = child(group, wrapper).and_then(|w| child(w, "band"))?;
    let gname = attr_non_empty(group, "name")
        .unwrap_or("unnamed")
        .to_string();
    let mut refs = Vec::new();
    let nodes = ctx.band_elements(band, false, &mut refs);
    if nodes.is_empty() {
        return None;
    }
    let id = ctx.ids.alloc(&format!("group-{gname}-{label}"));
    let height = band_height_um(ctx.band_frame(band), &nodes);
    Some(band_section(id, nodes, height, ctx.content_w_um))
}

/// A Jasper `$F{field}` expression: the one key shape that lowers to a
/// row-relative field path (`$F{X}` → `X`). Anything else — compound
/// expressions, `$V{…}`, calculations — stays `Open` with its payload.
fn jrxml_field_key(expr: &str) -> Option<String> {
    let rest = expr.trim().strip_prefix("$F{")?;
    let close = rest.find('}')?;
    let name = rest[..close].trim();
    let tail = rest[close + 1..].trim();
    if name.is_empty() || !tail.is_empty() {
        return None;
    }
    Some(name.to_string())
}

/// Groups (and their bands) without a detail repeat cannot attach: every
/// lowered group keeps an row and the bands drop with it (they have no
/// boundary to print at).
fn drop_unattached_groups(
    ctx: &mut Ctx,
    groups: &[X<'_, '_>],
    group_keys: &[Option<String>],
    group_bands: &[(Option<Node>, Option<Node>)],
) {
    for (index, g) in groups.iter().enumerate() {
        let label = attr_non_empty(*g, "name").unwrap_or("unnamed");
        if group_keys[index].is_some()
            || group_bands[index].0.is_some()
            || group_bands[index].1.is_some()
        {
            ctx.ledger.open(
                "loss.group.key",
                label.to_string(),
                format!("group '{label}' lowered but the report has no detail repeat; dropped"),
            );
        }
    }
}

/// The IR groups (WP8): one `GroupDef` per lowerable `<group>` (key + bands);
/// unlowerable keys keep their `Open` rows and are skipped here.
fn build_group_defs(
    _ctx: &mut Ctx,
    groups: &[X<'_, '_>],
    group_keys: &[Option<String>],
    group_bands: &mut [(Option<Node>, Option<Node>)],
) -> Vec<GroupDef> {
    let mut out = Vec::new();
    for (index, key_path) in group_keys.iter().enumerate() {
        let Some(key_path) = key_path else {
            continue;
        };
        let header = group_bands[index].0.take();
        let footer = group_bands[index].1.take();
        let element = groups.get(index);
        let is_true = |name: &str| {
            element
                .and_then(|g| attr(*g, name))
                .is_some_and(|value| value == "true")
        };
        let repeat_header = element
            .and_then(|g| attr(*g, "isReprintHeaderOnEachPage"))
            .map(|value| value != "false")
            .unwrap_or(true);
        let min_height = element
            .and_then(|g| attr(*g, "minHeightToStartNewPage"))
            .and_then(parse_num)
            .map(|px| {
                let mm = px_to_mm(px);
                (mm * 1000.0).round() / 1000.0
            })
            .filter(|mm| *mm > 0.0);
        out.push(GroupDef {
            id: crate::totals::sanitize_total_id(&format!("group-{}", index + 1)),
            key_path: key_path.clone(),
            period: None,
            sort_dir: SortDir::Asc,
            // Jasper re-prints a spanning group's header by default.
            repeat_header,
            keep_together: None,
            visible_groups_per_page: None,
            start_new_page: Some(is_true("isStartNewPage")),
            union: None,
            min_height_to_start_new_page: min_height.and_then(rpt_core::Mm::from_f64),
            reset_page_number: Some(is_true("isResetPageNumber")),
            header,
            footer,
        });
    }
    out
}

fn page_setup_attrs<'a, 'input>(
    root: X<'a, 'input>,
    ledger: &mut LossLedger,
) -> Result<PageSetup, ImportError> {
    let (mut w, mut h) = (210.0_f64, 297.0_f64);
    let (mut top, mut right, mut bottom, mut left) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    for (name, slot, default_mm) in [
        ("pageWidth", &mut w, 210.0_f64),
        ("pageHeight", &mut h, 297.0_f64),
    ] {
        match attr(root, name) {
            Some(raw) => {
                let px = parse_num(raw).ok_or_else(|| {
                    ImportError::new(
                        "decode.value-unparseable",
                        name,
                        format!("{name} '{raw}' unparseable"),
                    )
                })?;
                *slot = px_to_mm(px);
            }
            None => {
                // The JasperReports DTD declares A4 defaults for both
                // attributes: the value is documented, the warning records it.
                ledger.diagnostic(
                    "decode.page-default",
                    name,
                    format!("{name} attribute missing; {default_mm}mm (A4) assumed"),
                );
            }
        }
    }
    for (name, slot) in [
        ("topMargin", &mut top),
        ("rightMargin", &mut right),
        ("bottomMargin", &mut bottom),
        ("leftMargin", &mut left),
    ] {
        if let Some(raw) = attr(root, name) {
            let px = parse_num(raw).ok_or_else(|| {
                ImportError::new(
                    "decode.value-unparseable",
                    name,
                    format!("{name} '{raw}' unparseable"),
                )
            })?;
            *slot = px_to_mm(px);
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

// Plain `$F{X}` / `$P{X}` / `$V{X}` / `$P!{X}` fast paths: the whole body must
// be a single reference, so compounds fall through to the scanner.
fn plain_ref<'a>(body: &'a str, prefix: &str) -> Option<&'a str> {
    let name = body.strip_prefix(prefix)?.strip_suffix('}')?;
    if name.contains('{') || name.contains('}') || name.trim().is_empty() {
        return None;
    }
    Some(name.trim())
}

struct ScannedRefs {
    fields: Vec<String>,
    params: Vec<String>,
    injects: Vec<String>,
    vars: Vec<String>,
}

// Field/parameter/variable references inside a compound expression, in
// first-seen order. Names must be brace-free; anything else is ignored here and
// the compound is dropped at the call site.
fn scan_refs(body: &str) -> ScannedRefs {
    let mut out = ScannedRefs {
        fields: Vec::new(),
        params: Vec::new(),
        injects: Vec::new(),
        vars: Vec::new(),
    };
    let scan = |marker: &str, sink: &mut dyn FnMut(&str)| {
        let mut i = 0usize;
        while let Some(pos) = body[i..].find(marker) {
            let start = i + pos + marker.len();
            match body[start..].find('}') {
                Some(end) => {
                    let name = body[start..start + end].trim();
                    if !name.contains('{') && !name.contains('}') {
                        sink(name);
                    }
                    i = start + end + 1;
                }
                None => break,
            }
        }
    };
    scan("$P!{", &mut |name| {
        if !name.is_empty() && !out.injects.iter().any(|s| s == name) {
            out.injects.push(name.to_string());
        }
    });
    scan("$F{", &mut |name| {
        if !name.is_empty() && !out.fields.iter().any(|s| s == name) {
            out.fields.push(name.to_string());
        }
    });
    scan("$P{", &mut |name| {
        if !name.is_empty() && !out.params.iter().any(|s| s == name) {
            out.params.push(name.to_string());
        }
    });
    scan("$V{", &mut |name| {
        if !name.is_empty() && !out.vars.iter().any(|s| s == name) {
            out.vars.push(name.to_string());
        }
    });
    out
}

// A body that is exactly one Java string literal ("Total: ") unescapes to
// plain text; concatenations fall through to the scanner.
fn java_string_literal(s: &str) -> Option<String> {
    let mut chars = s.trim().chars();
    if chars.next()? != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                return chars.as_str().trim().is_empty().then_some(out);
            }
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                '0' => out.push('\0'),
                'u' => {
                    let hex: String = (0..4).filter_map(|_| chars.next()).collect();
                    let cp = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(cp)?);
                }
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

// First usable table name after a FROM keyword (joins mean the first table;
// subqueries with no leading identifier return None).
fn from_table(query: &str) -> Option<String> {
    let chars: Vec<char> = query.chars().collect();
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$';
    let from_at = |i: usize| {
        i + 4 <= chars.len()
            && chars[i].eq_ignore_ascii_case(&'f')
            && chars[i + 1].eq_ignore_ascii_case(&'r')
            && chars[i + 2].eq_ignore_ascii_case(&'o')
            && chars[i + 3].eq_ignore_ascii_case(&'m')
    };
    let mut i = 0usize;
    while i + 4 <= chars.len() {
        if !from_at(i) {
            i += 1;
            continue;
        }
        let before_ok = i == 0 || !is_name(chars[i - 1]);
        if before_ok {
            let mut j = i + 4;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j].is_ascii_alphabetic() || chars[j] == '_') {
                let start = j;
                while j < chars.len() && is_name(chars[j]) {
                    j += 1;
                }
                let token: String = chars[start..j].iter().collect();
                let token = token.trim_end_matches('.');
                if !token.is_empty() && !token.contains("..") {
                    return Some(token.to_string());
                }
            }
        }
        i += 4;
    }
    None
}

// The object name for notes/ids is reportElement@key (Jasper's convention).
fn element_key<'a, 'input>(el: X<'a, 'input>) -> Option<&'a str> {
    child(el, "reportElement").and_then(|re| attr_non_empty(re, "key"))
}

fn object_label(el: X<'_, '_>, key: &str) -> String {
    let kind = element_kind(el.tag_name().name());
    match non_empty(key) {
        Some(k) => format!("'{k}' ({kind})"),
        None => format!("'{kind}'"),
    }
}

// Stable per-object sourceRef: the element key, or the element kind.
fn object_ref(el: X<'_, '_>, key: &str) -> String {
    non_empty(key)
        .map(str::to_string)
        .unwrap_or_else(|| element_kind(el.tag_name().name()).to_string())
}

fn element_kind(local: &str) -> &'static str {
    match local {
        "image" => "image",
        "line" => "line",
        "rectangle" => "rectangle",
        "ellipse" => "ellipse",
        "break" => "break",
        "crosstab" => "crosstab",
        "chart" => "chart",
        "componentElement" => "component",
        "frame" => "frame",
        "subreport" => "subreport",
        _ => "object",
    }
}

fn parse_num(s: &str) -> Option<f64> {
    s.trim().parse().ok()
}

fn bool_attr(v: Option<&str>) -> Option<bool> {
    match v.map(str::trim) {
        Some(s) if s.eq_ignore_ascii_case("true") => Some(true),
        Some(s) if s.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}

fn align_from(v: Option<&str>) -> Option<String> {
    let align = match v.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("left") => "left",
        Some("center") => "center",
        Some("right") => "right",
        Some("justified") => "justify",
        _ => return None,
    };
    Some(align.to_string())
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

// roxmltree helpers: local-name matching (JRXML has no namespaces).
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

fn text<'a, 'input>(n: X<'a, 'input>) -> &'a str {
    n.text().unwrap_or("")
}

/// The Java lowering dialect (docs/EXPRESSIONS.md): ternary, member calls,
/// 0-based string indices; operators already match Rhai.
const JAVA_DIALECT: crate::expr::parser::Dialect = crate::expr::parser::Dialect {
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

/// The lowering host for Jasper expressions (docs/EXPRESSIONS.md §2.5):
/// `$F{}`/`$P{}`/`$V{}` map onto the cursor.
struct JrxmlExprHost<'a> {
    ctx: &'a mut Ctx,
    depth: usize,
    refs: Vec<String>,
}

impl crate::expr::Host for JrxmlExprHost<'_> {
    fn map_ref(
        &mut self,
        at: usize,
        src: &[char],
    ) -> Option<Result<crate::expr::parser::Mapped, crate::expr::LowerError>> {
        let rest: String = src[at..].iter().collect();
        let trimmed = rest.trim_start();
        let skipped = rest.chars().count() - trimmed.chars().count();
        for marker in ["$F{", "$P{", "$P!{", "$V{"] {
            let Some(name_part) = trimmed.strip_prefix(marker) else {
                continue;
            };
            let Some(close) = name_part.find('}') else {
                continue;
            };
            let name = name_part[..close].trim();
            if name.is_empty() || name.contains('{') {
                continue;
            }
            let end = at + skipped + marker.chars().count() + name.chars().count() + 1;
            return Some(self.map_jrxml_ref(marker, name).map(|mapped| {
                let mut mapped = mapped;
                mapped.end = end;
                mapped
            }));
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

impl JrxmlExprHost<'_> {
    fn map_jrxml_ref(
        &mut self,
        marker: &str,
        name: &str,
    ) -> Result<crate::expr::parser::Mapped, crate::expr::LowerError> {
        match marker {
            "$F{" => {
                let path = self.ctx.bind_field(name, None);
                self.refs.push(path.clone());
                Ok(mapped(format!("field(\"{path}\")"), path))
            }
            "$P{" => {
                let path = self.ctx.ensure_param(name);
                Ok(mapped(format!("param(\"{name}\")"), path))
            }
            "$P!{" => Err(crate::expr::LowerError::OutOfScope {
                reason: out_of_scope::HOST_DATA,
                detail: format!("string-injection parameter '$P!{{{name}}}'"),
            }),
            _ => self.variable_ref(name),
        }
    }

    /// `$V{}`: built-in counters, aggregate variables (WP4 shapes), and —
    /// WP5 — calculation-less variables inline their expression.
    fn variable_ref(
        &mut self,
        name: &str,
    ) -> Result<crate::expr::parser::Mapped, crate::expr::LowerError> {
        if name == "PAGE_NUMBER" {
            return Ok(mapped("page_number()".to_string(), String::new()));
        }
        if name == "REPORT_COUNT" || name == "PAGE_COUNT" {
            let scope = if name == "REPORT_COUNT" {
                rpt_core::TotalScope::Report
            } else {
                rpt_core::TotalScope::Page
            };
            let shape = format!("count||{}|", scope.as_str());
            let id =
                self.ctx
                    .totals
                    .ensure(&shape, None, rpt_core::TotalKind::Count, "", scope, None);
            return Ok(mapped(format!("total(\"{id}\")"), String::new()));
        }
        if matches!(name, "COLUMN_NUMBER" | "COLUMN_COUNT") {
            return Err(crate::expr::LowerError::Open(format!(
                "built-in counter '{name}' has no cursor alias yet"
            )));
        }
        let Some(var) = self.ctx.variables.get(name).cloned() else {
            return Err(crate::expr::LowerError::Open(format!(
                "variable '{name}' is not declared"
            )));
        };
        let kind = variable_kind(&var.calculation);
        let scope = variable_scope(&var.reset_type);
        match (kind, scope) {
            (Some(kind), Some(scope)) => {
                let expr_text = var.expr.trim();
                let field = plain_ref(expr_text, "$F{")
                    .map(|f| self.ctx.ensure_field(f, None))
                    .unwrap_or_default();
                if field.is_empty() {
                    return Err(crate::expr::LowerError::Open(format!(
                        "variable '{name}' does not aggregate a single field"
                    )));
                }
                let shape = format!("{}|{}|{}|", kind.as_str(), field, scope.as_str());
                let id = self
                    .ctx
                    .totals
                    .ensure(&shape, Some(name), kind, &field, scope, None);
                self.refs.push(field);
                Ok(mapped(format!("total(\"{id}\")"), String::new()))
            }
            (Some(_kind), None) => Err(crate::expr::LowerError::Open(format!(
                "variable '{name}' (calculation {}, resetType {}) needs the repeat groups",
                var.calculation, var.reset_type
            ))),
            (None, _)
                if !var.calculation.is_empty()
                    && !var.calculation.eq_ignore_ascii_case("Nothing") =>
            {
                Err(crate::expr::LowerError::Open(format!(
                    "variable '{name}' (calculation {}) aggregates outside the total kind list",
                    var.calculation
                )))
            }
            (None, _) => {
                // calculation-less variable: inline its expression.
                if self.depth >= MAX_VARIABLE_DEPTH {
                    return Err(crate::expr::LowerError::Open(format!(
                        "variable '{name}' exceeds the inline depth"
                    )));
                }
                let expr_text = var.expr.trim();
                let lowered = {
                    self.depth += 1;
                    let lowered =
                        crate::expr::parser::lower_expression(expr_text, JAVA_DIALECT, self);
                    self.depth -= 1;
                    lowered
                };
                let script = lowered?;
                Ok(mapped(format!("({script})"), String::new()))
            }
        }
    }
}

/// Max nesting for variable-expression inlining.
const MAX_VARIABLE_DEPTH: usize = 4;

fn mapped(script: String, path: String) -> crate::expr::parser::Mapped {
    crate::expr::parser::Mapped {
        script,
        path,
        end: 0,
    }
}

/// The `Open` row of a chart element the closed shape cannot express.
fn chart_open(ledger: &mut LossLedger, owner: &str, reason: String, payload: String) -> Vec<Node> {
    ledger
        .open("loss.kind.chart", owner.to_string(), reason)
        .with_payload(payload);
    Vec::new()
}
/// The `<categoryDataset>` series of a bar/line chart (docs/FORMAT.md
/// §Chart): one value field per `<categorySeries>` — a dynamic series key
/// (`$F{…}`) multiplies the series at fill time (outside the closed shape),
/// a literal name is display metadata the legend skips. The category field
/// must be one plain `$F{X}` across every series; the values aggregate Sum
/// (the Jasper dataset accumulates per row). `Err((reason, payload))` = the
/// `Open` row.
fn jrxml_category_series(
    ctx: &mut Ctx,
    owner: &str,
    kind: ChartKind,
    dataset: X<'_, '_>,
    frame: rpt_core::Frame,
) -> Result<Vec<Node>, (String, String)> {
    let open = |reason: String, payload: String| -> (String, String) { (reason, payload) };
    let series_els = children(dataset, "categorySeries");
    if series_els.is_empty() {
        return Err(open(
            format!(
                "chart '{owner}' carries no category series; nothing renders without inventing one"
            ),
            String::new(),
        ));
    }
    let mut series: Vec<ChartSeries> = Vec::new();
    let mut category_path: Option<String> = None;
    for series_el in &series_els {
        if let Some(series_expr) = child(*series_el, "seriesExpression").map(text)
            && jrxml_field_key(series_expr).is_some()
        {
            return Err(open(
                format!(
                    "chart '{owner}' series key is a dynamic field reference; the closed shape carries static series"
                ),
                series_expr.trim().to_string(),
            ));
        }
        let category_raw = child(*series_el, "categoryExpression").map(text);
        let value_raw = child(*series_el, "valueExpression").map(text);
        let (Some(category_raw), Some(value_raw)) = (category_raw, value_raw) else {
            return Err(open(
                format!(
                    "chart '{owner}' series does not carry category/value expressions; the closed shape aggregates one field"
                ),
                String::new(),
            ));
        };
        let (Some(cat), Some(value)) = (jrxml_field_key(category_raw), jrxml_field_key(value_raw))
        else {
            return Err(open(
                format!(
                    "chart '{owner}' series category/value is not a plain field reference; the closed shape aggregates a field value"
                ),
                format!("{} | {}", category_raw.trim(), value_raw.trim()),
            ));
        };
        match &category_path {
            Some(existing) if *existing != cat => {
                return Err(open(
                    format!(
                        "chart '{owner}' series bucket by different category fields; the closed shape buckets by one"
                    ),
                    format!("{existing}; {cat}"),
                ));
            }
            None => category_path = Some(cat.clone()),
            _ => {}
        }
        ctx.ensure_field(&cat, None);
        ctx.ensure_field(&value, None);
        series.push(ChartSeries {
            path: value,
            agg: rpt_core::TotalKind::Sum,
        });
    }
    let Some(category_path) = category_path else {
        return Err(open(
            format!("chart '{owner}' carries no category field"),
            String::new(),
        ));
    };
    let id = ctx.ids.alloc(owner);
    let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame);
    node.chart = Some(v2build::chart(kind, category_path, series));
    Ok(vec![node])
}
