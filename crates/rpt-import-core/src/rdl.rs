//! SSRS Report Definition Language (`.rdl` XML) → Project IR.
//!
//! RDL is public and documented ([MS-RDL] + XSD), so the mapping can stay closer
//! to the source than the Crystal one — anything the IR has no equivalent for is
//! reported in the loss ledger (`docs/LOSS-MAP.md`), never dropped silently. The
//! import is **positioned** (schema `"1"`): report items keep
//! their `Left`/`Top`/`Width`/`Height` as `frame {x, y, width, height}` in mm
//! (`rpt-core::units`); body items translate their absolute `Top` into the
//! paginator's stack shift (`frame.y` = top − running cursor, negative when
//! items overlap). Shapes:
//! - `Page` (Report/Page for 2008 files, ReportSections/ReportSection/Page for
//!   2010/2016): PageWidth/PageHeight/PageMargins → `pageSetup`. Only the first
//!   report section is mapped; extras are reported.
//! - `PageHeader`/`PageFooter` → sections with `role: "pageHeader"` /
//!   `"pageFooter"` stamped by the paginator on every page (`Globals!PageNumber`
//!   / `TotalPages` → `showPageNumbers`; `Globals!ReportName` → the
//!   `reportName` convention).
//! - `Body/ReportItems`: Textbox → text/field nodes; Tablix → repeat (static
//!   rows hoisted above it, rows holding field references form the repeat, cell
//!   boxes from the column widths / row heights); Rectangle → section; Chart/
//!   GaugePanel/Image/Line/Subreport → placeholder or dropped, always reported.
//! - Expressions: `=Fields!X.Value` → binding; a single-field derived/aggregate
//!   expression binds to that field (approximated); zero- or multi-field
//!   expressions are dropped, reported. `Parameters!X.Value` → `?X` fields.
//! - `DataSets` declare the field catalog (TypeName → IR type, string when
//!   absent); query execution stays with the host and the declared text rides
//!   inert in `dataSources[]`.

use rpt_core::v2::{
    ChartKind, ChartSeries, Field, FieldType as V2FieldType, GroupDef, Node, PageSetup, Role,
};
use rpt_core::{
    FieldType, Margins, NodeId, NodeKind, PageSize, PresetSize, RunStyle, SortDir, TextRun,
    TotalKind, TotalScope, units,
};
use std::collections::HashMap;

use crate::expr;
use crate::source::{self, Sources};
use crate::v2build;
type X<'a, 'input> = roxmltree::Node<'a, 'input>;

/// The visibility outcome of one report item (D014 / WP7,
/// docs/FORMAT.md §Visibility).
enum ItemVisibility {
    /// `Hidden=true` literal: the item drops, faithful, no row.
    AlwaysHidden,
    /// A formula guard: `Some(script)` = the lowered hide-when Rhai;
    /// `None` = unresolved (hidden, `expr: null` marker + ledger row).
    Guard(Option<String>),
    /// No guard: always visible.
    Visible,
}

/// The VB/SSRS lowering dialect (docs/EXPRESSIONS.md).
const VB_DIALECT: expr::parser::Dialect = expr::parser::Dialect {
    keywords: expr::parser::VB_KEYWORDS,
    caret_power: true,
    amp_concat: true,
    ternary: false,
    hash_dates: true,
    member_calls: false,
    statements: false,
    basic: true,
    one_based_strings: true,
    token_dotnet: false,
};

use crate::totals::TotalRegistry;
use crate::util::{
    IdAlloc, band_height_um, band_role_section, content_box_mm, decode_text, ensure_xml_nesting,
    frame_um, framed_section, mm, non_empty, page_size, parse_size_mm, round1,
};
use crate::{ImportError, ImportedProject, LossLedger, out_of_scope};

/// SSRS aggregate function → the fixed WP4 kind list (exact semantics only).
/// Count is absent on purpose: SSRS `Count(expr)` counts **non-null values**,
/// the IR `count` counts rows — the value filter dropped silently would be a
/// fake match, so Count keeps its `Open` row. Aggregate functions with an
/// explicit scope argument never reach here (they stay Open in `map_aggregate`).
fn rdl_aggregate_kind(name: &str) -> Option<TotalKind> {
    Some(match name.to_ascii_lowercase().as_str() {
        "sum" => TotalKind::Sum,
        "avg" => TotalKind::Avg,
        "min" => TotalKind::Min,
        "max" => TotalKind::Max,
        "stdev" => TotalKind::StDev,
        "stdevp" => TotalKind::StDevP,
        "var" => TotalKind::Var,
        "varp" => TotalKind::VarP,
        "countdistinct" => TotalKind::CountDistinct,
        "runningvalue" => TotalKind::RunningValue,
        _ => return None,
    })
}

/// The closed chart kind of a `<Type>`/`<ChartType>` text (D014 / WP10,
/// docs/FORMAT.md §Chart): `Bar`/`Column` → bar, `Line` → line, `Pie`/
/// `Doughnut` → pie. Stacked/3D/other variants change the drawn semantics —
/// they keep their `Open` row, the set never widens silently.
fn rdl_chart_kind(type_text: &str) -> Option<ChartKind> {
    Some(match type_text.to_ascii_lowercase().as_str() {
        "bar" | "column" => ChartKind::Bar,
        "line" => ChartKind::Line,
        "pie" | "doughnut" => ChartKind::Pie,
        _ => return None,
    })
}

/// One series value of a `<Chart>`: `=Fn(Fields!X.Value)` with `Fn` in the
/// closed finalizable kind list (no scope argument — an explicit scope needs
/// the repeat groups). A non-aggregate value would plot per-row points inside
/// a category grouping the closed shape cannot express — it stays Open.
fn rdl_chart_series_value(expr: &str) -> Option<(TotalKind, String)> {
    let body = expr.trim().strip_prefix('=')?.trim();
    let open = body.find('(')?;
    let close = body.rfind(')')?;
    if close < open || close != body.len() - 1 {
        return None;
    }
    let kind = rdl_aggregate_kind(body[..open].trim())?;
    let arg = body[open + 1..close].trim();
    if arg.contains(',') {
        return None;
    }
    let path = plain_ref(arg, "Fields!")?;
    Some((kind, path.to_string()))
}

pub struct RdlImportOptions {
    pub source_name: String,
}

/// Probe: `Ok(())` when the bytes parse as an RDL report; `Err(reason)` otherwise.
pub fn probe_rdl(bytes: &[u8]) -> Result<(), String> {
    let text = decode_text(bytes)?;
    ensure_xml_nesting(&text).map_err(|error| error.message)?;
    let doc = roxmltree::Document::parse(&text).map_err(|err| format!("XML parse error: {err}"))?;
    let root = doc.root_element();
    let local = root.tag_name().name();
    if local != "Report" {
        return Err(format!("root element is '{local}', expected 'Report'"));
    }
    let has_rdl_ns = root
        .tag_name()
        .namespace()
        .is_some_and(|ns| ns.contains("reporting") || ns.contains("reportdefinition"));
    let has_shape = child(root, "Body").is_some()
        || child(root, "ReportSections").is_some()
        || child(root, "Page").is_some()
        || child(root, "DataSets").is_some();
    if !has_rdl_ns && !has_shape {
        return Err(
            "root element 'Report' has neither an RDL namespace nor a body/page shape".to_string(),
        );
    }
    Ok(())
}

pub fn import_rdl(
    bytes: &[u8],
    options: &RdlImportOptions,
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
    import_root(doc.root_element(), &options.source_name)
}

// Plain `Fields!X.Value` / `Parameters!X.Value` fast paths. The name must not
// contain '.' or '!': otherwise a compound expression like
// `Fields!A.Value * Fields!B.Value` would still suffix-strip and mis-bind.
fn plain_ref<'a>(body: &'a str, prefix: &str) -> Option<&'a str> {
    let name = body
        .strip_prefix(prefix)
        .and_then(|r| r.strip_suffix(".Value"))
        .map(str::trim)
        .filter(|n| !n.is_empty())?;
    (!name.contains('.') && !name.contains('!')).then_some(name)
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
        dataset_names: Vec::new(),
        field_prefix: None,
        field_source: None,
        rich_text_noted: false,
        style_map_noted: std::collections::HashSet::new(),
        variables: std::collections::HashMap::new(),
        errors: Vec::new(),
        asset_index: std::collections::HashMap::new(),
        embedded_names: std::collections::HashMap::new(),
    };

    sweep(root, &mut ctx.ledger);
    collect_variables(root, &mut ctx.variables);
    ctx.collect_parameters(root);
    ctx.collect_datasets(root);
    ctx.collect_embedded_images(root);

    let (body, page) = body_and_page(root, &mut ctx.ledger);
    let page_setup = page_setup(page, &mut ctx.ledger)?;
    let (content_w_mm, content_h_mm) = content_box_mm(&page_setup);
    ctx.content_w_um = units::mm_to_um(content_w_mm);
    ctx.content_h_um = units::mm_to_um(content_h_mm);

    let mut out: Vec<Node> = Vec::new();
    if let Some(p) = page {
        ctx.page_band(child(p, "PageHeader"), Running::Header, &mut out);
    }
    let Some(b) = body else {
        return Err(ImportError::new(
            "import.no-body",
            "Report",
            "no <Body> found; the source is not a printable report",
        ));
    };
    {
        let mut refs = Vec::new();
        // Body items keep their absolute `Top` as the paginator's stack
        // shift: frame.y = top − running cursor (negative = overlap).
        let mut cursor_um = 0_i64;
        out.extend(ctx.report_items(b, &mut refs, &mut cursor_um));
    }
    if let Some(p) = page {
        ctx.page_band(child(p, "PageFooter"), Running::Footer, &mut out);
    }

    // D018 / CE3: every declared report variable becomes an executable
    // definition (used or not); the usages are engine calls by id.
    let declared: Vec<(String, String)> = {
        let mut entries: Vec<(String, String)> = ctx
            .variables
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    };
    let mut variables: Vec<rpt_core::v2::VariableDef> = Vec::new();
    for (name, value) in declared {
        let id = crate::totals::sanitize_total_id(&name);
        let raw = value.strip_prefix('=').unwrap_or(&value).trim().to_string();
        let lowered = {
            let mut host = ExprHost {
                ctx: &mut ctx,
                refs: Vec::new(),
            };
            expr::parser::lower_expression(&raw, VB_DIALECT, &mut host)
        };
        match lowered {
            Ok(source) => variables.push(rpt_core::v2::VariableDef {
                id,
                name,
                expr: rpt_core::Expr {
                    lang: "rhai".to_string(),
                    source,
                },
                scope: rpt_core::v2::VariableScope::Report,
                initial: None,
                reset_on: None,
            }),
            Err(error) => ctx.errors.push(ImportError::new(
                "import.unsupported-construct",
                format!("variable {name}"),
                format!("variable '{name}' could not be lowered: {error:?}"),
            )),
        }
    }
    if !ctx.errors.is_empty() {
        let mut errors = std::mem::take(&mut ctx.errors);
        let first = errors.remove(0);
        return Err(first);
    }

    // CE2 (D019): the declared sources project into the IR after the body walk
    // — usage-added columns included — so the model and the `sourceId`/
    // `modelPath` bindings describe every column the report reads.
    ctx.finish_sources();

    let mut document = v2build::node(NodeId::new("root").expect("literal id"), NodeKind::Section)
        .with_frame(frame_um(0, 0, ctx.content_w_um, 0));
    if !out.is_empty() {
        document.children = Some(out);
    }

    let meta = v2build::meta(
        "rdl",
        source_name.to_string(),
        child(root, "Description")
            .map(|d| text(d).trim().to_string())
            .filter(|d| !d.is_empty()),
    );

    let page_setup = PageSetup {
        running_header: None,
        running_footer: None,
        show_page_numbers: None,
        columns: None,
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

fn sweep<'a, 'input>(root: X<'a, 'input>, ledger: &mut LossLedger) {
    if let Some(sources) = child(root, "DataSources") {
        let n = children(sources, "DataSource").len();
        if n > 0 {
            // Connections stay with the host (D010).
            ledger.out_of_scope(
                "loss.data.connections",
                "DataSources",
                out_of_scope::HOST_DATA,
                format!(
                    "{n} data source connection(s) stay with the host (dataset queries declared inert in dataSources)"
                ),
            );
        }
    }
    if child(root, "Code").is_some() {
        ledger.out_of_scope(
            "loss.kind.foreign",
            "Code",
            out_of_scope::FOREIGN_RUNTIME,
            "embedded custom code dropped",
        );
    }
    if child(root, "CodeModules").is_some() {
        ledger.out_of_scope(
            "loss.kind.foreign",
            "CodeModules",
            out_of_scope::FOREIGN_RUNTIME,
            "external assembly references dropped",
        );
    }
    if child(root, "Classes").is_some() {
        ledger.out_of_scope(
            "loss.kind.foreign",
            "Classes",
            out_of_scope::FOREIGN_RUNTIME,
            "custom class instances dropped",
        );
    }
}

/// Report variables of the report root (D014 / WP5): `Variables!X.Value`
/// usages inline the variable's value expression (lowered to Rhai). The
/// `loss.formula.variables` family closes here — the construct is in the IR.
fn collect_variables<'a, 'input>(
    root: X<'a, 'input>,
    into: &mut std::collections::HashMap<String, String>,
) {
    if let Some(variables) = child(root, "Variables") {
        for variable in children(variables, "Variable") {
            let name = attr(variable, "Name").unwrap_or("").trim().to_string();
            let value = child(variable, "Value")
                .map(text)
                .unwrap_or("")
                .trim()
                .to_string();
            if !name.is_empty() {
                into.insert(name, value);
            }
        }
    }
}

// 2008 files put Body/Page directly under Report; 2010/2016 wrap them in
// ReportSections/ReportSection. Only the first report section maps.
fn body_and_page<'a, 'input>(
    root: X<'a, 'input>,
    ledger: &mut LossLedger,
) -> (Option<X<'a, 'input>>, Option<X<'a, 'input>>) {
    let sections = child(root, "ReportSections")
        .map(|rs| children(rs, "ReportSection"))
        .unwrap_or_default();
    if sections.is_empty() {
        return (child(root, "Body"), child(root, "Page"));
    }
    let first = sections[0];
    for (index, extra) in sections.iter().enumerate().skip(1) {
        let label = attr(*extra, "Name")
            .map(|n| format!("'{n}'"))
            .unwrap_or_else(|| format!("#{index}"));
        ledger.open(
            "loss.geometry.extra-pages",
            label.clone(),
            format!("report section {label} dropped (IR v0 has a single body)"),
        );
    }
    (child(first, "Body"), child(first, "Page"))
}

fn page_setup<'a, 'input>(
    page: Option<X<'a, 'input>>,
    ledger: &mut LossLedger,
) -> Result<PageSetup, ImportError> {
    let (mut w, mut h) = (210.0_f64, 297.0_f64);
    let (mut top, mut right, mut bottom, mut left) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    let Some(p) = page else {
        // `<Page>` is optional in RDL: a report without page setup is valid and
        // the importer applies its documented A4 default (typed warning, not a
        // coverage row).
        ledger.diagnostic(
            "decode.page-default",
            "Page",
            "no <Page> element found; default A4 page used",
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
    if let Some(el) = child(p, "PageWidth") {
        w = parse_size_mm(text(el)).ok_or_else(|| {
            ImportError::new(
                "decode.value-unparseable",
                "Page.PageWidth",
                format!("PageWidth '{}' unparseable", text(el)),
            )
        })?;
    } else {
        ledger.diagnostic(
            "decode.page-default",
            "Page.PageWidth",
            "no <PageWidth> element; 210mm used",
        );
    }
    if let Some(el) = child(p, "PageHeight") {
        h = parse_size_mm(text(el)).ok_or_else(|| {
            ImportError::new(
                "decode.value-unparseable",
                "Page.PageHeight",
                format!("PageHeight '{}' unparseable", text(el)),
            )
        })?;
    } else {
        ledger.diagnostic(
            "decode.page-default",
            "Page.PageHeight",
            "no <PageHeight> element; 297mm used",
        );
    }
    if let Some(margins) = child(p, "PageMargins") {
        for (tag, slot) in [
            ("Top", &mut top),
            ("Right", &mut right),
            ("Bottom", &mut bottom),
            ("Left", &mut left),
        ] {
            if let Some(el) = child(margins, tag) {
                *slot = parse_size_mm(text(el)).ok_or_else(|| {
                    ImportError::new(
                        "decode.value-unparseable",
                        format!("Page.PageMargins.{tag}"),
                        format!("PageMargins/{tag} '{}' unparseable", text(el)),
                    )
                })?;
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

fn zero_margins() -> Margins {
    Margins {
        top: mm(0.0),
        right: mm(0.0),
        bottom: mm(0.0),
        left: mm(0.0),
    }
}

/// A tablix cell box in µm, relative to the table top/left (`x` = column
/// offset, `y` = row offset, extents from the column width / row height).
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

enum Expr {
    Literal(String),
    Field(String),
    /// A lowered formula script (D014 / WP5): the node binds the Rhai source
    /// (indings[].expr, docs/FORMAT.md §Expressions).
    Script(String),
    /// A mapped aggregate usage: the value is the `totals[]` entry with this
    /// id (the display node carries no binding).
    Total(String),
    /// A `{page}`/`{pages}` template token (WP6 Pagina): renders as a text
    /// node and substitutes via the runtime cursor.
    PageToken(&'static str),
    ReportName,
    Dropped,
}

struct ScannedRefs {
    fields: Vec<String>,
    params: Vec<String>,
    globals: bool,
}

// Field/parameter references inside a compound expression, in first-seen order.
fn scan_refs(body: &str) -> ScannedRefs {
    let mut out = ScannedRefs {
        fields: Vec::new(),
        params: Vec::new(),
        globals: false,
    };
    let scan = |marker: &str, sink: &mut dyn FnMut(&str)| {
        let mut i = 0usize;
        while let Some(pos) = body[i..].find(marker) {
            let start = i + pos + marker.len();
            let name = until_dot(&body[start..]).trim();
            sink(name);
            i = start + name.len();
        }
    };
    scan("Fields!", &mut |name| {
        if !name.is_empty() && !out.fields.iter().any(|f| f == name) {
            out.fields.push(name.to_string());
        }
    });
    scan("Parameters!", &mut |name| {
        if !name.is_empty() && !out.params.iter().any(|p| p == name) {
            out.params.push(name.to_string());
        }
    });
    scan("Globals!", &mut |_| out.globals = true);
    out
}

fn until_dot(s: &str) -> &str {
    match s.find('.') {
        Some(i) => &s[..i],
        None => s,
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
    /// Declarative, inert data contract (rpts-v2 §9): the dataset queries the
    /// source declares, never executed (D006/D010).
    data_sources: v2build::DataSources,
    /// The declared sources and their columns (CE2, D019): the model and the
    /// `sourceId`/`modelPath` projection come from here.
    sources: Sources,
    /// Page content box in µm (frames are relative to it).
    content_w_um: i64,
    content_h_um: i64,
    ids: IdAlloc,
    dataset_names: Vec<String>,
    /// The tablix repeat's loop alias while its rows lower (WP4 follow-up):
    /// `Fields!X.Value` references inside the tablix bind `{alias}.{column}` —
    /// the FORMAT convention the runtime resolves loop-alias-first
    /// (docs/FORMAT.md "Evaluation semantics"). Nested tablixes save and
    /// restore the outer prefix.
    field_prefix: Option<String>,
    /// The data source the loop alias belongs to while the tablix lowers: the
    /// column type and the model path resolve against it (CE2).
    field_source: Option<String>,
    rich_text_noted: bool,
    /// Source style attributes outside the closed `NodeStyle` struct already
    /// noted (`loss.style.map`, one row per distinct attribute - WP6).
    style_map_noted: std::collections::HashSet<String>,
    /// Report variables (D018 / CE3): name → value expression; every
    /// declaration becomes an executable definition.
    variables: std::collections::HashMap<String, String>,
    /// Declarations the import cannot lower (D018: fail loudly, never drop).
    errors: Vec<ImportError>,
    /// Embedded media (D014 / WP9, docs/FORMAT.md §Images): `<EmbeddedImage>`
    /// payloads become self-contained `data:` sources; identical bytes share
    /// one source string. `EmbeddedImage` names resolve the `Image` report
    /// items through `embedded_names`.
    asset_index: std::collections::HashMap<String, String>,
    embedded_names: std::collections::HashMap<String, String>,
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

    /// `<EmbeddedImages><EmbeddedImage Name= MIMEType=>` payloads join
    /// `assets[]` (base64 lives in the XML). A payload that does not decode
    /// to its declared `image/*` media type keeps the `Open` row with
    /// the hash as the payload.
    fn collect_embedded_images(&mut self, root: X<'_, '_>) {
        let Some(images) = child(root, "EmbeddedImages") else {
            return;
        };
        for image in children(images, "EmbeddedImage") {
            let name = attr(image, "Name").unwrap_or("").trim().to_string();
            let Some(name) = non_empty(&name) else {
                self.ledger.open(
                    "loss.kind.image",
                    "EmbeddedImage",
                    "embedded image without a Name dropped",
                );
                continue;
            };
            let mime = attr(image, "MIMEType")
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .map(str::to_string);
            let data = child(image, "ImageData").map(|d| text(d).trim().to_string());
            let Some(data) = data.filter(|d| !d.is_empty()) else {
                self.ledger.open(
                    "loss.kind.image",
                    name.to_string(),
                    "embedded image without ImageData dropped",
                );
                continue;
            };
            let Some(bytes) = rpt_core::b64::decode(&data) else {
                self.ledger
                    .open(
                        "loss.kind.image",
                        name.to_string(),
                        "embedded image payload does not decode as base64",
                    )
                    .with_payload(rpt_core::sha256_hex(data.as_bytes()));
                continue;
            };
            let mime = mime.unwrap_or_else(|| {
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

    fn collect_parameters(&mut self, root: X<'_, '_>) {
        let Some(parameters) = child(root, "ReportParameters") else {
            return;
        };
        for p in children(parameters, "ReportParameter") {
            let name = attr(p, "Name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            let data_type = child(p, "DataType").map(|d| text(d).trim().to_string());
            let kind = match data_type.as_deref() {
                Some("Integer") | Some("Float") => FieldType::Number,
                Some("Boolean") => FieldType::Boolean,
                Some("DateTime") | Some("Date") | Some("Time") => FieldType::Date,
                _ => FieldType::String,
            };
            let label = child(p, "Prompt").map(|l| text(l).trim().to_string());
            let param = self.parameter_default(p, name.trim(), kind);
            self.catalog.add(format!("?{name}"), kind, label, param);
        }
    }

    /// WP6 Parametri: the literal `<DefaultValue><Values><Value>` of a report
    /// parameter becomes the scalar `default`; typed by the declared
    /// `DataType`. Expression defaults (`=`) keep their `Open` row — they
    /// need the host data (D010). More than one `<Value>` marks the
    /// multi-value prompt (`multi`).
    fn parameter_default(
        &mut self,
        p: X<'_, '_>,
        name: &str,
        kind: FieldType,
    ) -> Option<(Option<String>, Option<serde_json::Value>, Option<bool>)> {
        let prompt = child(p, "Prompt")
            .map(|l| text(l).trim().to_string())
            .filter(|s| !s.is_empty());
        let values_el = child(p, "DefaultValue").and_then(|dv| child(dv, "Values"));
        let mut values: Vec<String> = Vec::new();
        if let Some(values_el) = values_el {
            for v in children(values_el, "Value") {
                values.push(text(v).trim().to_string());
            }
        }
        if values.is_empty() {
            return Some((prompt, None, None));
        }
        let multi = (values.len() > 1).then_some(true);
        let first = values[0].clone();
        let default = if first.starts_with('=') {
            self.ledger
                .open(
                    "loss.param.defaults",
                    name.to_string(),
                    "expression default values need the host data (D010); the prompt carries no default",
                )
                .with_payload(first.clone());
            None
        } else {
            typed_scalar(&first, kind, name, &mut self.ledger)
        };
        Some((prompt, default, multi))
    }

    fn collect_datasets(&mut self, root: X<'_, '_>) {
        let Some(data_sets) = child(root, "DataSets") else {
            return;
        };
        let sets = children(data_sets, "DataSet");
        if sets.is_empty() {
            return;
        }
        let mut missing_types = 0usize;
        for (position, ds) in sets.iter().enumerate() {
            let name = attr(*ds, "Name").unwrap_or("").trim();
            // A nameless dataset still declares its columns; the deterministic
            // id keeps the source addressable (`dataset`, `dataset-2`, …).
            let id_hint = non_empty(name)
                .map(str::to_string)
                .unwrap_or_else(|| format!("dataset{}", position + 1));
            if let Some(n) = non_empty(name) {
                self.dataset_names.push(n.to_string());
            }
            // The dataset query is declared inert in `dataSources[]` (rpts-v2
            // §9): documentation the AI/host can read, never executed (D010).
            let query = child(*ds, "Query")
                .and_then(|q| child(q, "CommandText"))
                .map(text)
                .map(str::trim)
                .filter(|q| !q.is_empty())
                .map(str::to_string);
            let index = self.sources.declare(
                &mut self.data_sources,
                &id_hint,
                "sql",
                Some(format!("RDL dataset '{id_hint}'")),
                query,
            );
            let Some(fields_el) = child(*ds, "Fields") else {
                continue;
            };
            for f in children(fields_el, "Field") {
                let fname = attr(f, "Name").unwrap_or("").trim().to_string();
                if fname.is_empty() {
                    continue;
                }
                let type_name = child(f, "TypeName")
                    .map(|t| text(t).trim().to_string())
                    .or_else(|| attr(f, "TypeName").map(str::to_string));
                let (kind, approx) = match type_name.as_deref() {
                    Some(t) => system_type(t),
                    None => {
                        missing_types += 1;
                        (FieldType::String, false)
                    }
                };
                if approx {
                    self.ledger.open(
                        "loss.format.field-types",
                        fname.clone(),
                        format!(
                            "field '{fname}' TypeName '{}' treated as string",
                            type_name.as_deref().unwrap_or("unknown")
                        ),
                    );
                }
                // Columns are namespaced per dataset (CE2): the same name in
                // two datasets stays two declarations, and a repeated
                // declaration inside one dataset merges.
                self.sources
                    .add_column(index, &fname, v2build::field_type(kind));
            }
        }
        if missing_types > 0 {
            self.ledger.open(
                "loss.format.field-types",
                "DataSets",
                format!("{missing_types} dataset field(s) have no TypeName; typed as string"),
            );
        }
        // Execution stays with the host (D010); the query text itself is now
        // declared inert in `dataSources[]` (rpts-v2 §9).
        self.ledger.out_of_scope(
            "loss.data.connections",
            "DataSets",
            out_of_scope::HOST_DATA,
            "dataset query execution stays with the host (query text declared inert in dataSources)",
        );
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

    fn report_items(
        &mut self,
        container: X<'_, '_>,
        refs: &mut Vec<String>,
        cursor: &mut i64,
    ) -> Vec<Node> {
        let Some(items) = child(container, "ReportItems") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in items.children().filter(|c| c.is_element()) {
            out.extend(self.report_item(item, refs, cursor));
        }
        out
    }

    /// Millimetres from a size child element (`Left`/`Top`/`Width`/`Height`),
    /// 0 when absent or unparseable (the frame is still written).
    fn size_mm(item: X<'_, '_>, name: &str) -> f64 {
        child(item, name)
            .and_then(|e| parse_size_mm(text(e)))
            .unwrap_or(0.0)
    }

    /// The positioned frame of a report item. `Top` is absolute within the
    /// parent box; it translates to the paginator's stack shift
    /// (`y = top − cursor`, negative when items overlap) and the cursor
    /// advances to the item's absolute bottom edge (`top + height`).
    /// One `<Chart>` item → a chart leaf (D014 / WP10, docs/FORMAT.md
    /// §Chart). The closed shape: a `<Type>`/`<ChartType>` in the closed set
    /// (`Bar`/`Column` → bar, `Line` → line, `Pie`/`Doughnut` → pie), one
    /// category group over a plain field (`CategoryGroups`' first
    /// `GroupExpression` reads one `=Fields!X.Value`) and one series per
    /// `<ChartSeries>` whose value aggregates one plain field
    /// (`=Fn(Fields!X.Value)`, `Fn` in the closed finalizable list). A chart
    /// element with no content at all (no type, no category, no series - the
    /// corpus carries one) lowers to the **explicit empty chart** (`chart:
    /// {empty: true}`, D018 / CE6): the node keeps the placement, the runtime
    /// draws the bare axes and warns `chart.empty`, and a typed
    /// `decode.chart-empty` diagnostic names the source gap - never a
    /// coverage row. Everything else (a partial definition, static category
    /// labels, multi-value series, non-aggregate values, stacked/3D variants,
    /// the 2008+ `CustomReportItem` chart) keeps its `Open` row with the
    /// payload.
    fn chart_item(&mut self, item: X<'_, '_>, name: &str, cursor: &mut i64) -> Vec<Node> {
        let frame = Self::item_frame(item, cursor);
        let type_text = child(item, "Type")
            .map(text)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .or_else(|| {
                child(item, "ChartType")
                    .map(text)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
            });
        let kind_name = type_text.map(str::to_string);
        let has_category = child(item, "CategoryGroups")
            .and_then(|groups| child(groups, "CategoryGroup"))
            .is_some();
        let has_series = !children(item, "ChartSeries").is_empty();
        if kind_name.is_none() && !has_category && !has_series {
            // An element with no chart content at all: the explicit empty
            // chart keeps the placement and names the source gap as a typed
            // diagnostic (D018 / CE6).
            let owner = non_empty(name).unwrap_or("report-item").to_string();
            self.ledger.diagnostic(
                "decode.chart-empty",
                owner.clone(),
                format!(
                    "chart '{owner}' carries no type, category or series; lowered as an explicit empty chart"
                ),
            );
            let id = self.ids.alloc(name);
            let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame);
            node.style_hints = self.style_hints(child(item, "Style"), name);
            node.chart = Some(v2build::chart_empty());
            return vec![node];
        }
        let Some(kind) = type_text.and_then(rdl_chart_kind) else {
            self.ledger
                .open(
                    "loss.kind.chart",
                    non_empty(name).unwrap_or("report-item").to_string(),
                    format!(
                        "chart '{name}' carries no type the closed set lowers (bar/line/pie); nothing renders without inventing one"
                    ),
                )
                .with_payload(kind_name.unwrap_or_else(|| "no type element".to_string()));
            return Vec::new();
        };
        // The category: the first category group's first group expression
        // reads one plain field (the per-row key the walk buckets by).
        let category_raw = child(item, "CategoryGroups")
            .and_then(|groups| child(groups, "CategoryGroup"))
            .and_then(|group| child(group, "GroupExpressions"))
            .and_then(|exprs| child(exprs, "GroupExpression"))
            .map(text);
        let category =
            category_raw.and_then(|raw| plain_ref(raw.trim().trim_start_matches('='), "Fields!"));
        let Some(category_path) = category.map(str::to_string) else {
            self.ledger
                .open(
                    "loss.kind.chart",
                    non_empty(name).unwrap_or("report-item").to_string(),
                    format!(
                        "chart '{name}' category does not read one plain field; the closed shape buckets by a field value per source row"
                    ),
                )
                .with_payload(category_raw.unwrap_or_default());
            return Vec::new();
        };
        // One series per `<ChartSeries>`: the value aggregates one plain
        // field. Any series the closed shape cannot express keeps the whole
        // chart Open (the def is closed — partial series would invent data).
        let series_els = children(item, "ChartSeries");
        if series_els.is_empty() {
            self.ledger
                .open(
                    "loss.kind.chart",
                    non_empty(name).unwrap_or("report-item").to_string(),
                    format!(
                        "chart '{name}' carries no series; nothing renders without inventing one"
                    ),
                )
                .with_payload("no ChartSeries");
            return Vec::new();
        }
        let mut series: Vec<ChartSeries> = Vec::new();
        for series_el in &series_els {
            let value_raw = child(*series_el, "DataPoints")
                .and_then(|points| child(points, "DataPoint"))
                .and_then(|point| child(point, "DataValues"))
                .and_then(|values| child(values, "DataValue"))
                .and_then(|value| child(value, "Value"))
                .map(text);
            let Some((agg, path)) = value_raw.and_then(rdl_chart_series_value) else {
                self.ledger
                    .open(
                        "loss.kind.chart",
                        non_empty(name).unwrap_or("report-item").to_string(),
                        format!(
                            "chart '{name}' series value does not aggregate one plain field; the closed shape aggregates per category"
                        ),
                    )
                    .with_payload(value_raw.unwrap_or_default());
                return Vec::new();
            };
            series.push(ChartSeries { path, agg });
        }
        // A pie renders one ring: a multi-series source pie is outside the
        // closed shape (the def never drops series silently).
        if kind == ChartKind::Pie && series.len() != 1 {
            self.ledger
                .open(
                    "loss.kind.chart",
                    non_empty(name).unwrap_or("report-item").to_string(),
                    format!(
                        "chart '{name}' is a pie with {} series; a pie renders one ring",
                        series.len()
                    ),
                )
                .with_payload(format!("{} ChartSeries", series.len()));
            return Vec::new();
        }
        // The category/series fields join the catalog like every field
        // reference (their types come from the DataSets when present).
        self.ensure_field(&category_path);
        for s in &series {
            self.ensure_field(&s.path);
        }
        let id = self.ids.alloc(name);
        let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame);
        node.style_hints = self.style_hints(child(item, "Style"), name);
        node.chart = Some(v2build::chart(kind, category_path, series));
        vec![node]
    }

    /// One `<GaugePanel>` item → a gauge leaf (D018 / CE3, docs/FORMAT.md
    /// §Gauge). The closed shape: one `<Gauge>` with a `<GaugeType>`
    /// (Radial → arc, Linear → linear), one `<Scale>` with literal
    /// `<Minimum>`/`<Maximum>`, and one `<Pointer>` whose `<PointerValue>`
    /// reads one plain `=Fields!X.Value`. Anything else — no pointer, a
    /// compound value, several scales/pointers — fails the import loudly (the
    /// gauge cannot be invented).
    fn gauge_panel(&mut self, item: X<'_, '_>, name: &str, cursor: &mut i64) -> Vec<Node> {
        let frame = Self::item_frame(item, cursor);
        let gauge = item
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "Gauge");
        let Some(gauge) = gauge else {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                name,
                format!("gauge panel '{name}' carries no <Gauge>"),
            ));
            return Vec::new();
        };
        let kind = child(gauge, "GaugeType")
            .map(text)
            .map(str::trim)
            .map(|kind| {
                if kind.eq_ignore_ascii_case("Linear") {
                    rpt_core::v2::GaugeKind::Linear
                } else {
                    rpt_core::v2::GaugeKind::Arc
                }
            })
            .unwrap_or(rpt_core::v2::GaugeKind::Arc);
        let scale = gauge
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "Scale");
        let min = scale
            .and_then(|scale| child(scale, "Minimum"))
            .map(text)
            .and_then(|value| value.trim().parse::<f64>().ok())
            .unwrap_or(0.0);
        let max = scale
            .and_then(|scale| child(scale, "Maximum"))
            .map(text)
            .and_then(|value| value.trim().parse::<f64>().ok())
            .unwrap_or(100.0);
        let pointer = gauge
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "PointerValue")
            .map(text)
            .map(str::trim)
            .unwrap_or("");
        if pointer.is_empty() {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                name,
                format!("gauge panel '{name}' carries no pointer value"),
            ));
            return Vec::new();
        }
        let mut refs = Vec::new();
        let value_path = match self.map_expression(pointer, name, &mut refs) {
            Expr::Field(path) => path,
            _ => {
                self.errors.push(ImportError::new(
                    "decode.construct-incomplete",
                    name,
                    format!(
                        "gauge panel '{name}' pointer '{pointer}' does not lower to a field path"
                    ),
                ));
                return Vec::new();
            }
        };
        let id = self.ids.alloc(non_empty(name).unwrap_or("gauge"));
        let mut node = v2build::node(id, NodeKind::Gauge).with_frame(frame);
        node.gauge = Some(rpt_core::v2::GaugeDef {
            kind,
            value_path,
            min,
            max,
            bands: Vec::new(),
            label: None,
        });
        vec![node]
    }

    fn item_frame(item: X<'_, '_>, cursor: &mut i64) -> rpt_core::Frame {
        let left = units::mm_to_um(Self::size_mm(item, "Left"));
        let top = units::mm_to_um(Self::size_mm(item, "Top"));
        let width = units::mm_to_um(Self::size_mm(item, "Width"));
        let height = units::mm_to_um(Self::size_mm(item, "Height"));
        let y = top - *cursor;
        *cursor = top + height;
        frame_um(left, y, width, height)
    }

    fn report_item(
        &mut self,
        item: X<'_, '_>,
        refs: &mut Vec<String>,
        cursor: &mut i64,
    ) -> Vec<Node> {
        let name = attr(item, "Name").unwrap_or("");
        let mut visibility_refs = Vec::new();
        let visibility = self.item_visibility(item, name, &mut visibility_refs);
        if matches!(visibility, ItemVisibility::AlwaysHidden) {
            return Vec::new();
        }
        let guard = match visibility {
            ItemVisibility::Guard(guard) => Some(guard),
            _ => None,
        };
        refs.extend(visibility_refs);
        let mut out = match item.tag_name().name() {
            "Textbox" => {
                let frame = Self::item_frame(item, cursor);
                self.textbox(item, refs, frame)
            }
            "Tablix" => self.tablix(item, name, refs, cursor),
            "Rectangle" => {
                let frame = Self::item_frame(item, cursor);
                let mut local = 0_i64;
                let children = self.report_items(item, refs, &mut local);
                if children.is_empty() {
                    Vec::new()
                } else {
                    vec![framed_section(self.ids.alloc(name), children, frame)]
                }
            }
            "Subreport" => {
                let target = child(item, "ReportName")
                    .map(text)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .unwrap_or(name);
                self.ledger.open(
                    "loss.kind.subreport",
                    non_empty(target).unwrap_or("subreport"),
                    format!(
                        "subreport '{target}' is external (.rdl reference); rendered as a placeholder"
                    ),
                );
                vec![v2build::text(
                    self.ids.alloc(name),
                    format!("[subreport: {target}]"),
                    Self::item_frame(item, cursor),
                )]
            }
            "Image" => {
                // D014 / WP9 (docs/FORMAT.md §Images): the image item lowers
                // to an image node. `Source=Embedded` resolves through the
                // embedded-image registry into `assets[]`; `External`/`Database`
                // sources carry no bytes in the file (a URL or runtime field
                // bytes) — the node is a placement without data (empty
                // box, no row).
                let frame = Self::item_frame(item, cursor);
                let source = child(item, "Source")
                    .map(text)
                    .map(str::trim)
                    .map(str::to_string);
                let value = child(item, "Value")
                    .map(text)
                    .map(str::trim)
                    .map(str::to_string);
                let source = match (source.as_deref(), value.as_deref()) {
                    (Some("Embedded"), Some(name)) => self.embedded_names.get(name).cloned(),
                    _ => None,
                };
                let mut node = v2build::image(self.ids.alloc(name), source, frame);
                node.style_hints = self.style_hints(child(item, "Style"), name);
                vec![node]
            }
            "Chart" => self.chart_item(item, name, cursor),
            "GaugePanel" => self.gauge_panel(item, name, cursor),
            "Map" => {
                // D018 / CE3: an RDL map's spatial data (shapefiles / spatial
                // query results) is host data; the IR `map` node is the adapter
                // contract, but the item carries no lowerable geometry.
                let _ = Self::item_frame(item, cursor);
                self.ledger.out_of_scope(
                    "loss.kind.map",
                    non_empty(name).unwrap_or("map"),
                    out_of_scope::HOST_DATA,
                    format!(
                        "object '{name}' (map): the spatial layers/geometry are host data, not in the report"
                    ),
                );
                Vec::new()
            }
            "Line" => {
                // Dropped kinds still consume the cursor: their box is real
                // geometry the neighbours position against.
                let _ = Self::item_frame(item, cursor);
                self.ledger.open(
                    "loss.geometry.shapes",
                    non_empty(name).unwrap_or("report-item"),
                    format!(
                        "object '{name}' ({}) dropped",
                        item_kind_name(item.tag_name().name())
                    ),
                );
                Vec::new()
            }
            "CustomReportItem" => {
                // D018 / CE3: an RDL custom report item is rendered by a
                // third-party assembly — a foreign runtime by definition.
                let _ = Self::item_frame(item, cursor);
                self.ledger.out_of_scope(
                    "loss.meta.exotic-kind",
                    non_empty(name).unwrap_or("report-item"),
                    out_of_scope::FOREIGN_RUNTIME,
                    format!(
                        "custom report item '{name}' is rendered by a third-party control assembly"
                    ),
                );
                Vec::new()
            }
            other => {
                let _ = Self::item_frame(item, cursor);
                self.errors.push(ImportError::new(
                    "decode.construct-unknown",
                    non_empty(name).unwrap_or(other),
                    format!("object '{name}' (unsupported item '{other}') dropped"),
                ));
                Vec::new()
            }
        };
        // One guard per node the item emitted (a Tablix flattens to one repeat
        // node; a rectangle to one section). The guard is the RDL `Hidden`
        // formula itself (truthy → hidden, D014 / WP7).
        if let Some(script) = guard {
            let guard = script.map(|source| rpt_core::Expr {
                lang: "rhai".to_string(),
                source,
            });
            for node in &mut out {
                node.hide_when = Some(guard.clone());
            }
        }
        out
    }

    /// The visibility of one report item's `Visibility/Hidden` element
    /// (D014 / WP7, docs/FORMAT.md §Visibility). `Hidden=true` is a literal:
    /// the item drops, faithful and without a row. A formula guard lowers to
    /// whole Rhai (hide-when-truthy, no negation — RDL `Hidden` **is** the
    /// suppress condition); a failed lowering keeps the
    /// `loss.cond.suppress` row with the source payload and the unresolved
    /// marker (`expr: null` — the object stays hidden, never always-visible).
    fn item_visibility(
        &mut self,
        item: X<'_, '_>,
        name: &str,
        refs: &mut Vec<String>,
    ) -> ItemVisibility {
        let Some(visibility) = child(item, "Visibility") else {
            return ItemVisibility::Visible;
        };
        let Some(hidden) = child(visibility, "Hidden") else {
            return ItemVisibility::Visible;
        };
        let raw = text(hidden).trim();
        if raw.eq_ignore_ascii_case("true") {
            return ItemVisibility::AlwaysHidden;
        }
        if raw.eq_ignore_ascii_case("false") || raw.is_empty() {
            return ItemVisibility::Visible;
        }
        if !raw.starts_with('=') {
            return ItemVisibility::Visible;
        }
        let source_ref = non_empty(name).unwrap_or("report-item").to_string();
        match self.visibility_script(raw) {
            Ok((script, script_refs)) => {
                // The guard's field usages count for the row-source choice,
                // like any expression on the item.
                refs.extend(script_refs);
                ItemVisibility::Guard(Some(script))
            }
            Err(failure) => {
                match &failure {
                    expr::LowerError::OutOfScope { reason, detail } => {
                        self.ledger.out_of_scope(
                            "loss.kind.foreign",
                            source_ref.clone(),
                            reason,
                            format!("hidden expression '{raw}' of object '{source_ref}': {detail}"),
                        );
                    }
                    expr::LowerError::Open(message) => {
                        self.ledger
                            .open(
                                "loss.cond.suppress",
                                source_ref.clone(),
                                format!(
                                    "conditional visibility on object '{source_ref}' does not lower to Rhai ({message}); the object stays hidden"
                                ),
                            )
                            .with_payload(raw.to_string());
                    }
                }
                ItemVisibility::Guard(None)
            }
        }
    }

    /// The lowered hide-when script of a `Hidden =expr` guard (D014 / WP7,
    /// docs/FORMAT.md §Visibility): RDL `Hidden` is hide-when-true, so the
    /// formula lowers direct — no negation. Aggregates inside register their
    /// `totals[]` entry and roll back on failure; a failed lowering keeps the
    /// `loss.cond.suppress` row (ring-3 goes `loss.kind.foreign`
    /// OutOfScope) and the guard stays unresolved.
    fn visibility_script(&mut self, raw: &str) -> Result<(String, Vec<String>), expr::LowerError> {
        let body = raw.trim().strip_prefix('=').map(str::trim).unwrap_or("");
        if body.is_empty() {
            return Err(expr::LowerError::Open(
                "EMPTY-BODY hidden expression".to_string(),
            ));
        }
        let checkpoint = self.totals.clone();
        let (outcome, host_refs) = {
            let mut host = ExprHost {
                ctx: self,
                refs: Vec::new(),
            };
            let lowered = expr::parser::lower_expression(body, VB_DIALECT, &mut host);
            (
                lowered.map(|script| expr::compiles(&script).then_some(script)),
                host.refs,
            )
        };
        match outcome {
            Ok(Some(script)) => Ok((script, host_refs)),
            Ok(None) => {
                self.totals = checkpoint;
                Err(expr::LowerError::Open(
                    "the lowered script does not compile on the Rhai engine".to_string(),
                ))
            }
            Err(failure) => {
                self.totals = checkpoint;
                Err(failure)
            }
        }
    }

    fn textbox(
        &mut self,
        tb: X<'_, '_>,
        refs: &mut Vec<String>,
        frame: rpt_core::Frame,
    ) -> Vec<Node> {
        let name = attr(tb, "Name").unwrap_or("");
        let base_style = child(tb, "Style");
        // Runs grouped by paragraph: (value, the run's own `<Style>`).
        let mut paragraphs: Vec<Vec<(String, Option<X<'_, '_>>)>> = Vec::new();
        if let Some(paragraphs_el) = child(tb, "Paragraphs") {
            for paragraph in children(paragraphs_el, "Paragraph") {
                let mut runs = Vec::new();
                for run in child(paragraph, "TextRuns")
                    .map(|tr| children(tr, "TextRun"))
                    .unwrap_or_default()
                {
                    let value = child(run, "Value").map(text).unwrap_or("");
                    runs.push((value.to_string(), child(run, "Style")));
                }
                paragraphs.push(runs);
            }
        }
        // D014 / WP9 (docs/FORMAT.md §Runs): a textbox whose paragraphs carry
        // only literal runs lowers to ONE rich text node — the run tree is
        // the content shape, per-run styles ride the closed grammar, and the
        // paragraph breaks become the `"\n"` run markers. A mixed textbox
        // (expression runs) keeps the flatten path with its row.
        let is_rich = !paragraphs.is_empty()
            && paragraphs
                .iter()
                .flatten()
                .all(|(raw, _)| !raw.trim().starts_with('='));
        if is_rich {
            let mut runs: Vec<TextRun> = Vec::new();
            let mut pending_break = false;
            for paragraph in &paragraphs {
                for (raw, style) in paragraph {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if pending_break {
                        pending_break = false;
                        runs.push(TextRun::plain("\n"));
                    }
                    let run_style = self.run_style_for(*style, name);
                    runs.push(match run_style {
                        Some(style) => TextRun::styled(raw.clone(), style),
                        None => TextRun::plain(raw.clone()),
                    });
                }
                pending_break = true;
            }
            if !runs.is_empty() {
                let mut node = v2build::node(self.ids.alloc(name), NodeKind::Text)
                    .with_runs(runs)
                    .with_frame(frame);
                node.style_hints = self.style_hints(base_style, name);
                return vec![node];
            }
        }
        if !paragraphs.is_empty() && !self.rich_text_noted {
            self.rich_text_noted = true;
            self.ledger.open(
                "loss.kind.rich-text",
                non_empty(name).unwrap_or("Paragraphs").to_string(),
                "rich text textboxes with expression runs flatten to a text/field node sequence",
            );
        }
        let mut out = Vec::new();
        for (raw, own_style) in paragraphs.iter().flatten() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let style = own_style.or(base_style);
            out.extend(self.value_nodes(name, trimmed, style, refs, frame.clone()));
        }
        if paragraphs.is_empty()
            && let Some(value) = child(tb, "Value")
        {
            let raw = text(value);
            out.extend(self.value_nodes(name, raw.trim(), base_style, refs, frame));
        }
        out
    }

    /// The closed run-style subset of one run's `<Style>` (D014 / WP9,
    /// docs/FORMAT.md §Runs): font family/size, bold, italic, underline,
    /// color. Children outside the run grammar (alignment, background,
    /// padding, borders) keep their `loss.style.map` rows — the map-era sink
    /// never returns through rich runs.
    fn run_style_for(&mut self, style: Option<X<'_, '_>>, owner: &str) -> Option<RunStyle> {
        let s = style?;
        let mut run_style = RunStyle::default();
        if let Some(v) = child(s, "FontFamily")
            .map(|c| text(c).trim())
            .filter(|v| !v.is_empty())
        {
            run_style.font_family = Some(v.to_string());
        }
        if let Some(mm_value) = child(s, "FontSize").and_then(|v| parse_size_mm(text(v))) {
            run_style.font_size = Some(round1(mm_value * 72.0 / 25.4));
        }
        if child(s, "FontWeight")
            .map(|c| text(c).trim().to_ascii_lowercase())
            .is_some_and(|v| v.contains("bold"))
        {
            run_style.bold = Some(true);
        }
        if child(s, "FontStyle")
            .map(|c| text(c).trim())
            .is_some_and(|v| v.eq_ignore_ascii_case("italic"))
        {
            run_style.italic = Some(true);
        }
        if let Some(v) = child(s, "TextDecoration").map(|c| text(c).trim().to_ascii_lowercase()) {
            match v.as_str() {
                "underline" => run_style.underline = Some(true),
                "line-through" => {
                    self.ledger
                        .open(
                            "loss.kind.rich-text",
                            owner.to_string(),
                            "run strikethrough stays outside the closed run-style grammar",
                        )
                        .with_payload("strikethrough");
                }
                "none" => {}
                other => {
                    if !other.is_empty() {
                        self.note_style_map(
                            "TextDecoration",
                            format!("decoration {other:?} has no run-style token"),
                        );
                    }
                }
            }
        }
        if let Some(v) = child(s, "Color")
            .map(|c| text(c).trim())
            .filter(|v| !v.is_empty())
        {
            run_style.color = Some(v.to_string());
        }
        // Run-style children outside the closed grammar: loud rows (WP6 rule).
        for name in [
            "TextAlign",
            "VerticalAlign",
            "BackgroundColor",
            "BorderStyle",
            "BorderWidth",
            "BorderColor",
            "PaddingTop",
            "PaddingRight",
            "PaddingBottom",
            "PaddingLeft",
            "LineHeight",
            "Direction",
            "WritingMode",
            "Language",
            "NumeralLanguage",
            "NumeralVariant",
            "Calendar",
            "CurrencyLanguage",
            "UnicodeBiDi",
        ] {
            if child(s, name).is_some() {
                self.note_style_map(name, format!("{name} has no run-style token"));
            }
        }
        Some(run_style).filter(|s| !s.is_empty())
    }

    fn value_nodes(
        &mut self,
        name: &str,
        raw: &str,
        style: Option<X<'_, '_>>,
        refs: &mut Vec<String>,
        frame: rpt_core::Frame,
    ) -> Vec<Node> {
        // WP6 Formato: the item's `<Style><Format>` pattern attaches to the
        // bound field (first mapping wins, conflicts stay `Open`).
        let display_format = self.style_format(style, name);
        match self.map_expression(raw, name, refs) {
            Expr::Literal(content) => {
                let mut node = v2build::text(self.ids.alloc(name), content, frame);
                node.style_hints = self.style_hints(style, name);
                vec![node]
            }
            Expr::Field(path) => {
                refs.push(path.clone());
                vec![self.bound_node(name, &path, style, display_format, frame)]
            }
            Expr::Script(script) => vec![self.script_node(name, &script, style, frame)],
            Expr::Total(total_id) => {
                let id = self.ids.alloc(name);
                let mut node = self.display_node(id, name, style, frame);
                node.total_id = Some(total_id);
                vec![node]
            }
            Expr::PageToken(template) => {
                let mut node = v2build::text(self.ids.alloc(name), template, frame);
                node.style_hints = self.style_hints(style, name);
                vec![node]
            }
            Expr::ReportName => vec![self.bound_node(name, "reportName", style, None, frame)],
            Expr::Dropped => Vec::new(),
        }
    }

    fn bound_node(
        &mut self,
        name: &str,
        path: &str,
        style: Option<X<'_, '_>>,
        display_format: Option<rpt_core::FieldFormat>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(name);
        self.attach_format(path, display_format);
        let mut node = v2build::node(id, NodeKind::Field)
            .with_data_field(path)
            .with_frame(frame);
        node.style_hints = self.style_hints(style, name);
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

    /// A script binding: a `field` node whose data source is the lowered
    /// expression (no `fieldPath` next to the script — docs/FORMAT.md).
    fn script_node(
        &mut self,
        name: &str,
        script: &str,
        style: Option<X<'_, '_>>,
        frame: rpt_core::Frame,
    ) -> Node {
        let id = self.ids.alloc(name);
        let mut node = v2build::node(id, NodeKind::Field)
            .with_data_expr(expr::expr_binding(script))
            .with_frame(frame);
        node.style_hints = self.style_hints(style, name);
        node
    }

    /// The ledger row of a lowering failure: ring-3 constructs are
    /// `OutOfScope` (`loss.kind.foreign`); a `Globals!` reference without a
    /// cursor alias keeps the print-state row; otherwise fieldless/compound
    /// keep their family rows — never silent.
    fn expr_failure(&mut self, owner: &str, raw: &str, message: &str, found: &ScannedRefs) {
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
        if message.starts_with("Globals!") {
            self.ledger
                .open(
                    "loss.formula.print-state",
                    owner.to_string(),
                    format!("expression '{raw}' ({message}) dropped by object '{owner}'"),
                )
                .with_payload(raw.to_string());
            return;
        }
        let catalog = if found.fields.is_empty() {
            "loss.formula.fieldless"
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

    /// A total display node: a `field` node with style and frame but **no**
    /// binding (its data source is the `totals[]` entry it belongs to).
    fn display_node(
        &mut self,
        id: rpt_core::NodeId,
        name: &str,
        style: Option<X<'_, '_>>,
        frame: rpt_core::Frame,
    ) -> Node {
        let mut node = v2build::node(id, NodeKind::Field).with_frame(frame);
        node.style_hints = self.style_hints(style, name);
        node
    }

    fn map_expression(&mut self, raw: &str, owner: &str, refs: &mut Vec<String>) -> Expr {
        let expr = raw.trim();
        if !expr.starts_with('=') {
            return Expr::Literal(expr.to_string());
        }
        let body = expr[1..].trim();
        // Quoted string literal: ="Total: " maps to plain text.
        if body.len() >= 2 && body.starts_with('"') && body.ends_with('"') {
            let inner = body[1..body.len() - 1].replace("\"\"", "\"");
            return Expr::Literal(inner);
        }
        if let Some(name) = plain_ref(body, "Fields!") {
            return Expr::Field(self.bind_field(name));
        }
        if let Some(name) = plain_ref(body, "Parameters!") {
            return Expr::Field(self.ensure_parameter(name));
        }
        // Bare globals in running bands stay the page-number template (WP6):
        // `showPageNumbers` is the destination, not a script per band object.
        if let Some(global) = body.strip_prefix("Globals!") {
            match global.trim() {
                "PageNumber" | "OverallPageNumber" => return Expr::PageToken("{page}"),
                "TotalPages" => return Expr::PageToken("{pages}"),
                "ReportName" => return Expr::ReportName,
                _ => {}
            }
        }
        // Whole-formula aggregates (D014 / WP4): `=Fn(Fields!X.Value)` lowers
        // into `totals[]` — the node is a display node, no ledger row. An
        // explicit scope argument (`Sum(…, "Group")`) needs the repeat groups
        // (WP8) and stays Open; aggregates over compound arguments keep their
        // compound rows (WP5 lowers formulas to Rhai).
        if let Some(mapped) = self.map_aggregate(body, owner, raw) {
            return mapped;
        }
        // D014 / WP5: everything else lowers to whole Rhai (VB dialect) and
        // compiles on the engine without evaluating. A failed lowering keeps the
        // Open row (fieldless / compound / print-state) — never silent.
        let found = scan_refs(body);
        let (outcome, host_refs) = {
            let mut host = ExprHost {
                ctx: self,
                refs: Vec::new(),
            };
            let lowered = expr::parser::lower_expression(body, VB_DIALECT, &mut host);
            (
                lowered.map(|script| expr::compiles(&script).then_some(script)),
                host.refs,
            )
        };
        match outcome {
            Ok(Some(script)) => {
                refs.extend(host_refs);
                Expr::Script(script)
            }
            Ok(None) => {
                self.expr_failure(
                    owner,
                    raw,
                    "the lowered script does not compile on the Rhai engine",
                    &found,
                );
                Expr::Dropped
            }
            Err(failure) => {
                self.expr_failure(owner, raw, &failure.reason_message(), &found);
                Expr::Dropped
            }
        }
    }
    /// Whole-formula aggregate detection: `Fn(arg)` with `Fn` in the fixed kind
    /// list and a single plain `Fields!X.Value` argument. Returns `Some(None)`-like
    /// via Option<Option<Expr>>: outer Some = "this is an aggregate", inner =
    /// mapped or not. Non-aggregates return outer None (the caller keeps its
    /// existing classification).
    fn map_aggregate(&mut self, body: &str, owner: &str, raw: &str) -> Option<Expr> {
        let open = body.find('(')?;
        let close = body.rfind(')')?;
        if close < open || close != body.len() - 1 {
            return None;
        }
        let name = body[..open].trim();
        let args = &body[open + 1..close];
        let kind = rdl_aggregate_kind(name)?;
        let mut parts = args.splitn(2, ',');
        let first = parts.next().unwrap_or("").trim();
        let second = parts.next().map(str::trim).filter(|s| !s.is_empty());
        if let Some(scope) = second {
            self.ledger
                .open(
                    "loss.total.summary",
                    owner,
                    format!(
                        "aggregate '{raw}' has an explicit scope ('{scope}') that needs the repeat groups; evaluate it in the data pipeline"
                    ),
                )
                .with_payload(raw.to_string());
            return Some(Expr::Dropped);
        }
        let Some(field) = plain_ref(first, "Fields!") else {
            // Not a plain single-field argument: a compound formula (WP5), not
            // a whole-formula aggregate.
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

    /// RDL/SSRS field names are case-sensitive (MS-RDL Field.Name is a
    /// case-sensitive identifier; SSRS rejects wrong-case `Fields!` references
    /// with "Letters in the names of fields must use the correct case"). The
    /// lookup is therefore exact: an exact declared spelling is kept verbatim,
    /// and a case-mismatched reference stays a usage-declared field instead of
    /// being canonicalized onto a declared column.
    fn ensure_field(&mut self, name: &str) -> String {
        let path = name.trim().to_string();
        if !self.catalog.contains(&path) {
            // A report-scope reference to an undeclared field: the usage
            // declares it (CE2). The declared type comes from the sources when
            // exactly one declares the column; otherwise the unknown type is
            // the string degradation.
            let kind = self
                .sources
                .unique_kind(&path)
                .map(|kind| v2build::legacy_field_type(&kind))
                .unwrap_or(FieldType::String);
            self.catalog.add(path.clone(), kind, None, None);
        }
        path
    }

    /// A parameter used without a declaration (CE2): the usage declares it as
    /// a real catalog entry with its prompt, so the host prompts for it.
    fn ensure_parameter(&mut self, name: &str) -> String {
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

    /// Bind a dataset column: inside a tablix the path carries the loop alias
    /// (`{alias}.{column}`), the FORMAT convention the runtime and the
    /// sample-data generator resolve row-relative. The declared column keeps
    /// its kind and model path (CE2): the field carries `sourceId` and
    /// `modelPath`, and a column the source uses without declaring joins the
    /// source model (string — the unknown type).
    ///
    /// Field resolution is exact (case-sensitive, like SSRS `Fields!` names):
    /// an exact declared column preserves its declared spelling and model path,
    /// while a case-mismatched reference is not mapped onto a declared column —
    /// it joins the source as a usage-declared column under its authored
    /// spelling.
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

    // A tablix maps to at most two body nodes: static rows hoisted into one
    // section and the field-holding rows flattened into one `repeat` (the row
    // stride = the dynamic block height). Cell boxes come from the column
    // widths / row heights; the absolute `Top` becomes the paginator stack
    // shift like every other body item.
    fn tablix(
        &mut self,
        t: X<'_, '_>,
        name: &str,
        refs: &mut Vec<String>,
        cursor: &mut i64,
    ) -> Vec<Node> {
        let left = units::mm_to_um(Self::size_mm(t, "Left"));
        let top = units::mm_to_um(Self::size_mm(t, "Top"));
        let delta_y = top - *cursor;
        let mut table_h = 0_i64;
        let nodes = self.tablix_at(t, name, refs, left, delta_y, &mut table_h);
        // The whole tablix consumes its absolute extent on the body cursor.
        *cursor = top + table_h;
        nodes
    }

    /// The tablix core: `left`/`base_y` place the emitted nodes relative to
    /// the parent content box (body level: `base_y` is the stack delta; nested
    /// inside a cell: the cell-relative origin). `total_out` receives the
    /// table extent (Height element, else the row heights).
    fn tablix_at(
        &mut self,
        t: X<'_, '_>,
        name: &str,
        refs: &mut Vec<String>,
        left: i64,
        base_y: i64,
        total_out: &mut i64,
    ) -> Vec<Node> {
        // WP8: the row-hierarchy groups lower into the repeat's `groups[]`
        // (row_group_defs below). Column-hierarchy groups have no IR
        // equivalent (the keys lower only on the row hierarchy) — they keep
        // their rows.
        if let Some(column_hierarchy) = child(t, "TablixColumnHierarchy")
            && let Some(members) = child(column_hierarchy, "TablixMembers")
        {
            for member in children(members, "TablixMember") {
                self.note_group(member, name);
            }
        }
        if child(t, "TablixCorner").is_some() {
            self.ledger.open(
                "loss.kind.table-cell",
                non_empty(name).unwrap_or("tablix"),
                format!("tablix '{name}': corner cells dropped"),
            );
        }
        let Some(body) = child(t, "TablixBody") else {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                non_empty(name).unwrap_or("tablix"),
                format!("tablix '{name}' has no body cells; dropped"),
            ));
            return Vec::new();
        };
        // Column widths / row heights in µm (determined cell geometry).
        let col_mm: Vec<f64> = child(body, "TablixColumns")
            .map(|cs| children(cs, "TablixColumn"))
            .unwrap_or_default()
            .iter()
            .map(|c| Self::size_mm(*c, "Width"))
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
        let total_w: i64 = col_mm.iter().map(|w| units::mm_to_um(*w)).sum();
        let rows: Vec<X> = child(body, "TablixRows")
            .map(|rs| children(rs, "TablixRow"))
            .unwrap_or_default();
        let row_h: Vec<i64> = rows
            .iter()
            .map(|r| units::mm_to_um(Self::size_mm(*r, "Height")))
            .collect();
        let row_y: Vec<i64> = {
            let mut acc = 0_i64;
            row_h
                .iter()
                .map(|h| {
                    let y = acc;
                    acc += *h;
                    y
                })
                .collect()
        };
        let table_h: i64 = child(t, "Height")
            .and_then(|e| parse_size_mm(text(e)))
            .map(units::mm_to_um)
            .unwrap_or_else(|| row_h.iter().sum());
        *total_out = table_h;

        // Map the cells row by row, splitting static rows from field-holding
        // rows. Dynamic cells position relative to the first dynamic row (the
        // repeat row box); static cells relative to the table top. The rows
        // bind under the loop alias (`{alias}.{column}`, WP4 follow-up): the
        // repeat built below carries the same alias — `sanitize_alias` of the
        // tablix scope — so the row scope resolves them. A nested tablix
        // replaces the prefix while it lowers and restores it after.
        let (collection, alias) = self.tablix_scope(t, name);
        let outer_prefix = self.field_prefix.replace(alias.clone());
        let outer_source = self.field_source.replace(collection.clone());
        let mut hoisted: Vec<Node> = Vec::new();
        let mut dynamic: Vec<Node> = Vec::new();
        let mut first_dyn_y: Option<i64> = None;
        for (i, row) in rows.iter().enumerate() {
            let mut row_refs = Vec::new();
            let mut row_nodes: Vec<Node> = Vec::new();
            for (j, cell) in child(*row, "TablixCells")
                .map(|cells| children(cells, "TablixCell"))
                .unwrap_or_default()
                .iter()
                .enumerate()
            {
                if let Some(contents) = child(*cell, "CellContents") {
                    let col_w = col_mm.get(j).copied().unwrap_or(0.0);
                    let box_ = CellBox {
                        x: col_x.get(j).copied().unwrap_or(0),
                        y: row_y[i],
                        w: units::mm_to_um(col_w),
                        h: row_h[i],
                    };
                    row_nodes.extend(self.cell_contents(contents, name, &box_, &mut row_refs));
                }
            }
            if row_nodes.is_empty() {
                continue;
            }
            if row_refs.is_empty() {
                hoisted.extend(row_nodes);
            } else {
                if first_dyn_y.is_none() {
                    first_dyn_y = Some(row_y[i]);
                }
                let rel = row_y[i] - first_dyn_y.unwrap_or(0);
                for mut node in row_nodes {
                    shift_frame_y(&mut node, rel);
                    dynamic.push(node);
                }
                refs.extend(row_refs);
            }
        }
        self.field_prefix = outer_prefix;
        self.field_source = outer_source;

        if dynamic.is_empty() {
            if hoisted.is_empty() {
                return Vec::new();
            }
            // Static-only tablix → static content: the flow mapping is final
            // (LOSS-MAP loss.band.detail-static, closure flow) — no ledger entry.
            let height = band_height_um(None, &hoisted);
            let id = self.ids.alloc(name);
            return vec![framed_section(
                id,
                hoisted,
                frame_um(left, base_y, total_w, height),
            )];
        }
        let id = self.ids.alloc(name);
        let first_dyn = first_dyn_y.unwrap_or(0);
        let dyn_h: i64 = row_h
            .iter()
            .zip(row_y.iter())
            .filter(|(_, y)| first_dyn_y.is_some_and(|fd| **y >= fd))
            .map(|(h, _)| *h)
            .sum();
        // WP8 (docs/FORMAT.md §Groups): the row-hierarchy groups lower into
        // the tablix repeat's `groups[]` in member nesting order.
        let groups = self.row_group_defs(t, name);
        let node = v2build::node(id, NodeKind::Repeat)
            .with_children(dynamic)
            .with_frame(frame_um(left, base_y + first_dyn, total_w, dyn_h))
            .with_repeat(v2build::repeat(collection, alias, groups, None));
        if hoisted.is_empty() {
            vec![node]
        } else {
            let height = band_height_um(None, &hoisted);
            let hoisted_section = framed_section(
                self.ids.alloc(&format!("{name}-static")),
                hoisted,
                frame_um(left, base_y, total_w, height),
            );
            vec![hoisted_section, node]
        }
    }

    fn cell_contents(
        &mut self,
        contents: X<'_, '_>,
        tablix_name: &str,
        cell: &CellBox,
        row_refs: &mut Vec<String>,
    ) -> Vec<Node> {
        let Some(el) = contents.children().find(|c| c.is_element()) else {
            return Vec::new();
        };
        let frame = |el: X<'_, '_>| {
            // Explicit geometry wins; the cell box fills the gaps.
            let x = cell.x + units::mm_to_um(Self::size_mm(el, "Left"));
            let y = cell.y + units::mm_to_um(Self::size_mm(el, "Top"));
            let w = {
                let explicit = child(el, "Width").and_then(|e| parse_size_mm(text(e)));
                units::mm_to_um(explicit.unwrap_or(cell.w as f64 / 1000.0))
            };
            let h = {
                let explicit = child(el, "Height").and_then(|e| parse_size_mm(text(e)));
                units::mm_to_um(explicit.unwrap_or(cell.h as f64 / 1000.0))
            };
            frame_um(x, y, w, h)
        };
        match el.tag_name().name() {
            "Textbox" => self.textbox(el, row_refs, frame(el)),
            "Rectangle" => {
                let mut local = 0_i64;
                let children = self.report_items(el, row_refs, &mut local);
                if children.is_empty() {
                    Vec::new()
                } else {
                    vec![framed_section(
                        self.ids.alloc(attr(el, "Name").unwrap_or("")),
                        children,
                        frame(el),
                    )]
                }
            }
            "Tablix" => {
                let inner = attr(el, "Name").unwrap_or("");
                // Nested data region → nested repeat: the mapping is final
                // (LOSS-MAP loss.band.detail-static, closure flow) — no ledger entry.
                let left = cell.x + units::mm_to_um(Self::size_mm(el, "Left"));
                let top = cell.y + units::mm_to_um(Self::size_mm(el, "Top"));
                let mut local = 0_i64;
                self.tablix_at(el, inner, row_refs, left, top, &mut local)
            }
            other => {
                let cell_name = attr(el, "Name").unwrap_or("");
                self.ledger.open(
                    "loss.kind.table-cell",
                    format!("{}:{cell_name}", non_empty(tablix_name).unwrap_or("tablix")),
                    format!(
                        "cell content '{cell_name}' ({}) inside tablix '{tablix_name}' dropped",
                        item_kind_name(other)
                    ),
                );
                Vec::new()
            }
        }
    }

    fn note_group(&mut self, member: X<'_, '_>, tablix_name: &str) {
        if let Some(group) = child(member, "Group") {
            let group_name = attr(group, "Name").unwrap_or("unnamed");
            self.ledger.open(
                "loss.group.key",
                format!("{tablix_name}.{group_name}"),
                format!(
                    "tablix '{tablix_name}': column-hierarchy group '{group_name}' has no IR equivalent (keys lower on the row hierarchy only)"
                ),
            );
        }
        if let Some(members) = child(member, "TablixMembers") {
            for sub in children(members, "TablixMember") {
                self.note_group(sub, tablix_name);
            }
        }
    }

    /// The tablix row-hierarchy groups (WP8, docs/FORMAT.md §Groups): every
    /// member `<Group>` lowers when its `GroupExpressions` are plain
    /// `=Fields!X.Value` references (one level per expression, in order);
    /// the member's `SortExpressions` direction maps per level. Members nest
    /// in declaration order = group nesting order.
    fn row_group_defs(&mut self, t: X<'_, '_>, tablix_name: &str) -> Vec<GroupDef> {
        let Some(hierarchy) = child(t, "TablixRowHierarchy") else {
            return Vec::new();
        };
        let Some(members) = child(hierarchy, "TablixMembers") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        self.walk_row_members(&children(members, "TablixMember"), tablix_name, &mut out);
        out
    }

    fn walk_row_members(
        &mut self,
        members: &[X<'_, '_>],
        tablix_name: &str,
        out: &mut Vec<GroupDef>,
    ) {
        for member in members {
            if let Some(group) = child(*member, "Group") {
                let group_name = attr(group, "Name").unwrap_or("unnamed").to_string();
                let exprs = child(group, "GroupExpressions")
                    .map(|ge| children(ge, "GroupExpression"))
                    .unwrap_or_default();
                if exprs.is_empty() {
                    self.ledger.open(
                        "loss.group.key",
                        format!("{tablix_name}.{group_name}"),
                        format!(
                            "tablix '{tablix_name}': group '{group_name}' has no GroupExpressions"
                        ),
                    );
                }
                let sort_dir = member_sort_dir(*member);
                // D018 / CE3: the tablix member's page-break and keep flags are
                // first-class group options.
                let start_new_page = child(*member, "PageBreak")
                    .and_then(|page_break| child(page_break, "BreakLocation"))
                    .map(text)
                    .is_some_and(|location| location.trim() == "Start");
                let keep_together = child(*member, "KeepTogether")
                    .map(text)
                    .is_some_and(|value| value.trim() == "true");
                let repeat_header = child(*member, "RepeatOnNewPage")
                    .map(text)
                    .map(|value| value.trim() != "false")
                    .unwrap_or(true);
                for (index, expr) in exprs.iter().enumerate() {
                    let raw = text(*expr).trim().to_string();
                    match rdl_group_key(&raw) {
                        Some(key_path) => {
                            let id_suffix = if exprs.len() == 1 {
                                group_name.clone()
                            } else {
                                format!("{group_name}-{index}")
                            };
                            out.push(GroupDef {
                                id: crate::totals::sanitize_total_id(&format!(
                                    "{}-{}",
                                    crate::totals::sanitize_total_id(tablix_name),
                                    crate::totals::sanitize_total_id(&id_suffix)
                                )),
                                key_path,
                                period: None,
                                sort_dir: sort_dir.clone(),
                                // The tablix re-prints a spanning group's header
                                // rows by default (SSRS repeat behavior).
                                repeat_header,
                                keep_together: Some(keep_together),
                                visible_groups_per_page: None,
                                start_new_page: Some(start_new_page),
                                union: None,
                                min_height_to_start_new_page: None,
                                reset_page_number: None,
                                header: None,
                                footer: None,
                            });
                        }
                        None => {
                            self.ledger
                                .open(
                                    "loss.group.key",
                                    format!("{tablix_name}.{group_name}"),
                                    format!(
                                        "tablix '{tablix_name}': group '{group_name}' key expression does not lower to a field-value key"
                                    ),
                                )
                                .with_payload(raw);
                        }
                    }
                }
            }
            if let Some(sub) = child(*member, "TablixMembers") {
                self.walk_row_members(&children(sub, "TablixMember"), tablix_name, out);
            }
        }
    }

    /// The (source id, alias) pair a tablix binds (CE2, D019): the explicit
    /// `DataSetName` (declared on demand when the source omits it), else the
    /// single/first declared dataset, else a source declared from the tablix's
    /// own columns. The collection is always a declared `dataSources[]` entry
    /// with a model — never a placeholder.
    ///
    /// RDL dataset names are case-sensitive identifiers (MS-RDL DataSet.Name /
    /// Tablix.DataSetName), so the lookup is exact (`index_of`); a
    /// case-mismatched `DataSetName` is not mapped to a declared dataset and is
    /// declared on demand with its authored spelling instead.
    fn tablix_scope(&mut self, t: X<'_, '_>, name: &str) -> (String, String) {
        let explicit = child(t, "DataSetName")
            .map(text)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                attr(t, "DataSetName")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_string);
        let index = match explicit {
            Some(dataset) => match self.sources.index_of(&dataset) {
                Some(index) => index,
                None => self.sources.declare(
                    &mut self.data_sources,
                    &dataset,
                    "dataset",
                    Some(format!("dataset '{dataset}' referenced by tablix '{name}'")),
                    None,
                ),
            },
            None => match self.sources.first_index() {
                Some(index) => index,
                None => {
                    let hint = format!("{}-rows", non_empty(name).unwrap_or("report"));
                    self.sources.declare(
                        &mut self.data_sources,
                        &hint,
                        "dataset",
                        Some(format!("rows of tablix '{name}'")),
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

    // Page bands become role sections (`pageHeader`/`pageFooter`): the paginator
    // stamps them on every page at their frame position (header at the top of
    // the content box, footer at the bottom). Textboxes map per item with
    // their own frames; page-number tokens flip `showPageNumbers`.
    fn page_band(&mut self, band: Option<X<'_, '_>>, which: Running, out: &mut Vec<Node>) {
        let Some(band) = band else {
            return;
        };
        let Some(items) = child(band, "ReportItems") else {
            return;
        };
        if !items.children().any(|c| c.is_element()) {
            return;
        }
        let mut refs = Vec::new();
        let mut cursor = 0_i64;
        let nodes = self.report_items(band, &mut refs, &mut cursor);
        if nodes.is_empty() {
            return;
        }
        let src_h = child(band, "Height")
            .and_then(|e| parse_size_mm(text(e)))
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

    /// One `loss.style.map` row per distinct source attribute outside the
    /// closed `NodeStyle` struct (WP6): the construct is visible in the
    /// ledger, never silently ignored.
    fn note_style_map(&mut self, attribute: &str, detail: String) {
        if self.style_map_noted.insert(attribute.to_string()) {
            self.ledger.open(
                "loss.style.map",
                attribute,
                format!("{attribute}: {detail}"),
            );
        }
    }

    /// The closed style struct of one RDL `<Style>` (WP6): font, colors,
    /// borders, padding, alignments, line height. Unmapped children keep
    /// `Open` rows; the value never lands in a free map.
    fn style_hints(
        &mut self,
        style: Option<X<'_, '_>>,
        _owner: &str,
    ) -> Option<rpt_core::NodeStyle> {
        let s = style?;
        let mut style = rpt_core::NodeStyle::default();
        if let Some(v) = child(s, "FontFamily")
            .map(|c| text(c).trim())
            .filter(|v| !v.is_empty())
        {
            style.font_family = Some(v.to_string());
        }
        if let Some(mm_value) = child(s, "FontSize").and_then(|v| parse_size_mm(text(v))) {
            style.font_size = Some(round1(mm_value * 72.0 / 25.4));
        }
        if child(s, "FontWeight")
            .map(|c| text(c).trim().to_ascii_lowercase())
            .is_some_and(|v| v.contains("bold"))
        {
            style.bold = Some(true);
        }
        if child(s, "FontStyle")
            .map(|c| text(c).trim())
            .is_some_and(|v| v.eq_ignore_ascii_case("italic"))
        {
            style.italic = Some(true);
        }
        if let Some(v) = child(s, "TextDecoration").map(|c| text(c).trim().to_ascii_lowercase()) {
            match v.as_str() {
                "underline" => style.underline = Some(true),
                "line-through" => style.strike = Some(true),
                "none" => {}
                other => {
                    if !other.is_empty() {
                        self.note_style_map(
                            "TextDecoration",
                            format!("decoration {other:?} has no style token"),
                        );
                    }
                }
            }
        }
        if let Some(v) = child(s, "TextAlign").map(|c| text(c).trim().to_ascii_lowercase()) {
            style.h_align = match v.as_str() {
                "left" => Some(rpt_core::HAlign::Left),
                "center" => Some(rpt_core::HAlign::Center),
                "right" => Some(rpt_core::HAlign::Right),
                "justify" => Some(rpt_core::HAlign::Justify),
                "general" => None,
                other => {
                    self.note_style_map(
                        "TextAlign",
                        format!("alignment {other:?} has no style token"),
                    );
                    None
                }
            };
        }
        if let Some(v) = child(s, "VerticalAlign").map(|c| text(c).trim().to_ascii_lowercase()) {
            style.v_align = match v.as_str() {
                "top" => Some(rpt_core::VAlign::Top),
                "middle" => Some(rpt_core::VAlign::Middle),
                "bottom" => Some(rpt_core::VAlign::Bottom),
                other => {
                    self.note_style_map(
                        "VerticalAlign",
                        format!("alignment {other:?} has no style token"),
                    );
                    None
                }
            };
        }
        if let Some(v) = child(s, "Color")
            .map(|c| text(c).trim())
            .filter(|v| !v.is_empty())
        {
            style.color = Some(v.to_string());
        }
        if let Some(v) = child(s, "BackgroundColor")
            .map(|c| text(c).trim())
            .filter(|v| !v.is_empty())
        {
            style.background = Some(v.to_string());
        }
        // Border per side: `<BorderStyle><Top>Solid</Top>...` + `<BorderWidth>`.
        let mut border_style = |name: &str| -> Option<Option<rpt_core::BorderLineStyle>> {
            child(s, "BorderStyle")
                .and_then(|bs| child(bs, name))
                .map(|c| text(c).trim().to_ascii_lowercase())
                .filter(|v| !v.is_empty() && v != "default")
                .map(|v| match v.as_str() {
                    "none" => None,
                    "solid" => Some(rpt_core::BorderLineStyle::Solid),
                    "dashed" => Some(rpt_core::BorderLineStyle::Dashed),
                    "dotted" => Some(rpt_core::BorderLineStyle::Dotted),
                    "double" => Some(rpt_core::BorderLineStyle::Double),
                    other => {
                        self.note_style_map(
                            "BorderStyle",
                            format!("style {other:?} has no border token"),
                        );
                        Some(rpt_core::BorderLineStyle::Solid)
                    }
                })
        };
        let border_width = |name: &str| -> Option<f64> {
            child(s, "BorderWidth")
                .and_then(|bw| child(bw, name))
                .and_then(|c| parse_size_mm(text(c)))
                .map(|mm| mm * 72.0 / 25.4)
        };
        for (name, slot) in [
            ("Top", &mut style.border_top),
            ("Right", &mut style.border_right),
            ("Bottom", &mut style.border_bottom),
            ("Left", &mut style.border_left),
        ] {
            if let Some(line) = border_style(name) {
                *slot = Some(rpt_core::BorderSide {
                    style: line,
                    color: None,
                    width: border_width(name),
                });
            }
        }
        // Padding per side (mm in the struct).
        let padding_edge =
            |name: &str| -> Option<f64> { child(s, name).and_then(|c| parse_size_mm(text(c))) };
        let has_padding = ["PaddingTop", "PaddingRight", "PaddingBottom", "PaddingLeft"]
            .iter()
            .any(|n| child(s, n).is_some());
        if has_padding {
            style.padding = Some(rpt_core::StylePadding {
                top: padding_edge("PaddingTop"),
                right: padding_edge("PaddingRight"),
                bottom: padding_edge("PaddingBottom"),
                left: padding_edge("PaddingLeft"),
            });
        }
        if let Some(v) = child(s, "LineHeight").and_then(|c| parse_size_mm(text(c))) {
            // RDL LineHeight is a length; the struct carries a ratio of the
            // font size (defaults to 11pt when no font size is declared).
            let size = style.font_size.unwrap_or(11.0);
            style.line_height = Some(round1((v * 72.0 / 25.4) / size * 10.0) / 10.0);
        }
        // Unmapped `<Style>` children: loud `Open` rows (WP6 rule).
        for name in [
            "Direction",
            "WritingMode",
            "Language",
            "NumeralLanguage",
            "NumeralVariant",
            "Calendar",
            "CurrencyLanguage",
            "UnicodeBiDi",
        ] {
            if child(s, name).is_some() {
                self.note_style_map(name, format!("{name} has no style token"));
            }
        }
        style.into_option()
    }

    /// The `<Style><Format>` pattern of one item (WP6 Formato): a recognized
    /// .NET token translates to a closed `FieldFormat`; anything else keeps
    /// the `Open` row and the raw value renders.
    fn style_format(
        &mut self,
        style: Option<X<'_, '_>>,
        owner: &str,
    ) -> Option<rpt_core::FieldFormat> {
        let raw = style
            .and_then(|s| child(s, "Format"))
            .map(|c| text(c).trim().to_string())
            .filter(|v| !v.is_empty())?;
        match crate::pattern::translate_dotnet(&raw) {
            Some(format) => Some(format),
            None => {
                self.ledger
                    .open(
                        "loss.format.patterns",
                        owner.to_string(),
                        format!(
                            "style Format {raw:?} is outside the closed token grammar; the raw value renders"
                        ),
                    )
                    .with_payload(raw.clone());
                None
            }
        }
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

fn item_kind_name(local: &str) -> &'static str {
    match local {
        "Chart" => "chart",
        "GaugePanel" => "gauge panel",
        "Map" => "map",
        "Image" => "image",
        "Line" => "line",
        "CustomReportItem" => "custom report item",
        _ => "unknown",
    }
}

fn system_type(type_name: &str) -> (FieldType, bool) {
    match type_name.trim() {
        "System.Int16" | "System.Int32" | "System.Int64" | "System.UInt16" | "System.UInt32"
        | "System.UInt64" | "System.SByte" | "System.Byte" | "System.Decimal" | "System.Double"
        | "System.Single" => (FieldType::Number, false),
        "System.DateTime" => (FieldType::Date, false),
        "System.Boolean" => (FieldType::Boolean, false),
        "System.String" | "System.Char" | "System.Guid" | "System.Object" => {
            (FieldType::String, false)
        }
        _ => (FieldType::String, true),
    }
}

// roxmltree helpers: local-name matching (RDL default namespace + rd: prefixes).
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

fn text<'a, 'input>(n: X<'a, 'input>) -> &'a str {
    n.text().unwrap_or("")
}

/// The lowering host for SSRS VB expressions (docs/EXPRESSIONS.md §2.5): the
/// `Fields!`/`Parameters!`/`Variables!`/`Globals!` reference syntaxes map onto
/// the cursor.
struct ExprHost<'a> {
    ctx: &'a mut Ctx,
    refs: Vec<String>,
}

impl expr::Host for ExprHost<'_> {
    fn map_ref(
        &mut self,
        at: usize,
        src: &[char],
    ) -> Option<Result<expr::parser::Mapped, expr::LowerError>> {
        let rest: String = src[at..].iter().collect();
        let trimmed = rest.trim_start();
        let skipped = rest.len() - trimmed.len();
        for marker in [
            "Fields!",
            "Parameters!",
            "ReportParameters!",
            "Variables!",
            "Globals!",
            "User!",
        ] {
            let Some(name_part) = trimmed.strip_prefix(marker) else {
                continue;
            };
            let name = until_dot(name_part).trim();
            if name.is_empty() || name.contains('!') {
                continue;
            }
            let mut end = at + skipped + marker.chars().count() + name.chars().count();
            let consumed_value = name_part
                .trim()
                .strip_prefix(name)
                .and_then(|after| after.strip_prefix(".Value"))
                .is_some();
            if consumed_value {
                end += ".Value".chars().count();
            }
            return Some(self.map_collection(marker, name).map(|mut mapped| {
                mapped.end = end;
                mapped
            }));
        }
        None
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

impl ExprHost<'_> {
    fn map_collection(
        &mut self,
        marker: &str,
        name: &str,
    ) -> Result<expr::parser::Mapped, expr::LowerError> {
        match marker {
            "Fields!" => {
                let path = self.ctx.bind_field(name);
                self.refs.push(path.clone());
                Ok(mapped(format!("field(\"{path}\")"), path))
            }
            "Parameters!" | "ReportParameters!" => {
                let path = self.ctx.ensure_parameter(name);
                Ok(mapped(format!("param(\"{name}\")"), path))
            }
            "Variables!" => {
                // D018 / CE3: the usage is the engine call by id — the
                // declaration stays the single evaluation point.
                if !self.ctx.variables.contains_key(name) {
                    return Err(expr::LowerError::Open(format!(
                        "report variable '{name}' is not declared in <Variables>"
                    )));
                }
                let id = crate::totals::sanitize_total_id(name);
                Ok(mapped(format!("variable(\"{id}\")"), String::new()))
            }
            "Globals!" => {
                let script = match name {
                    "PageNumber" | "OverallPageNumber" => "page_number()".to_string(),
                    "TotalPages" => "total_pages()".to_string(),
                    "ReportName" => {
                        self.refs.push("reportName".to_string());
                        "field(\"reportName\")".to_string()
                    }
                    "ExecutionTime" => "now()".to_string(),
                    other => {
                        return Err(expr::LowerError::Open(format!(
                            "Globals!{other} has no cursor alias yet"
                        )));
                    }
                };
                Ok(mapped(script, String::new()))
            }
            _ => Err(expr::LowerError::Open(format!(
                "{marker}{name} has no cursor alias yet (User! is not carried in the IR)"
            ))),
        }
    }
}

fn mapped(script: String, path: String) -> expr::parser::Mapped {
    expr::parser::Mapped {
        script,
        path,
        end: 0,
    }
}

/// A scalar default typed by the declared `FieldType`; unparseable literals
/// keep their `Open` row and no default (the raw value renders).
fn typed_scalar(
    raw: &str,
    kind: FieldType,
    name: &str,
    ledger: &mut crate::LossLedger,
) -> Option<serde_json::Value> {
    match kind {
        FieldType::Number => raw.parse::<f64>().ok().map(|v| {
            serde_json::Number::from_f64(v)
                .map(serde_json::Value::Number)
                .unwrap_or(serde_json::Value::String(raw.to_string()))
        }),
        FieldType::Boolean => raw.parse::<bool>().ok().map(serde_json::Value::Bool),
        FieldType::String | FieldType::Date => Some(serde_json::Value::String(raw.to_string())),
    }
    .or_else(|| {
        ledger
            .open(
                "loss.param.defaults",
                name.to_string(),
                format!("default value {raw:?} does not parse as the declared type; the prompt carries no default"),
            )
            .with_payload(raw.to_string());
        None
    })
}

/// A plain `=Fields!X.Value` group expression: the one shape that lowers to a
/// row-relative key path (`X`). Anything else (expressions, aggregates,
/// parameters) stays `Open` with its payload.
fn rdl_group_key(expr: &str) -> Option<String> {
    let rest = expr.trim().strip_prefix('=')?.trim();
    let rest = rest.strip_prefix("Fields!")?.trim();
    let (name, tail) = rest.split_once('.')?;
    let name = name.trim();
    if name.is_empty() || tail.trim() != "Value" {
        return None;
    }
    Some(name.to_string())
}

/// The first `SortExpression` direction of a tablix member (default ascending
/// — SSRS sorts group instances ascending unless declared otherwise).
fn member_sort_dir(member: X<'_, '_>) -> SortDir {
    let Some(sort) = child(member, "SortExpressions") else {
        return SortDir::Asc;
    };
    let Some(first) = children(sort, "SortExpression").first().copied() else {
        return SortDir::Asc;
    };
    match child(first, "Direction")
        .map(|d| text(d).trim().to_string())
        .as_deref()
    {
        Some("Descending") => SortDir::Desc,
        Some("None") => SortDir::None,
        _ => SortDir::Asc,
    }
}
