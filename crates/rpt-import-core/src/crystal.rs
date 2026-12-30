//! Crystal Reports (rpt-model) → Project IR.
//!
//! Band mapping (D003: bands are not the UX, they are the import input). The
//! import is **positioned** (schema `"1"`): every section/object keeps its
//! twip geometry as a `frame {x, y, width, height}` in mm through
//! `rpt-core::units`; multi-section areas stack their sections inside the band
//! frame.
//! - `ReportHeader`/`ReportFooter` → framed `section` nodes.
//! - `PageHeader`/`PageFooter` → sections with `role: "pageHeader"` /
//!   `"pageFooter"` stamped by the paginator on every page (page-number
//!   specials become `showPageNumbers`; other specials are dropped, reported).
//! - `Detail` → a single `repeat` node whose row stride is the section height
//!   (one iteration per record).
//! - `GroupHeader`/`GroupFooter` and group definitions → dropped, reported.
//! - Charts, cross-tabs, subreports, pictures, lines/boxes, OLAP/map/flash → dropped, reported.

use std::collections::{HashMap, HashSet};

use rpt_core::v2::{
    ChartKind, ChartSeries, Field, GroupDef, GroupPeriod, Node, PageSetup, Role, StyleWhenRule,
    TotalDef,
};
use rpt_core::{
    BorderLineStyle, BorderSide, Expr, FieldFormat, FieldType, HAlign, LineSpacing, Margins, Mm,
    MmSigned, NodeId, NodeKind, NodeStyle, ParagraphIndent, ParagraphStyle, RunStyle, SortDir,
    TextRun, TotalKind, TotalScope, VAlign, units,
};
use rpt_model::{
    Area, AreaSectionKind, BooleanOutputType, CurrencySymbolFormat, DateOrder,
    DateSystemDefaultType, DayFormat, DayOfWeekFormat, FieldKindData, FieldObject, FieldRefKind,
    FieldValueType, MonthFormat, NegativeFormat, PaperOrientation, PrintOptions, Report,
    ReportObject, ReportObjectKind, Section, SpecialFieldType, SummaryOperation, TextObject,
    VerticalAlignment, YearFormat,
};

use crate::expr;
use crate::source::{ColumnMatch, Sources};
use crate::totals::TotalRegistry;
use crate::util::{
    IdAlloc, band_role_section, band_section, content_box_mm, frame_um, framed_section, mm,
    non_empty, page_size, round1,
};
use crate::v2build;
use crate::{ImportError, ImportedProject, LossLedger, out_of_scope};

pub struct CrystalImportOptions {
    pub source_name: String,
    pub decode_notes: Vec<String>,
}

const MAX_SUBREPORT_DEPTH: usize = 8;

/// The main side of one subreport link (WP10 C-correctives, docs/LOSS-MAP.md
/// §4): a plain field path (the nested `{?param}` reads the parent field) or
/// the parent formula's lowered script, inlined at every rewrite point
/// (`{@formula}` links — the same mechanism the formula-reference arm
/// applies). A running-total (`#`) or SQL (`%`) main side never wires.
#[derive(Clone)]
enum MainRef {
    Path(String),
    Script(String),
}

/// One subreport link lowered for the nested import (WP10, docs/LOSS-MAP.md
/// §4): the nested report's `{?param}` references read the parent value that
/// feeds the link, so the inlined subtree resolves the linked value from the
/// parent cursor/data instead of a prompt.
#[derive(Clone)]
struct LinkParam {
    /// The nested parameter name (sans the `?` marker), e.g. `Pm-Command.id`.
    param: String,
    /// The parent side feeding it: a field path (e.g. `Command.id`) or an
    /// inlined parent-formula script.
    main: MainRef,
}

/// The style context an object lowers with: the model font color and the
/// running font, both feeding `style_hints`.
struct StyleContext<'a> {
    font_color: &'a rpt_model::FontColor,
    run_font: Option<&'a rpt_model::Font>,
}

/// One conditional color formula: the object attribute name, its formula body
/// and the style slot it drives.
struct ColorFormula<'a> {
    name: &'a str,
    body: &'a str,
    target: ColorTarget,
}

pub fn import_crystal(
    report: &Report,
    options: &CrystalImportOptions,
) -> Result<ImportedProject, ImportError> {
    import_at_depth(
        report,
        &options.source_name,
        &options.decode_notes,
        0,
        &[],
        true,
        None,
    )
}

fn import_at_depth(
    report: &Report,
    source_name: &str,
    decode_notes: &[String],
    depth: usize,
    links: &[LinkParam],
    top_level: bool,
    parent_page: Option<&PageSetup>,
) -> Result<ImportedProject, ImportError> {
    let mut ledger = LossLedger::new();
    for (i, note) in decode_notes.iter().enumerate() {
        // Reader-stage notes are typed diagnostics: they describe what the
        // decode library did, never a coverage state (D018 / CE4).
        ledger.diagnostic(
            "decode.stage",
            format!("decoder-note-{}", i + 1),
            note.clone(),
        );
    }
    // The database's SQL command text, connections and joins stay with the host
    // (D010); the field catalog is built from the table/column definitions only.
    if !report.database.tables.is_empty() {
        ledger.out_of_scope(
            "loss.data.connections",
            "database",
            out_of_scope::HOST_DATA,
            "SQL command execution, connections and joins stay with the host (declared command text rides inert in dataSources)",
        );
    }

    let mut data_sources = v2build::DataSources::default();
    let catalog = FieldCatalog::build(report, &mut ledger, &mut data_sources);

    // An inline subreport inherits the parent page when it stores no page
    // setup of its own (typed DataSet-era files leave the subdocument's print
    // options at the driver default): its frames are rendered inside the
    // parent sheet, so the parent content box is the correct reference.
    let page = match parent_page {
        Some(parent) if print_options_unset(&report.print_options) => parent.clone(),
        _ => page_setup(&report.print_options),
    };
    let (content_w_mm, content_h_mm) = content_box_mm(&page);

    let mut ctx = Ctx {
        report,
        ledger,
        catalog,
        totals: TotalRegistry::new(),
        asset_index: std::collections::HashMap::new(),
        data_sources,
        content_w_um: units::mm_to_um(content_w_mm),
        content_h_um: units::mm_to_um(content_h_mm),
        page: page.clone(),
        mapping_detail: false,
        mapping_group_level: None,
        style_map_noted: HashSet::new(),
        ids: IdAlloc::default(),
        depth,
        links: links.to_vec(),
        errors: Vec::new(),
    };

    let document_children = ctx.areas();

    let mut document = v2build::node(NodeId::new("root").expect("literal id"), NodeKind::Section)
        .with_frame(frame_um(0, 0, ctx.content_w_um, 0));
    if !document_children.is_empty() {
        document.children = Some(document_children);
    }

    let page_setup = PageSetup {
        running_header: None,
        running_footer: None,
        show_page_numbers: None,
        columns: None,
        grid: None,
        ..page
    };

    let meta = v2build::meta(
        "crystal",
        non_empty(&report.summary_info.title)
            .map(str::to_string)
            .unwrap_or_else(|| source_name.to_string()),
        non_empty(&report.summary_info.subject).map(str::to_string),
    );

    let ledger = ctx.ledger;
    if let Some(first) = ctx.errors.into_iter().next() {
        return Err(first);
    }
    if document.children.is_none() && top_level {
        return Err(ImportError::new(
            "import.empty-body",
            "document",
            "the report body mapped no content; the source carries no printable body",
        ));
    }
    // A nested subreport with no body is reported by the parent as
    // `loss.kind.subreport` (the inlining decision), not as a failure.

    // CE2 (D019): the table sources project into the IR — one model per table
    // (columns and usage-added relation columns included).
    ctx.catalog.sources.finish(&mut ctx.data_sources);
    ctx.catalog
        .sources
        .stamp_model_paths_ci(&mut ctx.catalog.fields);

    let ir = v2build::project(v2build::ProjectParts {
        meta,
        page_setup,
        fields: ctx.catalog.fields,
        document,
        totals: ctx.totals.finish(),
        data_sources: ctx.data_sources.into_vec(),
        variables: Vec::new(),
        decisions: Vec::new(),
    });
    v2build::finish(ir, ledger, source_name)
}

struct Ctx<'a> {
    report: &'a Report,
    ledger: LossLedger,
    catalog: FieldCatalog,
    /// Embedded media (D014 / WP9, docs/FORMAT.md §Images): picture objects
    /// with OLE bytes lower to self-contained `data:` image sources (the same
    /// picture in two placements shares one source string); the ledger never
    /// carries the bytes — only the hash when a row references them.
    asset_index: std::collections::HashMap<String, String>,
    /// Declarative, inert data contract (rpts-v2 §9): the SQL command text the
    /// report declares, never executed (D006/D010).
    data_sources: v2build::DataSources,
    totals: TotalRegistry,
    /// Page content box in µm (frames are relative to it; band width = its width).
    content_w_um: i64,
    content_h_um: i64,
    /// The page setup this report's frames are measured against. An inline
    /// subreport with no stored page setup inherits it from the parent.
    page: PageSetup,
    /// `true` while the detail band maps: summaries placed there keep their
    /// evaluation-time semantics (they print the running value per record) and
    /// stay `Open` instead of lowering to a report-scope total.
    mapping_detail: bool,
    /// `Some(level)` while a group band maps (WP8): a summary placed there
    /// belongs to that group level — the model recovers a summary's scope from
    /// the owning group section (rpt-model `SummaryField::group_index`).
    mapping_group_level: Option<usize>,
    /// Source style attributes outside the closed `NodeStyle` struct already
    /// noted (`loss.style.map`, one row per distinct attribute — WP6).
    style_map_noted: HashSet<String>,
    ids: IdAlloc,
    depth: usize,
    /// Subreport links of the report this context imports (WP10): `?param`
    /// references matching a link read the parent field path (the link's
    /// value flows into the inlined subtree).
    links: Vec<LinkParam>,
    /// Structured failures collected during the walk (D018 / CE4): the import
    /// aborts after the walk and produces nothing.
    errors: Vec<ImportError>,
}

// The positioned frame of a report object: its twip bounding box relative to
// the parent section content box (plus the accumulated section offset for
// multi-section areas).
fn object_frame(bounds: &rpt_model::Rect, y_offset_um: i64) -> rpt_core::Frame {
    let x = units::twip_to_um(f64::from(bounds.left.0));
    let y = units::twip_to_um(f64::from(bounds.top.0)) + y_offset_um;
    let w = units::twip_to_um(f64::from(bounds.width.0));
    let h = units::twip_to_um(f64::from(bounds.height.0));
    frame_um(x, y, w, h)
}

// A section's design height in µm.
fn section_height_um(section: &Section) -> i64 {
    units::twip_to_um(f64::from(section.height.0))
}

// Shape stroke width in points: twips / 20 (1 pt = 20 twips); a zero source
// thickness is the hairline default the style struct carries as 0.75 pt.
fn stroke_width_pt(twips: i32) -> f64 {
    if twips > 0 {
        round1(f64::from(twips) / 20.0)
    } else {
        0.75
    }
}

impl Ctx<'_> {
    /// The group level whose condition field matches a reset key (running
    /// totals and summaries reset on a group change — WP8). Field references
    /// are case-insensitive in Crystal.
    fn group_level_by_key(&self, raw_key: &str) -> Option<usize> {
        let key = self.canonical_root_path(raw_key);
        if key.is_empty() {
            return None;
        }
        self.report.data_definition.groups.iter().position(|g| {
            self.canonical_root_path(&g.condition_field)
                .eq_ignore_ascii_case(&key)
        })
    }

    fn special_type_for(&self, raw: &str) -> Option<SpecialFieldType> {
        let key = normalize_key(raw);
        let from_defs = self
            .report
            .data_definition
            .field_definitions
            .iter()
            .find_map(|def| match &def.kind {
                FieldKindData::Special(s) if normalize_key(&def.name) == key => {
                    Some(s.special_type)
                }
                _ => None,
            });
        from_defs.or_else(|| {
            BUILTIN_SPECIALS
                .iter()
                .find(|(name, _)| normalize_key(name) == key)
                .map(|(_, st)| *st)
        })
    }

    /// The subreport link whose parameter this `?…` reference feeds (WP10):
    /// a linked parameter reads the parent field that feeds it (first link
    /// wins; the match is case-insensitive like every Crystal reference).
    fn link_param_for(&self, raw: &str) -> Option<&LinkParam> {
        let key = normalize_ref(raw);
        let key = key.trim_start_matches('?');
        if key.is_empty() {
            return None;
        }
        self.links
            .iter()
            .find(|link| link.param.trim_start_matches('?').eq_ignore_ascii_case(key))
    }

    /// `true` while a repeat-scoped band maps (detail, group header/footer):
    /// field bindings use the loop alias (`command.name`); outside repeat
    /// scope they use the declared source id / model root (`Command.name`).
    fn in_repeat_scope(&self) -> bool {
        self.mapping_detail || self.mapping_group_level.is_some()
    }

    /// Canonicalize one field reference for the current mapping scope and
    /// ensure its catalog entry exists. Returns the node binding path.
    fn ensure_path(&mut self, raw: &str, field: &FieldObject) -> String {
        let in_repeat = self.in_repeat_scope();
        self.catalog
            .ensure_path(raw, field, &mut self.ledger, in_repeat)
    }

    /// Canonical declared-root form of one Crystal reference (used by totals,
    /// group keys and resetOn, which are resolved against the model root).
    fn canonical_root_path(&self, raw: &str) -> String {
        self.catalog.canonical_root_path(&normalize_ref(raw))
    }

    fn areas(&mut self) -> Vec<Node> {
        let mut out = Vec::new();
        let mut detail_children: Vec<Node> = Vec::new();
        let mut detail_refs: Vec<String> = Vec::new();
        let mut detail_height = 0_i64;

        // WP8 pairing (docs/FORMAT.md §Groups): group header areas appear in
        // level order (outermost first); footers pair by name key — the area
        // name with its Header/Footer token stripped once — falling back to
        // the canonical innermost-first storage order (the rpt-rs reader
        // convention) when the names do not pair cleanly.
        let pairings = self.pair_group_areas();
        let group_count = self.report.data_definition.groups.len();
        // A group lowers when its key is a plain field value or a closed
        // calendar period (PR5): hierarchical/specified-order grouping and
        // periods outside `day|week|month|quarter|year` stay `Open` — the key
        // buckets by more than the IR can execute.
        let lowerable: Vec<bool> = self
            .report
            .data_definition
            .groups
            .iter()
            .map(|g| {
                g.hierarchical.is_empty()
                    && g.hierarchical_options.is_none()
                    && lower_group_period(g.date_condition).is_ok()
            })
            .collect();
        for (level, group) in self.report.data_definition.groups.iter().enumerate() {
            if lowerable[level] {
                continue;
            }
            let reason = if let Err(condition) = lower_group_period(group.date_condition) {
                format!(
                    "period grouping ({condition:?}) does not lower to the closed day|week|month|quarter|year set"
                )
            } else if !group.hierarchical.is_empty() {
                "specified-order grouping does not lower to a field-value key".to_string()
            } else {
                "hierarchical grouping does not lower to a field-value key".to_string()
            };
            self.ledger
                .open(
                    "loss.group.key",
                    format!("group[{level}]"),
                    format!("group {level}: {reason}"),
                )
                .with_payload(group.condition_field.clone());
        }

        // Group bands collected per level: (children, band height in µm).
        let mut header_bands: Vec<Option<(Vec<Node>, i64)>> = vec![None; group_count];
        let mut footer_bands: Vec<Option<(Vec<Node>, i64)>> = vec![None; group_count];
        // The header area's `newPageBefore` flag per level (D018 / CE3).
        let mut header_new_page: Vec<bool> = vec![false; group_count];

        for (area_index, area) in self.report.report_definition.areas.iter().enumerate() {
            if area.format.base.suppress {
                continue;
            }
            match area.kind {
                AreaSectionKind::ReportHeader | AreaSectionKind::ReportFooter => {
                    let mut refs = Vec::new();
                    let (children, height) = self.area_children(area, &mut refs);
                    if !children.is_empty() {
                        let id = self.ids.alloc("section");
                        let role = if matches!(area.kind, AreaSectionKind::ReportHeader) {
                            Role::ReportHeader
                        } else {
                            Role::ReportFooter
                        };
                        out.push(
                            band_section(id, children, height, self.content_w_um).with_role(role),
                        );
                    }
                }
                AreaSectionKind::PageHeader => {
                    self.page_band(area, Running::Header, &mut out);
                }
                AreaSectionKind::PageFooter => {
                    self.page_band(area, Running::Footer, &mut out);
                }
                AreaSectionKind::Detail => {
                    self.mapping_detail = true;
                    for section in area.sections.iter().filter(|s| !s.format.base.suppress) {
                        let mut refs = Vec::new();
                        let offset = detail_height;
                        detail_children.extend(self.section_objects(section, &mut refs, offset));
                        detail_refs.extend(refs);
                        detail_height += section_height_um(section);
                    }
                    self.mapping_detail = false;
                }
                AreaSectionKind::GroupHeader | AreaSectionKind::GroupFooter => {
                    // The band content becomes the paired group's header/footer
                    // (WP8): it prints at the group boundaries the paginator
                    // emits, never as a static body section. An area without a
                    // matching group definition (or an unlowerable group) keeps
                    // its row.
                    let is_header = matches!(area.kind, AreaSectionKind::GroupHeader);
                    let Some(level) = pairings.get(&area_index).copied() else {
                        self.ledger.open(
                            "loss.group.bands",
                            area.name.clone(),
                            format!(
                                "group band '{}' has no matching group definition; dropped",
                                area.name
                            ),
                        );
                        continue;
                    };
                    if !lowerable[level] {
                        continue;
                    }
                    self.mapping_group_level = Some(level);
                    let mut refs = Vec::new();
                    let (children, height) = self.area_children(area, &mut refs);
                    self.mapping_group_level = None;
                    if children.is_empty() {
                        continue;
                    }
                    let slot = if is_header {
                        &mut header_bands[level]
                    } else {
                        &mut footer_bands[level]
                    };
                    if slot.is_some() {
                        // A second band area for the same level: the model
                        // stores multi-section areas as one; two areas pairing
                        // to one level is a source anomaly — keep it visible.
                        self.ledger.open(
                            "loss.group.bands",
                            area.name.clone(),
                            format!(
                                "group band '{}' pairs to level {} which already carries a {} band; dropped",
                                area.name,
                                level + 1,
                                if is_header { "header" } else { "footer" }
                            ),
                        );
                        continue;
                    }
                    *slot = Some((children, height));
                    if is_header {
                        header_new_page[level] = area.format.base.new_page_before;
                    }
                }
                other => {
                    self.ledger.open(
                        "loss.band.unmapped",
                        area.name.clone(),
                        format!("area '{}' ({other:?}) dropped", area.name),
                    );
                }
            }
        }

        let groups = self.build_groups(&mut header_bands, &mut footer_bands, &header_new_page);
        let any_pending_bands = header_bands
            .iter()
            .chain(footer_bands.iter())
            .any(|band| band.is_some());
        // The record selection (D014 / WP11, docs/FORMAT.md §Filters): the
        // report-level boolean lowers into the detail repeat's row filter. It
        // executes per detail row, so its bindings use the repeat scope.
        let record_filter = {
            let was_detail = self.mapping_detail;
            self.mapping_detail = true;
            let filter = self.record_selection_filter();
            self.mapping_detail = was_detail;
            filter
        };

        if !detail_children.is_empty() {
            let (collection, alias) = self.choose_collection(&detail_refs);
            let id = self.ids.alloc("detail");
            let node = v2build::node(id, NodeKind::Repeat)
                .with_children(detail_children)
                .with_frame(frame_um(0, 0, self.content_w_um, detail_height))
                .with_repeat(v2build::repeat(collection, alias, groups, record_filter));
            out.push(node);
        } else if !groups.is_empty() {
            // PR5 (docs/FORMAT.md §Groups): a report with no detail band but
            // group bands is a **group-only repeat** — the repeat iterates the
            // source rows with an empty child list, so the group headers and
            // footers still print at every key change (the runtime paginator,
            // the exporters and the designer all execute that shape). The row
            // stride is 0: there is no detail content.
            let (collection, alias) = self.choose_collection(&[]);
            let id = self.ids.alloc("detail");
            let node = v2build::node(id, NodeKind::Repeat)
                .with_children(Vec::new())
                .with_frame(frame_um(0, 0, self.content_w_um, 0))
                .with_repeat(v2build::repeat(collection, alias, groups, record_filter));
            out.push(node);
        } else if any_pending_bands || record_filter.is_some() {
            // A pending band or a lowered record selection without a repeat
            // cannot attach: every lowered construct keeps a row.
            if record_filter.is_some() {
                self.ledger.open(
                    "loss.filter.expression",
                    "record selection",
                    "record selection lowered but the report has no detail repeat; dropped",
                );
            }
        }

        out
    }

    /// Pair the group areas to the group definitions (area index → level).
    /// Headers map in appearance order (outermost first, capped at the group
    /// count); footers pair by name key, falling back to the innermost-first
    /// reversal when the names do not pair cleanly.
    fn pair_group_areas(&self) -> std::collections::HashMap<usize, usize> {
        let group_count = self.report.data_definition.groups.len();
        let mut map = std::collections::HashMap::new();
        let mut header_keys: Vec<String> = Vec::new();
        let mut header_indices: Vec<usize> = Vec::new();
        let mut footer_entries: Vec<(usize, String)> = Vec::new();
        for (index, area) in self.report.report_definition.areas.iter().enumerate() {
            match area.kind {
                AreaSectionKind::GroupHeader => {
                    header_keys.push(group_area_key(&area.name, "Header"));
                    header_indices.push(index);
                }
                AreaSectionKind::GroupFooter => {
                    footer_entries.push((index, group_area_key(&area.name, "Footer")));
                }
                _ => {}
            }
        }
        for (level, index) in header_indices.iter().enumerate().take(group_count) {
            map.insert(*index, level);
        }
        // Footers by name key (rpt-rs convention), else innermost-first.
        let mut placed: Vec<Option<usize>> = vec![None; group_count];
        let mut all_matched = footer_entries.len() == header_keys.len();
        for (index, key) in &footer_entries {
            match header_keys.iter().position(|k| k == key) {
                Some(level) if level < group_count && placed[level].is_none() => {
                    placed[level] = Some(*index);
                }
                _ => all_matched = false,
            }
        }
        if all_matched && placed.iter().all(Option::is_some) {
            for (level, slot) in placed.iter().enumerate() {
                map.insert(slot.unwrap(), level);
            }
        } else {
            let indices: Vec<usize> = footer_entries.iter().map(|(i, _)| *i).collect();
            for (level, index) in indices.into_iter().rev().enumerate().take(group_count) {
                map.insert(index, level);
            }
        }
        map
    }

    /// The IR groups (WP8): key, sort direction, repeat flag and bands per
    /// level; unmappable sort/options keep their rows. Bands pending
    /// for an unlowerable group stay in the slots and keep their rows.
    fn build_groups(
        &mut self,
        header_bands: &mut [Option<(Vec<Node>, i64)>],
        footer_bands: &mut [Option<(Vec<Node>, i64)>],
        header_new_page: &[bool],
    ) -> Vec<GroupDef> {
        use rpt_model::SortDirection;
        let mut out = Vec::new();
        let groups = &self.report.data_definition.groups;
        for (level, group) in groups.iter().enumerate() {
            if !group.hierarchical.is_empty() || group.hierarchical_options.is_some() {
                continue;
            }
            // PR5 (docs/FORMAT.md §Groups): the closed period set lowers; the
            // unsupported variants keep their row (emitted in `areas`).
            let period = match lower_group_period(group.date_condition) {
                Ok(period) => period,
                Err(_) => continue,
            };
            let normalized_key = normalize_ref(&group.condition_field);
            if let Some(message) = self.catalog.ambiguous_ref(&normalized_key) {
                self.ledger
                    .diagnostic("decode.field-ambiguous", normalized_key.clone(), message);
            }
            let key_path = self.catalog.canonical_root_path(&normalized_key);
            if period.is_some() {
                // A period group needs a date value: the source field's
                // declared type is the import-time gate (a non-date key would
                // bucket by an arbitrary string). A missing declaration is the
                // same defect — never a guessed type.
                match self.catalog.type_of(&key_path) {
                    Some(FieldType::Date) => {}
                    Some(other) => {
                        self.errors.push(ImportError::new(
                            "import.group-period",
                            format!("group[{}]", level + 1),
                            format!(
                                "group {level}: period grouping needs a date key; field '{key_path}' is {other:?}"
                            ),
                        ));
                        continue;
                    }
                    None => {
                        self.errors.push(ImportError::new(
                            "import.group-period",
                            format!("group[{}]", level + 1),
                            format!(
                                "group {level}: period grouping needs a declared date field; '{key_path}' is not in the field catalog"
                            ),
                        ));
                        continue;
                    }
                }
            }
            let sort_dir = match group.sort.direction {
                SortDirection::AscendingOrder => SortDir::Asc,
                SortDirection::DescendingOrder => SortDir::Desc,
                SortDirection::NoSortOrder => SortDir::None,
                rpt_model::SortDirection::TopNOrder | rpt_model::SortDirection::BottomNOrder => {
                    // The Top/Bottom-N order rides the summary-based group sort
                    // (sort.topn): the key order the IR can express stays
                    // unsorted, the row keeps the note.
                    SortDir::None
                }
                rpt_model::SortDirection::Other(_) => {
                    self.ledger.open(
                        "loss.group.sort",
                        format!("group[{}]", level + 1),
                        format!(
                            "group sort direction {} is not mapped; rows keep the data order",
                            group.sort.direction.sdk_name()
                        ),
                    );
                    SortDir::None
                }
            };
            if group.sort.topn.is_some() {
                self.ledger.open(
                    "loss.group.sort",
                    format!("group[{}]", level + 1),
                    "Top-N/Bottom-N group sort is not mapped; rows keep the data order",
                );
            }
            let header = header_bands[level].take().map(|(children, height)| {
                let id = self.ids.alloc(&format!("group{}-header", level + 1));
                band_section(id, children, height, self.content_w_um)
            });
            let footer = footer_bands[level].take().map(|(children, height)| {
                let id = self.ids.alloc(&format!("group{}-footer", level + 1));
                band_section(id, children, height, self.content_w_um)
            });
            out.push(GroupDef {
                id: crate::totals::sanitize_total_id(&format!("group{}", level + 1)),
                key_path,
                period,
                sort_dir,
                repeat_header: group.area_format.repeat_group_header,
                keep_together: Some(group.area_format.keep_group_together),
                visible_groups_per_page: (group.area_format.visible_groups_per_page > 0)
                    .then_some(group.area_format.visible_groups_per_page as u32),
                start_new_page: Some(header_new_page.get(level).copied().unwrap_or(false)),
                union: None,
                min_height_to_start_new_page: None,
                reset_page_number: None,
                header,
                footer,
            });
        }
        out
    }

    // Objects of one area: sections stack (multi-section areas print
    // sequentially), each object frame carries its own twip box plus the
    // accumulated section offset. Returns the nodes and the total height.
    fn area_children(&mut self, area: &Area, refs: &mut Vec<String>) -> (Vec<Node>, i64) {
        let mut out = Vec::new();
        let mut offset = 0_i64;
        for section in area.sections.iter().filter(|s| !s.format.base.suppress) {
            out.extend(self.section_objects(section, refs, offset));
            offset += section_height_um(section);
        }
        (out, offset)
    }

    fn section_objects(
        &mut self,
        section: &Section,
        refs: &mut Vec<String>,
        y_offset_um: i64,
    ) -> Vec<Node> {
        let mut out = Vec::new();
        for object in &section.objects {
            // The suppress guard: `value: true` (no formula) hides the object
            // unconditionally — the object drops, faithful and without a row.
            // A formula overrides the literal value at runtime (rpt-model
            // `Conditioned<T>`), so the formula lowers to the visibility guard
            // (WP7, docs/FORMAT.md §Visibility): whole Rhai, truthy → hidden.
            let suppress_guard: Option<Option<String>> =
                if let Some(formula) = &object.format.suppress.formula {
                    Some(match self.suppress_script(&formula.0, &object.name) {
                        Ok((script, formula_refs)) => {
                            refs.extend(formula_refs);
                            Some(script)
                        }
                        Err(failure) => {
                            self.note_visibility_failure(&object.name, &formula.0, &failure);
                            None
                        }
                    })
                } else if object.format.suppress.value {
                    continue;
                } else {
                    None
                };
            let emitted_from = out.len();
            let frame = object_frame(&object.bounds, y_offset_um);
            match &object.kind {
                ReportObjectKind::Text(text) => {
                    out.extend(self.text_nodes(object, text, refs, frame))
                }
                ReportObjectKind::Picture(picture) => {
                    // D014 / WP9 (docs/FORMAT.md §Images): the placement lowers
                    // to an image node; OLE bytes join `assets[]` (hash-keyed).
                    if let Some(node) = self.picture_node(object, picture, frame) {
                        out.push(node);
                    }
                }
                ReportObjectKind::Field(field) => {
                    if let Some(node) = self.field_object(object, field, refs, frame) {
                        out.push(node);
                    }
                }
                ReportObjectKind::BlobField(blob) => {
                    // D018 / CE3 (docs/FORMAT.md §Images): a blob database
                    // field is an image bound to its data path — the runtime
                    // resolves the bytes per row (HTML and PDF).
                    let path = normalize_ref(&blob.data_source);
                    if path.trim().is_empty() {
                        self.ledger.out_of_scope(
                            "loss.kind.image",
                            object.name.clone(),
                            crate::out_of_scope::HOST_DATA,
                            "blob field without a decoded data source; the host supplies the image bytes",
                        );
                    } else {
                        let id = self.ids.alloc(&object.name);
                        let mut node = v2build::node(id, NodeKind::Image).with_frame(frame);
                        node.image = Some(rpt_core::v2::ImageSpec::bound(path));
                        node.style_hints =
                            self.style_hints(object, &rpt_model::FontColor::default(), None);
                        self.apply_grow(&mut node, object);
                        out.push(node);
                    }
                }
                ReportObjectKind::Map => {
                    // D018 / CE3: the map object's geographic layers are host
                    // data (the decode model exposes a typed marker only); the
                    // IR `map` node is the adapter contract, but the .rpt
                    // carries no layer/region binding to lower.
                    self.ledger.out_of_scope(
                        "loss.meta.exotic-kind",
                        object.name.clone(),
                        crate::out_of_scope::HOST_DATA,
                        "map object: geographic layers are host data and the decode model carries a typed marker only",
                    );
                }
                ReportObjectKind::Flash => {
                    // D018 / CE3: SWF execution needs the Flash runtime.
                    self.ledger.out_of_scope(
                        "loss.meta.exotic-kind",
                        object.name.clone(),
                        crate::out_of_scope::FOREIGN_RUNTIME,
                        "flash object: SWF requires the Flash runtime",
                    );
                }
                ReportObjectKind::OlapGrid => {
                    // D018 / CE3: the OLAP cube is host data; the decode model
                    // exposes a typed marker only.
                    self.ledger.out_of_scope(
                        "loss.meta.exotic-kind",
                        object.name.clone(),
                        crate::out_of_scope::HOST_DATA,
                        "OLAP grid: the cube is host data and the decode model carries a typed marker only",
                    );
                }
                ReportObjectKind::FieldHeading(heading) => {
                    let id = self.ids.alloc(&object.name);
                    let mut node = v2build::text(id, heading.text.clone(), frame);
                    node.style_hints = self.style_hints(object, &heading.font_color, None);
                    self.apply_grow(&mut node, object);
                    out.push(node);
                }
                ReportObjectKind::Subreport(sub) => {
                    match self.subreport_node(
                        &object.name,
                        &sub.subreport_name,
                        &sub.links,
                        frame.clone(),
                    ) {
                        Some(mut node) => {
                            self.apply_grow(&mut node, object);
                            out.push(node)
                        }
                        None => out.push(placeholder_node(
                            &mut self.ids,
                            &object.name,
                            &sub.subreport_name,
                            frame,
                        )),
                    }
                }
                ReportObjectKind::CrossTab(ct) => {
                    match self.crosstab_node(&object.name, ct, &frame, refs) {
                        Some(mut node) => {
                            self.apply_grow(&mut node, object);
                            out.push(node)
                        }
                        None => {
                            self.drop_object(&object.name, &ReportObjectKind::CrossTab(ct.clone()))
                        }
                    }
                }
                ReportObjectKind::Chart(chart) => {
                    match self.chart_node(&object.name, chart, &frame, refs) {
                        Some(mut node) => {
                            self.apply_grow(&mut node, object);
                            out.push(node)
                        }
                        None => {
                            self.drop_object(&object.name, &ReportObjectKind::Chart(chart.clone()))
                        }
                    }
                }
                ReportObjectKind::Line(line) => {
                    // A diagonal line has no bordered-frame representation
                    // (the plan's WP3 closure is line/rect as axis-aligned
                    // borders): keep the Open row with the geometry.
                    let diagonal = frame.width.as_f64() > 0.5 && frame.height.as_f64() > 0.5;
                    if diagonal {
                        self.ledger
                            .open(
                                "loss.geometry.shapes",
                                object.name.clone(),
                                format!(
                                    "object '{}' (line) is diagonal; a bordered frame cannot represent it",
                                    object.name
                                ),
                            )
                            .with_payload(format!("{frame:?}"));
                    } else {
                        out.push(self.line_shape_node(object, &line.shape, frame));
                    }
                }
                ReportObjectKind::Box(shape) => {
                    out.push(self.box_shape_node(object, shape, frame));
                }
                other => {
                    self.drop_object(&object.name, other);
                }
            }
            // One guard per node the object emitted (a rich-text flattening
            // emits several runs; they hide together). The ledger row — when
            // the guard did not lower — jumps to these nodes.
            if let Some(guard) = &suppress_guard {
                let guard = guard.as_ref().map(|source| Expr {
                    lang: "rhai".to_string(),
                    source: source.clone(),
                });
                for node in &mut out[emitted_from..] {
                    node.hide_when = Some(guard.clone());
                }
            }
            // Conditional formats (PR5, docs/FORMAT.md §Conditional styles):
            // the object's `Display_String` formula lowers to the node's value
            // expression; color/style formulas lower to `styleWhen` rules; an
            // unsupported formula keeps its `loss.style.conditional` row.
            self.apply_condition_formulas(object, &mut out[emitted_from..], refs);
        }
        out
    }

    /// A source line lowers to a bordered frame (D014 / WP3 closure for
    /// `loss.geometry.shapes`): a horizontal line is a top border on the
    /// object's frame, a vertical line a left border. The stroke comes from
    /// the source line thickness (twips, 0 = hairline default) and border
    /// color.
    fn line_shape_node(
        &mut self,
        object: &ReportObject,
        shape: &rpt_model::DrawingShape,
        frame: rpt_core::Frame,
    ) -> Node {
        let horizontal = frame.width.as_f64() >= frame.height.as_f64();
        let mut style = self
            .style_hints(object, &rpt_model::FontColor::default(), None)
            .unwrap_or_default();
        let width = stroke_width_pt(shape.line_thickness.0);
        let color = object.border.border_color.as_ref().and_then(css_color);
        let fallback = || BorderSide {
            width: Some(width),
            style: Some(BorderLineStyle::Solid),
            color: color.clone(),
        };
        if horizontal {
            let mut side = style.border_top.take().unwrap_or_else(fallback);
            side.width = Some(width);
            style.border_top = Some(side);
            style.border_right = None;
            style.border_bottom = None;
            style.border_left = None;
        } else {
            let mut side = style.border_left.take().unwrap_or_else(fallback);
            side.width = Some(width);
            style.border_left = Some(side);
            style.border_top = None;
            style.border_right = None;
            style.border_bottom = None;
        }
        self.shape_text_node(object, frame, style)
    }

    /// A source rectangle lowers to the same frame with its four border sides;
    /// a side the source leaves unset takes the shape's stroke.
    fn box_shape_node(
        &mut self,
        object: &ReportObject,
        box_shape: &rpt_model::BoxShape,
        frame: rpt_core::Frame,
    ) -> Node {
        let shape = &box_shape.shape;
        let mut style = self
            .style_hints(object, &rpt_model::FontColor::default(), None)
            .unwrap_or_default();
        let width = stroke_width_pt(shape.line_thickness.0);
        let color = object.border.border_color.as_ref().and_then(css_color);
        for slot in [
            &mut style.border_top,
            &mut style.border_right,
            &mut style.border_bottom,
            &mut style.border_left,
        ] {
            match slot {
                Some(side) => {
                    if side.width.is_none() {
                        side.width = Some(width);
                    }
                    if side.color.is_none() {
                        side.color = color.clone();
                    }
                }
                None => {
                    *slot = Some(BorderSide {
                        width: Some(width),
                        style: Some(BorderLineStyle::Solid),
                        color: color.clone(),
                    });
                }
            }
        }
        // PR3 (docs/FORMAT.md §Layout behavior tokens): a rounded box lowers to
        // the closed corner radius (mm). Crystal stores an ellipse pair; a
        // square ellipse is the closed radius, an elliptical one keeps its
        // Open row with the payload (never a silent snap).
        let corner_w = i64::from(box_shape.corner_ellipse_width.0);
        let corner_h = i64::from(box_shape.corner_ellipse_height.0);
        let mut node = self.shape_text_node(object, frame, style);
        if corner_w > 0 || corner_h > 0 {
            if corner_w == corner_h {
                let hints = node.style_hints.get_or_insert_with(NodeStyle::default);
                hints.corner_radius = Some(round1(twips_to_mm(corner_w)));
            } else {
                self.ledger
                    .open(
                        "loss.geometry.shapes",
                        object.name.clone(),
                        format!(
                            "object '{}' (box) has elliptical corners; the closed radius is square",
                            object.name
                        ),
                    )
                    .with_payload(format!("corner ellipse {corner_w}x{corner_h} twips"))
                    .with_node_ids(vec![node.id.to_string()]);
            }
        }
        node
    }

    fn shape_text_node(
        &mut self,
        object: &ReportObject,
        frame: rpt_core::Frame,
        style: NodeStyle,
    ) -> Node {
        if object.format.can_grow {
            self.note_style_map(
                "canGrow",
                "grow-to-fit has no content height on a drawing shape".to_string(),
            );
        }
        let id = self.ids.alloc(&object.name);
        let mut node = v2build::text(id, String::new(), frame);
        node.style_hints = Some(style);
        node
    }

    // One catalogued entry per dropped object kind, so the per-catalogId metric
    // (docs/LOSS-MAP.md §3) is precise.
    fn drop_object(&mut self, name: &str, kind: &ReportObjectKind) {
        let kind_name = object_kind_name(kind);
        let catalog = match kind {
            ReportObjectKind::Box(_) | ReportObjectKind::Line(_) => "loss.geometry.shapes",
            ReportObjectKind::Chart(_) => "loss.kind.chart",
            ReportObjectKind::CrossTab(_) | ReportObjectKind::OlapGrid => "loss.kind.crosstab",
            _ => "loss.meta.exotic-kind",
        };
        self.ledger.open(
            catalog,
            name.to_string(),
            format!("object '{name}' ({kind_name}) dropped"),
        );
    }

    // -- cross-tabs (D014 / WP10, docs/FORMAT.md §Crosstab) -------------------

    /// A cross-tab → a crosstab leaf (D014 / WP10). The closed shape is
    /// exactly one row key and one column key (both discrete, both plain
    /// field values), exactly one measure the decode can attribute (the
    /// report carries one summary definition, over a database field) and one
    /// aggregation from the total kind list — Crystal's `Count` counts
    /// non-null values while the IR `count` counts rows, so it keeps its
    /// `Open` row like every placed summary. The grand-total levels
    /// drive the optional totals flags (the suppress-grand-total flags are
    /// honored: the flags simply stay off, no row); `showGrid` and the
    /// empty-row/column suppression close into the def, and the grid options
    /// the shape does not execute keep ONE consolidated `Open` row (never
    /// silently ignored).
    fn crosstab_node(
        &mut self,
        object_name: &str,
        ct: &rpt_model::CrossTabObject,
        frame: &rpt_core::Frame,
        refs: &mut Vec<String>,
    ) -> Option<Node> {
        let row_levels: Vec<&rpt_model::CrossTabDimension> = ct
            .rows
            .iter()
            .filter(|d| !d.field_ref.trim().is_empty())
            .collect();
        let col_levels: Vec<&rpt_model::CrossTabDimension> = ct
            .columns
            .iter()
            .filter(|d| !d.field_ref.trim().is_empty())
            .collect();
        let measures = rpt_model::crosstab_measures(self.report);
        let mut open = |reason: String, payload: String| -> Option<Node> {
            self.ledger
                .open("loss.kind.crosstab", object_name.to_string(), reason)
                .with_payload(payload);
            None
        };
        if row_levels.len() != 1 || col_levels.len() != 1 {
            return open(
                format!(
                    "cross-tab with {} row and {} column dimension levels; the closed shape is one per axis",
                    row_levels.len(),
                    col_levels.len()
                ),
                row_levels
                    .iter()
                    .chain(col_levels.iter())
                    .map(|d| d.field_ref.clone())
                    .collect::<Vec<_>>()
                    .join("; "),
            );
        }
        let (row_dim, col_dim) = (row_levels[0], col_levels[0]);
        for (axis, dim) in [("row", row_dim), ("column", col_dim)] {
            if let Some(period) = dim.period {
                return open(
                    format!(
                        "{axis} dimension groups by {period:?} (period bucketing); the closed shape buckets by the plain field value"
                    ),
                    dim.field_ref.clone(),
                );
            }
            if dim.field_ref.starts_with('@') {
                return open(
                    format!(
                        "{axis} dimension is a formula ({ref_name}); the closed shape buckets by a plain field value",
                        ref_name = dim.field_ref
                    ),
                    dim.field_ref.clone(),
                );
            }
        }
        if measures.len() != 1 {
            return open(
                format!(
                    "the decode attributes {} summary definition(s) to every cross-tab; the closed shape needs exactly one measure",
                    measures.len()
                ),
                measures
                    .iter()
                    .map(|m| format!("{}({})", m.operation.sdk_name(), m.field))
                    .collect::<Vec<_>>()
                    .join("; "),
            );
        }
        let measure = &measures[0];
        if !measure.field.contains('.') || measure.field.starts_with('@') {
            return open(
                "the measure does not summarize a database field; the closed shape aggregates a plain field path".to_string(),
                format!("{}({})", measure.operation.sdk_name(), measure.field),
            );
        }
        let Some(agg) = summary_kind(&measure.operation) else {
            return open(
                "the measure operation is outside the total kind list (Count counts non-null values, the IR count counts rows); evaluate it in the data pipeline".to_string(),
                format!("{}({})", measure.operation.sdk_name(), measure.field),
            );
        };
        // Grid options (WP10 D-correctives): `showGrid` and the empty-row/
        // column suppression close into the def (the grid draws the pinned
        // cell border; the suppressions drop all-empty rows/columns after
        // finalize — Crystal semantics). The options the closed shape does
        // not execute keep ONE consolidated row — never one row per
        // option, never a silent divergence: the payload lists every option
        // the matrix renders without. The grand-total suppress flags are
        // honored (the totals flags simply stay off), so they emit nothing.
        let options = &ct.options;
        let mut unexecuted: Vec<String> = Vec::new();
        if options.show_cell_margins {
            unexecuted.push("EnableShowCellMargins".to_string());
        }
        if options.keep_columns_together {
            unexecuted.push("EnableKeepColumnsTogether".to_string());
        }
        if options.repeat_row_labels {
            unexecuted.push("EnableRepeatRowLabels".to_string());
        }
        if row_dim.suppress_label || col_dim.suppress_label {
            unexecuted.push("SuppressLabel".to_string());
        }
        if !ct.grid_format.cells.is_empty() {
            unexecuted.push(format!("RegionFormats({})", ct.grid_format.cells.len()));
        }
        if !unexecuted.is_empty() {
            self.ledger
                .open(
                    "loss.kind.crosstab",
                    object_name.to_string(),
                    "cross-tab grid options the closed shape does not execute; the matrix renders without them",
                )
                .with_payload(unexecuted.join("; "));
        }
        // Grand totals: the empty-field_ref level on each axis carries the
        // totals row/column; the suppress flags remove it (honored — the
        // flags stay off, identical to Crystal).
        let mut totals = None;
        let row_grand = ct.columns.iter().any(|d| d.field_ref.trim().is_empty());
        let col_grand = ct.rows.iter().any(|d| d.field_ref.trim().is_empty());
        let per_row = row_grand && !options.suppress_row_grand_totals;
        let per_column = col_grand && !options.suppress_column_grand_totals;
        if per_row || per_column {
            totals = Some(rpt_core::CrosstabTotals {
                per_row,
                per_column,
            });
        }
        // The dimension fields join the catalog like every reference (their
        // types come from the definitions when present).
        let row_key_path = self
            .catalog
            .canonical_root_path(&normalize_ref(&row_dim.field_ref));
        let col_key_path = self
            .catalog
            .canonical_root_path(&normalize_ref(&col_dim.field_ref));
        let measure_path = self
            .catalog
            .canonical_root_path(&normalize_ref(&measure.field));
        for path in [&row_key_path, &col_key_path] {
            let synthetic = FieldObject {
                data_source: path.clone(),
                ref_kind: FieldRefKind::DatabaseField,
                ..FieldObject::default()
            };
            self.ensure_path(path, &synthetic);
            refs.push(path.clone());
        }
        if !measure_path.is_empty() {
            let synthetic = FieldObject {
                data_source: measure_path.clone(),
                ref_kind: FieldRefKind::DatabaseField,
                ..FieldObject::default()
            };
            self.ensure_path(&measure_path, &synthetic);
            refs.push(measure_path.clone());
        }
        let id = self.ids.alloc(object_name);
        let mut node = v2build::node(id, NodeKind::Crosstab).with_frame(frame.clone());
        node.crosstab = Some(rpt_core::CrosstabDef {
            row_key_path,
            col_key_path,
            measure_path,
            agg,
            totals,
            // WP10 D3: `showGrid` and the empty-row/column suppression
            // close into the def (the runtime draws the pinned grid
            // border / drops the all-empty rows and columns).
            grid: options.show_grid,
            suppress_empty_rows: options.suppress_empty_rows,
            suppress_empty_columns: options.suppress_empty_columns,
            row_keys: Vec::new(),
            col_keys: Vec::new(),
        });
        Some(node)
    }

    // -- charts (D014 / WP10, docs/FORMAT.md §Chart) ---------------------------

    /// A chart object → a chart leaf (D014 / WP10). The closed shape is one
    /// plain-field category ("on change of", discrete, no period bucketing)
    /// and one plain-field value ("show value") whose aggregation the decode
    /// attributes the same way a cross-tab measure is: exactly one summary
    /// definition over that field (Crystal's `Count` keeps the placed-summary
    /// rationale). The visual shape maps from the decoded graph type (bar,
    /// line, pie, doughnut→pie); every other shape (area, 3-D, radar, …)
    /// keeps its `Open` row. Category period bucketing, formula
    /// axes and ambiguous measures stay Open with the payload.
    fn chart_node(
        &mut self,
        object_name: &str,
        chart: &rpt_model::ChartObject,
        frame: &rpt_core::Frame,
        refs: &mut Vec<String>,
    ) -> Option<Node> {
        let kind = match chart.definition.graph_type {
            rpt_model::ChartGraphType::Bar => ChartKind::Bar,
            rpt_model::ChartGraphType::Line => ChartKind::Line,
            rpt_model::ChartGraphType::Pie | rpt_model::ChartGraphType::Doughnut => ChartKind::Pie,
            other => {
                self.ledger
                    .open(
                        "loss.kind.chart",
                        object_name.to_string(),
                        format!(
                            "chart shape '{other:?}' is outside the closed set (bar/line/pie); the shape never widens silently"
                        ),
                    )
                    .with_payload(format!("{other:?}"));
                return None;
            }
        };
        let has_refs = chart
            .category_refs
            .iter()
            .chain(chart.data_refs.iter())
            .any(|r| !r.trim().is_empty());
        if !has_refs {
            // An object with no category and no value reference is the
            // explicit empty chart (D018 / CE6): the placement renders the
            // bare axes and warns `chart.empty`, and a typed diagnostic names
            // the source gap. A graph type outside the closed set keeps its
            // `Open` row above (a declared shape is never silently empty).
            self.ledger.diagnostic(
                "decode.chart-empty",
                object_name.to_string(),
                format!(
                    "chart '{object_name}' binds no category or value field; lowered as an explicit empty chart"
                ),
            );
            let id = self.ids.alloc(object_name);
            let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame.clone());
            node.chart = Some(v2build::chart_empty());
            return Some(node);
        }
        let mut open = |reason: String, payload: String| -> Option<Node> {
            self.ledger
                .open("loss.kind.chart", object_name.to_string(), reason)
                .with_payload(payload);
            None
        };
        let category_refs: Vec<&String> = chart
            .category_refs
            .iter()
            .filter(|r| !r.trim().is_empty())
            .collect();
        if category_refs.len() != 1 {
            return open(
                format!(
                    "chart binds {} category field(s); the closed shape buckets by exactly one",
                    category_refs.len()
                ),
                chart.category_refs.join("; "),
            );
        }
        let category_raw = normalize_ref(category_refs[0]);
        if category_raw.starts_with('@') {
            return open(
                format!(
                    "chart category is a formula ({category_raw}); the closed shape buckets by a plain field value"
                ),
                category_raw.clone(),
            );
        }
        if chart.definition.category_period.is_some() {
            return open(
                "chart category groups by a date period; the closed shape buckets by the plain field value"
                    .to_string(),
                category_raw.clone(),
            );
        }
        let category_path = self.catalog.canonical_root_path(&category_raw);
        let data_refs: Vec<&String> = chart
            .data_refs
            .iter()
            .filter(|r| !r.trim().is_empty())
            .collect();
        if data_refs.len() != 1 {
            return open(
                format!(
                    "chart binds {} value field(s); the closed shape aggregates exactly one",
                    data_refs.len()
                ),
                chart.data_refs.join("; "),
            );
        }
        let measure_raw = normalize_ref(data_refs[0]);
        if measure_raw.starts_with('@') {
            return open(
                format!(
                    "chart value is a formula ({measure_raw}); the closed shape aggregates a plain field path"
                ),
                measure_raw.clone(),
            );
        }
        let measure_path = self.catalog.canonical_root_path(&measure_raw);
        // The measure operation is attributed like a cross-tab measure: the
        // decode can name it only when the report carries exactly one summary
        // definition over the value field (Crystal's `Count` keeps the
        // placed-summary rationale - the SDK counts non-null values).
        let measures = rpt_model::crosstab_measures(self.report);
        let agg = match measures.as_slice() {
            [measure]
                if self
                    .catalog
                    .canonical_root_path(&normalize_ref(&measure.field))
                    == measure_path =>
            {
                match summary_kind(&measure.operation) {
                    Some(agg) => agg,
                    None => {
                        return open(
                            "the chart measure operation is outside the total kind list (Count counts non-null values, the IR count counts rows); evaluate it in the data pipeline".to_string(),
                            format!("{}({})", measure.operation.sdk_name(), measure.field),
                        )
                    }
                }
            }
            _ => {
                return open(
                    format!(
                        "the decode attributes {} summary definition(s) to the chart's value field; the closed shape needs exactly one",
                        measures.len()
                    ),
                    chart.data_refs.join("; "),
                );
            }
        };
        // The category/value fields join the catalog like every reference.
        let synthetic = FieldObject {
            data_source: category_path.clone(),
            ref_kind: FieldRefKind::DatabaseField,
            ..FieldObject::default()
        };
        self.ensure_path(&category_path, &synthetic);
        refs.push(category_path.clone());
        let synthetic = FieldObject {
            data_source: measure_path.clone(),
            ref_kind: FieldRefKind::DatabaseField,
            ..FieldObject::default()
        };
        self.ensure_path(&measure_path, &synthetic);
        refs.push(measure_path.clone());
        let id = self.ids.alloc(object_name);
        let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame.clone());
        node.chart = Some(v2build::chart(
            kind,
            category_path,
            vec![ChartSeries {
                path: measure_path,
                agg,
            }],
        ));
        Some(node)
    }

    // -- subreport links (WP10, docs/LOSS-MAP.md §4) --------------------------

    /// The link context for a nested import (WP10): every link whose main side
    /// is a plain field value and whose parameter name the decode resolved
    /// lowers — the nested report's `{?param}` references read the parent
    /// field path. The reader mirrors the resolved links onto the placeholder
    /// object; hand-built models may carry them on the `Subreport` entry only,
    /// so the entry is the fallback. A link the decode could not wire (no
    /// parameter name, a non-lowering formula, or a running-total/SQL main
    /// side) keeps its `Open` row — never dropped silently. Duplicate
    /// links on one parameter resolve first-wins (`link_param_for`), the
    /// second stays ignored (permanent convention, LOSS-MAP §4).
    fn link_params(
        &mut self,
        object_links: &[rpt_model::SubreportLink],
        subreport_name: &str,
    ) -> Vec<LinkParam> {
        // Snapshot the (param, main) pairs first: the formula lowering below
        // borrows `self` mutably while the source vec may borrow `self.report`.
        let source: Vec<(Option<String>, String)> = if object_links.is_empty() {
            self.report
                .subreports
                .iter()
                .find(|s| s.name == subreport_name)
                .map(|s| {
                    s.links
                        .iter()
                        .map(|l| (l.linked_parameter.clone(), l.main_report_field.clone()))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            object_links
                .iter()
                .map(|l| (l.linked_parameter.clone(), l.main_report_field.clone()))
                .collect()
        };
        let mut out = Vec::new();
        for (linked_parameter, main_raw) in source {
            let main_path = normalize_ref(&main_raw);
            if main_path.is_empty() {
                continue;
            }
            let wired = linked_parameter
                .as_deref()
                .map(str::trim)
                .filter(|param| !param.is_empty())
                .and_then(|param| {
                    if main_path.starts_with('@') {
                        // C-corrective (WP10): a `{@formula}` main side inlines
                        // the parent formula's lowered script at the rewrite
                        // point — the same mechanism the formula-reference arm
                        // applies. The parent formula's field refs already
                        // joined the catalog during this lowering (they emerge
                        // at the parent level); a formula that does not lower
                        // keeps its Open row.
                        self.formula_script(&main_path, 0)
                            .ok()
                            .map(|(script, _)| LinkParam {
                                param: param.to_string(),
                                main: MainRef::Script(script),
                            })
                    } else if main_path.starts_with(['#', '%', '?']) {
                        // A running-total or SQL value lives host-side; a
                        // `?`-chained main never resolves. Not wireable.
                        None
                    } else {
                        Some(LinkParam {
                            param: param.to_string(),
                            main: MainRef::Path(main_path.clone()),
                        })
                    }
                });
            if let Some(link) = wired {
                out.push(link);
            } else if main_path.starts_with(['@', '#', '%']) {
                self.ledger
                    .open(
                        "loss.kind.subreport",
                        subreport_name.to_string(),
                        format!(
                            "link main side '{main_path}' is not a plain field value; the value flow is not wired"
                        ),
                    )
                    .with_payload(main_raw);
            } else {
                self.ledger
                    .open(
                        "loss.kind.subreport",
                        subreport_name.to_string(),
                        "link has no resolvable subreport parameter name; the value flow is not wired",
                    )
                    .with_payload(main_raw);
            }
        }
        out
    }

    // -- images (D014 / WP9, docs/FORMAT.md §Images) -------------------------

    /// The self-contained `data:` source of imported picture bytes (v2 §5.6):
    /// the same picture in two placements shares one source string. The
    /// ledger never carries the bytes.
    fn asset_for(&mut self, bytes: &[u8], media_type: &str) -> String {
        let hash = rpt_core::sha256_hex(bytes);
        if let Some(source) = self.asset_index.get(&hash) {
            return source.clone();
        }
        let source = v2build::data_uri(bytes, media_type);
        self.asset_index.insert(hash, source.clone());
        source
    }

    /// A picture object → an image leaf (docs/FORMAT.md §Images): the OLE
    /// embedding lowers into an asset (a bare DIB reconstructs the BM header
    /// through `rpt_model::PictureObject::to_bmp`); an empty payload is a
    /// placement without data (empty box, no row); a non-image payload
    /// (metafile/object) keeps its `Open` row with the hash as the payload.
    fn picture_node(
        &mut self,
        object: &ReportObject,
        picture: &rpt_model::PictureObject,
        frame: rpt_core::Frame,
    ) -> Option<Node> {
        // A runtime graphic-location formula swaps the picture per row. The
        // documented closure (docs/LOSS-MAP.md §19) is a **data-less
        // placement**: the static bytes (when present) are overridden by the
        // formula, the runtime renders the empty box + warning, and the
        // placement itself carries no ledger row.
        let data_less = picture.location_formula.is_some()
            || object
                .format
                .condition_formulas
                .iter()
                .any(|(name, _)| name == "Graphic_Location");
        // Cropping lives outside the image shape: one row when set.
        for (side, value) in [
            ("cropTop", picture.crop_top.0),
            ("cropBottom", picture.crop_bottom.0),
            ("cropLeft", picture.crop_left.0),
            ("cropRight", picture.crop_right.0),
        ] {
            if value != 0 {
                self.ledger
                    .open(
                        "loss.kind.image",
                        object.name.clone(),
                        "picture cropping stays outside the image shape; the full frame renders",
                    )
                    .with_payload(side.to_string());
            }
        }
        let id = self.ids.alloc(&object.name);
        let mut node = if data_less || picture.data.is_empty() {
            // A placement whose bytes the source does not carry (or whose
            // bytes the runtime formula overrides): the IR represents exactly
            // that (an image box without data).
            v2build::image(id, None, frame)
        } else {
            let mime = picture.image_format().mime_type();
            if !mime.starts_with("image/") {
                let hash = rpt_core::sha256_hex(&picture.data);
                self.ledger
                    .open(
                        "loss.kind.image",
                        object.name.clone(),
                        format!("picture payload is a {mime} object, not an embeddable image"),
                    )
                    .with_payload(hash);
                return None;
            }
            let bytes = picture.to_bmp().map(|cow| cow.into_owned());
            match bytes {
                Some(bytes) => {
                    let source = self.asset_for(&bytes, mime);
                    v2build::image(id, Some(source), frame)
                }
                None => v2build::image(id, None, frame),
            }
        };
        self.apply_grow(&mut node, object);
        Some(node)
    }

    // -- rich runs (D014 / WP9, docs/FORMAT.md §Runs) ------------------------

    /// One run's style overrides over the object font (the closed grammar —
    /// font family/size, bold/italic/underline/strike, color and the mm
    /// character spacing; PR2 closed the Crystal run grammar).
    fn run_style_for(
        &mut self,
        _object: &ReportObject,
        run: &rpt_model::TextRun,
    ) -> Option<RunStyle> {
        let mut style = RunStyle::default();
        if let Some(font) = run.font.as_ref() {
            if !font.name.is_empty() {
                style.font_family = Some(font.name.clone());
            }
            if font.size_pt > 0.0 {
                style.font_size = Some(round1(f64::from(font.size_pt)));
            }
            if font.bold {
                style.bold = Some(true);
            }
            if font.italic {
                style.italic = Some(true);
            }
            if font.underline {
                style.underline = Some(true);
            }
            if font.strikethrough {
                style.strike = Some(true);
            }
        }
        if run.character_spacing.0 != 0 {
            style.letter_spacing = Some(round1(twips_to_mm(i64::from(run.character_spacing.0))));
        }
        Some(style).filter(|s| !s.is_empty())
    }

    /// The IR paragraph object of one source paragraph (PR2, docs/FORMAT.md
    /// §Runs): the line spacing (multiple or exact pitch) and the left/right/
    /// first-line indents, converted from twips. `None` = the paragraph keeps
    /// the node's style (the natural line height, no indent).
    fn paragraph_style_for(&mut self, paragraph: &rpt_model::Paragraph) -> Option<ParagraphStyle> {
        let mut style = ParagraphStyle::default();
        match paragraph.indent.line_spacing.multiple() {
            Some(multiple) if multiple > 0.0 && (multiple - 1.0).abs() > f64::EPSILON => {
                style.line_spacing = Some(LineSpacing {
                    multiple: Some(round1(multiple).max(0.1)),
                    exact: None,
                });
            }
            Some(_) => {}
            None => {
                if let Some(twips) = paragraph.indent.line_spacing.exact_twips() {
                    let exact = round1(twips_to_mm(i64::from(twips)));
                    if exact > 0.0 {
                        style.line_spacing = Some(LineSpacing {
                            multiple: None,
                            exact: Some(mm(exact)),
                        });
                    }
                }
            }
        }
        let left = twips_to_mm(i64::from(paragraph.indent.left_indent.0));
        let right = twips_to_mm(i64::from(paragraph.indent.right_indent.0));
        let first = round1(twips_to_mm(i64::from(paragraph.indent.first_line_indent.0)));
        if left > 0.0 || right > 0.0 || first != 0.0 {
            style.indent = Some(ParagraphIndent {
                left: (left > 0.0).then(|| mm(left)),
                right: (right > 0.0).then(|| mm(right)),
                first_line: (first != 0.0)
                    .then(|| MmSigned::from_f64(first).expect("finite first-line indent")),
            });
        }
        if style.is_empty() { None } else { Some(style) }
    }

    fn field_object(
        &mut self,
        object: &ReportObject,
        field: &FieldObject,
        refs: &mut Vec<String>,
        frame: rpt_core::Frame,
    ) -> Option<Node> {
        let raw = strip_braces(&field.data_source);
        if raw.is_empty() {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                object.name.clone(),
                format!("field object '{}' has an empty data source", object.name),
            ));
            return None;
        }
        if field.ref_kind == FieldRefKind::Special {
            return self.special_object(object, raw, field, frame);
        }
        if field.ref_kind == FieldRefKind::Summary {
            return self.summary_object(object, field, raw, refs, frame);
        }
        if field.ref_kind == FieldRefKind::RunningTotal {
            return self.running_total_object(object, field, raw, refs, frame);
        }
        if field.ref_kind == FieldRefKind::Formula {
            // A formula field (D014 / WP5): the whole body lowers to Rhai and
            // compiles on the engine; the binding carries the script (no
            // fallback fieldPath). Failure keeps the Open row with the source
            // payload and the first-field binding (the pre-WP5 behaviour).
            match self.formula_script(raw, 0) {
                Ok((script, formula_refs)) => {
                    refs.extend(formula_refs);
                    return Some(self.script_node(object, &script, &field.font_color, None, frame));
                }
                Err(error) => {
                    self.note_formula_failure(&object.name, raw, &error, "by object");
                    // An empty-body formula has no content at all: no node,
                    // no invented data field (the decode fallback rule).
                    if matches!(
                        error,
                        expr::LowerError::Open(message) if message.starts_with("EMPTY-BODY")
                    ) {
                        return None;
                    }
                }
            }
        }
        // A linked subreport parameter (WP10): the parent field (or inlined
        // parent-formula script) feeds the inlined subtree — the object binds
        // the parent path, or the script with no fieldPath next to it.
        if let Some(link) = self.link_param_for(raw).cloned() {
            return match link.main {
                MainRef::Path(main_path) => {
                    let path = self.ensure_path(&main_path, field);
                    // The inference refs keep the source-qualified head: the
                    // repeat's collection inference matches declared tables
                    // (WP4 follow-up), never the canonical binding form.
                    refs.push(normalize_ref(&main_path));
                    Some(self.bound_node(
                        object,
                        NodeKind::Field,
                        &path,
                        field.format.as_ref(),
                        StyleContext {
                            font_color: &field.font_color,
                            run_font: None,
                        },
                        frame,
                    ))
                }
                MainRef::Script(script) => {
                    Some(self.script_node(object, &script, &field.font_color, None, frame))
                }
            };
        }
        let path = self.ensure_path(raw, field);
        // Inference refs keep the source-qualified head: the detail repeat's
        // collection inference matches declared tables, never the canonical
        // binding form (WP4 follow-up).
        refs.push(normalize_ref(raw));
        Some(self.bound_node(
            object,
            NodeKind::Field,
            &path,
            field.format.as_ref(),
            StyleContext {
                font_color: &field.font_color,
                run_font: None,
            },
            frame,
        ))
    }

    /// A placed summary (D014 / WP4): when the whole construct is one
    /// catalogued operation over one field it lowers into `totals[]` — the node
    /// becomes a display node with **no binding**, and no ledger row. Anything
    /// outside the fixed kind list (two-field operations, Median/Percentile/…)
    /// or placed inside the detail band keeps its `Open` row with the source
    /// payload.
    fn summary_object(
        &mut self,
        object: &ReportObject,
        field: &FieldObject,
        raw: &str,
        refs: &mut Vec<String>,
        frame: rpt_core::Frame,
    ) -> Option<Node> {
        let path = self.ensure_path(raw, field);
        // Inference refs keep the source-qualified head (see `field_object`).
        refs.push(normalize_ref(raw));
        // A summary inside the detail band prints the running value per
        // record: its evaluation-time semantics have no total yet (WP5 print
        // state), so the row stays Open regardless of the operation.
        if self.mapping_detail {
            self.ledger
                .open(
                    "loss.total.summary",
                    object.name.clone(),
                    "summary placed in the detail band keeps its evaluation-time semantics; evaluate it in the data pipeline",
                )
                .with_payload(raw.to_string());
            return Some(self.bound_node(
                object,
                NodeKind::Field,
                &path,
                field.format.as_ref(),
                StyleContext {
                    font_color: &field.font_color,
                    run_font: None,
                },
                frame,
            ));
        }
        if let Some((kind, field_path)) = self.summary_mapping(field, raw) {
            let node_id = self.ids.alloc(&object.name);
            // The summary's scope rides its placement (the model recovers it
            // from the owning group section): a summary in a group band resets
            // at that group's key — the runtime resolves the instance bucket
            // (WP8, docs/FORMAT.md §Totals §Groups).
            let (scope, reset_on) = match self.mapping_group_level {
                Some(level) => {
                    let group = &self.report.data_definition.groups[level];
                    (
                        TotalScope::Group,
                        Some(self.canonical_root_path(&group.condition_field)),
                    )
                }
                None => (TotalScope::Report, None),
            };
            let scope_part = match &scope {
                TotalScope::Group => format!("group|{}", reset_on.clone().unwrap_or_default()),
                _ => "report".to_string(),
            };
            let shape = format!("{}|{}|{}|", kind.as_str(), field_path, scope_part);
            let total_id = self.totals.ensure(
                &shape,
                Some(&object.name),
                kind,
                &field_path,
                scope,
                reset_on.as_deref(),
            );
            let mut node = self.display_node(node_id, object, &field.font_color, frame);
            node.total_id = Some(total_id);
            return Some(node);
        }
        self.ledger
            .open(
                "loss.total.summary",
                object.name.clone(),
                "aggregate operation outside the total kind list; evaluate it in the data pipeline",
            )
            .with_payload(raw.to_string());
        Some(self.bound_node(
            object,
            NodeKind::Field,
            &path,
            field.format.as_ref(),
            StyleContext {
                font_color: &field.font_color,
                run_font: None,
            },
            frame,
        ))
    }

    /// Resolve a summary's operation + field from the decoded definition when
    /// available (`summary_code` indexes the report's summary definitions),
    /// falling back to the raw `Op ({Table.Field})` source string.
    fn summary_mapping(&self, field: &FieldObject, raw: &str) -> Option<(TotalKind, String)> {
        if let Some(code) = field.summary_code {
            let defs: Vec<_> = self.report.data_definition.summary_fields().collect();
            if let Some((_, def)) = defs.get(usize::from(code)) {
                let field_path = normalize_ref(&def.summarized_field);
                if !field_path.is_empty()
                    && def.secondary_summarized_field.trim().is_empty()
                    && let Some(kind) = summary_kind(&def.operation)
                {
                    return Some((kind, self.canonical_root_path(&field_path)));
                }
                return None;
            }
        }
        parse_summary_raw(raw)
            .map(|(kind, field_path)| (kind, self.catalog.canonical_root_path(&field_path)))
    }

    /// The lowered Rhai script of one Crystal formula (D014 / WP5): the body
    /// of the named formula definition, compiled on the engine without
    /// evaluating. `Err(reason)` = the formula does not lower (unknown
    /// function, no alias yet, compile failure) — the caller keeps its Open
    /// row with the source payload. On failure the totals registry is rolled
    /// back (no orphan aggregates from a half-lowered formula).
    fn formula_script(
        &mut self,
        formula_name: &str,
        depth: usize,
    ) -> Result<(String, Vec<String>), expr::LowerError> {
        let key = normalize_key(formula_name.trim_start_matches('@'));
        let Some((body, basic)) = self
            .report
            .data_definition
            .field_definitions
            .iter()
            .find_map(|def| match &def.kind {
                FieldKindData::Formula(formula) if normalize_key(&def.name) == key => Some((
                    formula.text.0.clone(),
                    formula.syntax == rpt_model::FormulaSyntax::Basic,
                )),
                _ => None,
            })
        else {
            return Err(expr::LowerError::Open(format!(
                "formula '{formula_name}' has no decoded definition"
            )));
        };
        if body.trim().is_empty() {
            return Err(expr::LowerError::Open(format!(
                "EMPTY-BODY formula '{formula_name}'"
            )));
        }
        let checkpoint = self.totals.clone();
        let (lowered, refs) = {
            let mut host = CrystalHost {
                ctx: self,
                depth,
                refs: Vec::new(),
            };
            let lowered = expr::parser::lower_crystal(&body, basic, &mut host);
            (lowered, host.refs)
        };
        let (script, refs) = match lowered {
            Ok(script) => (script, refs),
            Err(err) => {
                self.totals = checkpoint;
                return Err(err);
            }
        };
        if !expr::compiles(&script) {
            self.totals = checkpoint;
            return Err(expr::LowerError::Open(
                "the lowered script does not compile on the Rhai engine".to_string(),
            ));
        }
        Ok((script, refs))
    }

    /// The ledger row for a formula that does not lower: ring-3 constructs
    /// carry their OutOfScope reason (`loss.kind.foreign`), ring-2 holes stay
    /// Open with the source payload, and an empty body is a decode fallback.
    fn note_formula_failure(
        &mut self,
        object_name: &str,
        raw: &str,
        error: &expr::LowerError,
        context: &str,
    ) {
        if let expr::LowerError::Open(message) = error
            && message.starts_with("EMPTY-BODY")
        {
            self.errors.push(ImportError::new(
                "decode.construct-incomplete",
                object_name.to_string(),
                format!("formula '{raw}' {context} has an empty body"),
            ));
            return;
        }
        match error {
            expr::LowerError::OutOfScope { reason, detail } => {
                self.ledger.out_of_scope(
                    "loss.kind.foreign",
                    object_name.to_string(),
                    reason,
                    format!("'{raw}' {context}: {detail}"),
                );
            }
            expr::LowerError::Open(message) => {
                self.ledger
                    .open(
                        "loss.formula.text-first-field",
                        object_name.to_string(),
                        format!(
                            "formula '{raw}' {context} does not lower to Rhai ({message}); the first field reference binds"
                        ),
                    )
                    .with_payload(raw.to_string());
            }
        }
    }

    /// The lowered Rhai script of one object's suppress formula (D014 / WP7,
    /// docs/FORMAT.md §Visibility): the formula **is** the hide-when condition
    /// (truthy → hidden), so it lowers direct — no IR-side negation — and a
    /// statement-based formula keeps working. Crystal syntax (the
    /// `ObjectFormat` slot carries no syntax flag); aggregates inside register
    /// their `totals[]` entry and roll back on failure, like any formula.
    fn suppress_script(
        &mut self,
        raw: &str,
        owner: &str,
    ) -> Result<(String, Vec<String>), expr::LowerError> {
        self.inline_script(raw, owner)
    }

    /// Lowers one inline Crystal formula body (a suppress formula or a
    /// conditional-format formula) to Rhai. `owner` names the construct in the
    /// empty-body error; aggregates roll back on failure.
    fn inline_script(
        &mut self,
        raw: &str,
        owner: &str,
    ) -> Result<(String, Vec<String>), expr::LowerError> {
        if raw.trim().is_empty() {
            return Err(expr::LowerError::Open(format!(
                "EMPTY-BODY suppress formula of object '{owner}'"
            )));
        }
        let checkpoint = self.totals.clone();
        let (lowered, refs) = {
            let mut host = CrystalHost {
                ctx: self,
                depth: 0,
                refs: Vec::new(),
            };
            let lowered = expr::parser::lower_crystal(raw, false, &mut host);
            (lowered, host.refs)
        };
        match lowered {
            Ok(script) if expr::compiles(&script) => Ok((script, refs)),
            Ok(_) => {
                self.totals = checkpoint;
                Err(expr::LowerError::Open(
                    "the lowered script does not compile on the Rhai engine".to_string(),
                ))
            }
            Err(err) => {
                self.totals = checkpoint;
                Err(err)
            }
        }
    }

    /// The ledger row for a suppress formula that does not lower (D014 / WP7):
    /// ring-3 constructs carry their OutOfScope reason (`loss.kind.foreign`),
    /// ring-2 holes stay `Open` on `loss.cond.suppress` with the source
    /// payload. The object keeps its `expr: None` visibility marker — hidden,
    /// never the killed always-visible sink.
    fn note_visibility_failure(&mut self, owner: &str, raw: &str, error: &expr::LowerError) {
        match error {
            expr::LowerError::OutOfScope { reason, detail } => {
                self.ledger.out_of_scope(
                    "loss.kind.foreign",
                    owner.to_string(),
                    reason,
                    format!("suppress formula '{raw}' of object '{owner}': {detail}"),
                );
            }
            expr::LowerError::Open(message) => {
                self.ledger
                    .open(
                        "loss.cond.suppress",
                        owner.to_string(),
                        format!(
                            "suppress formula '{raw}' of object '{owner}' does not lower to Rhai ({message}); the object stays hidden"
                        ),
                    )
                    .with_payload(raw.to_string());
            }
        }
    }

    /// The report's record selection (D014 / WP11, docs/FORMAT.md §Filters):
    /// the boolean condition that filters individual detail records lowers
    /// direct into the detail repeat's row filter (truthy keeps the row — the
    /// source condition **is** the keep condition). Crystal syntax (the
    /// `DataDefinition` slot carries no syntax flag); aggregates inside
    /// register their `totals[]` entry and roll back on failure. A formula
    /// that does not lower keeps the `loss.filter.expression` Open row
    /// with the payload — the repeat renders the full collection, never a
    /// truncated condition.
    fn record_selection_filter(&mut self) -> Option<rpt_core::Expr> {
        let raw = self
            .report
            .data_definition
            .record_selection
            .as_ref()
            .map(|f| f.0.clone())?;
        if raw.trim().is_empty() {
            return None;
        }
        let checkpoint = self.totals.clone();
        let lowered = {
            let mut host = CrystalHost {
                ctx: self,
                depth: 0,
                refs: Vec::new(),
            };
            expr::parser::lower_crystal(&raw, false, &mut host)
        };
        match lowered {
            Ok(script) if expr::compiles(&script) => Some(expr::expr_binding(&script)),
            Ok(_) => {
                self.totals = checkpoint;
                self.ledger
                    .open(
                        "loss.filter.expression",
                        "record selection",
                        "record selection formula does not lower to a compiling script; the repeat renders the full collection",
                    )
                    .with_payload(raw);
                None
            }
            Err(err) => {
                self.totals = checkpoint;
                match err {
                    expr::LowerError::OutOfScope { reason, detail } => {
                        self.ledger.out_of_scope(
                            "loss.kind.foreign",
                            "record selection",
                            reason,
                            format!("record selection '{raw}': {detail}"),
                        );
                    }
                    expr::LowerError::Open(message) => {
                        self.ledger
                            .open(
                                "loss.filter.expression",
                                "record selection",
                                format!(
                                    "record selection formula does not lower to Rhai ({message}); the repeat renders the full collection"
                                ),
                            )
                            .with_payload(raw);
                    }
                }
                None
            }
        }
    }

    /// A script binding: a `field` node whose data source is the lowered
    /// formula (no `fieldPath` next to the script — docs/FORMAT.md).
    fn script_node(
        &mut self,
        object: &ReportObject,
        script: &str,
        font_color: &rpt_model::FontColor,
        run_font: Option<&rpt_model::Font>,
        frame: rpt_core::Frame,
    ) -> Node {
        let node_id = self.ids.alloc(&object.name);
        let mut node = v2build::node(node_id, NodeKind::Field)
            .with_data_expr(expr::expr_binding(script))
            .with_frame(frame);
        node.style_hints = self.style_hints(object, font_color, run_font);
        self.apply_grow(&mut node, object);
        node
    }

    /// The report-scope running-total shape of a `#{name}` running total, when
    /// its definition is decodable and never-reset/unconditioned (WP4 rules).
    fn running_total_shape(&self, name: &str) -> Option<(TotalKind, String)> {
        let def = self
            .report
            .data_definition
            .field_definitions
            .iter()
            .find_map(|d| match &d.kind {
                FieldKindData::RunningTotal(rt)
                    if normalize_key(&d.name) == normalize_key(name) =>
                {
                    Some(rt.clone())
                }
                _ => None,
            })?;
        let field_path = normalize_ref(&def.summarized_field);
        if def.operation == SummaryOperation::Sum
            && def.evaluation == rpt_model::EvaluationConditionType::NoCondition
            && def.reset == rpt_model::ResetConditionType::NoCondition
            && !field_path.is_empty()
        {
            return Some((
                TotalKind::RunningValue,
                self.catalog.canonical_root_path(&field_path),
            ));
        }
        None
    }

    /// A running total (D014 / WP4): a never-reset, unconditioned `Sum`
    /// running total lowers into `totals[]` as `runningValue` (the node is a
    /// display node, no binding — today it bound silently to the `#{name}`
    /// catalog field). Any other operation/reset/evaluation keeps its source
    /// semantics and stays `Open`, loudly.
    fn running_total_object(
        &mut self,
        object: &ReportObject,
        field: &FieldObject,
        raw: &str,
        refs: &mut Vec<String>,
        frame: rpt_core::Frame,
    ) -> Option<Node> {
        let name = normalize_ref(raw);
        let name = name.trim_start_matches('#').trim();
        let def = self
            .report
            .data_definition
            .field_definitions
            .iter()
            .find_map(|d| match &d.kind {
                FieldKindData::RunningTotal(rt)
                    if normalize_key(&d.name) == normalize_key(name) =>
                {
                    Some(rt.clone())
                }
                _ => None,
            });
        if let Some(def) = def {
            let field_path = self.canonical_root_path(&def.summarized_field);
            if def.operation == SummaryOperation::Sum
                && def.evaluation == rpt_model::EvaluationConditionType::NoCondition
                && def.reset == rpt_model::ResetConditionType::NoCondition
                && !field_path.is_empty()
            {
                self.ensure_path(&field_path, field);
                // Inference refs keep the source-qualified head (see above).
                refs.push(field_path.clone());
                let node_id = self.ids.alloc(&object.name);
                let shape = format!("runningValue|{}|report|", field_path);
                let total_id = self.totals.ensure(
                    &shape,
                    Some(&object.name),
                    TotalKind::RunningValue,
                    &field_path,
                    TotalScope::Report,
                    None,
                );
                let mut node = self.display_node(node_id, object, &field.font_color, frame);
                node.total_id = Some(total_id);
                return Some(node);
            }
            // WP8 (docs/FORMAT.md §Totals §Groups): a running total that resets
            // on a group's key change lowers as a running kind under group
            // scope — the runtime keeps the per-instance accumulator.
            if def.operation == SummaryOperation::Sum
                && def.evaluation == rpt_model::EvaluationConditionType::NoCondition
                && def.reset == rpt_model::ResetConditionType::OnChangeOfField
                && !field_path.is_empty()
                && let Some(reset_on) = self.group_level_by_key(&def.on_change_field).map(|level| {
                    self.canonical_root_path(
                        &self.report.data_definition.groups[level].condition_field,
                    )
                })
            {
                self.ensure_path(&field_path, field);
                // Inference refs keep the source-qualified head (see above).
                refs.push(field_path.clone());
                let node_id = self.ids.alloc(&object.name);
                let shape = format!("runningValue|{}|group|{reset_on}|", field_path);
                let total_id = self.totals.ensure(
                    &shape,
                    Some(&object.name),
                    TotalKind::RunningValue,
                    &field_path,
                    TotalScope::Group,
                    Some(&reset_on),
                );
                let mut node = self.display_node(node_id, object, &field.font_color, frame);
                node.total_id = Some(total_id);
                return Some(node);
            }
            self.ledger
                .open(
                    "loss.total.summary",
                    object.name.clone(),
                    format!(
                        "running total '{}' (operation {}, reset {}, evaluation {}) not mapped to a total; evaluate it in the data pipeline",
                        name,
                        def.operation.sdk_name(),
                        def.reset.sdk_name(),
                        def.evaluation.sdk_name()
                    ),
                )
                .with_payload(raw.to_string());
        } else {
            self.ledger
                .open(
                    "loss.total.summary",
                    object.name.clone(),
                    "running total without a decoded definition; evaluate it in the data pipeline",
                )
                .with_payload(raw.to_string());
        }
        let path = self.ensure_path(raw, field);
        refs.push(path.clone());
        Some(self.bound_node(
            object,
            NodeKind::Field,
            &path,
            field.format.as_ref(),
            StyleContext {
                font_color: &field.font_color,
                run_font: None,
            },
            frame,
        ))
    }

    /// A total display node: a `field` node with style and frame but **no**
    /// binding (its data source is the `totals[]` entry it belongs to).
    fn display_node(
        &mut self,
        node_id: NodeId,
        object: &ReportObject,
        font_color: &rpt_model::FontColor,
        frame: rpt_core::Frame,
    ) -> Node {
        let mut node = v2build::node(node_id, NodeKind::Field).with_frame(frame);
        node.style_hints = self.style_hints(object, font_color, None);
        self.apply_grow(&mut node, object);
        node
    }

    fn special_object(
        &mut self,
        object: &ReportObject,
        raw: &str,
        field: &FieldObject,
        frame: rpt_core::Frame,
    ) -> Option<Node> {
        let special = self.special_type_for(raw);
        if let Some(template) = special.and_then(page_number_template) {
            // WP6 Pagina: a page-number special becomes a `{page}`/`{pages}`
            // template text node (running band or body alike) — the runtime
            // cursor renders it. The bool sink is dead.
            return Some(self.page_token_node(object, &field.font_color, template, frame));
        }
        // Print-state and document-property fields (D014 / WP5): cursor
        // aliases — the field node carries the script binding.
        if let Some(alias) = special.and_then(special_alias) {
            return Some(self.script_node(object, alias, &field.font_color, None, frame));
        }
        self.ledger
            .open(
                "loss.formula.print-state",
                object.name.clone(),
                format!(
                    "special field '{}' ({}) has no cursor alias; dropped by object '{}'",
                    raw,
                    special
                        .map(|t| t.sdk_name())
                        .unwrap_or("runtime placeholder"),
                    object.name
                ),
            )
            .with_payload(raw.to_string());
        None
    }

    fn text_nodes(
        &mut self,
        object: &ReportObject,
        text: &TextObject,
        refs: &mut Vec<String>,
        frame: rpt_core::Frame,
    ) -> Vec<Node> {
        // D014 / WP9 + PR2 (docs/FORMAT.md §Runs): the run tree is the content
        // shape — literal runs, inline field/formula references and the
        // paragraph line spacing/indents all ride ONE rich text node. A `"\n"`
        // marker separates paragraphs; the first emitted run of a paragraph
        // carries its paragraph object. No flatten, no placeholder.
        if text.paragraphs.is_empty() {
            // Some Crystal text objects carry the literal text only in the
            // legacy `text`/`display` slot (no decoded paragraph tree). The
            // rpt-rs layout renders that fallback text; dropping the object
            // would silently lose the band (often the report header title).
            let raw = if !text.display.is_empty() {
                text.display.as_str()
            } else {
                text.text.as_str()
            };
            if raw.is_empty() {
                return Vec::new();
            }
            let id = self.ids.alloc(&object.name);
            let mut node = v2build::node(id, NodeKind::Text)
                .with_runs(vec![TextRun::plain(raw)])
                .with_frame(frame);
            node.style_hints = self.style_hints(object, &text.font_color, None);
            self.apply_grow(&mut node, object);
            return vec![node];
        }
        let mut runs: Vec<TextRun> = Vec::new();
        let mut emitted_any = false;
        for paragraph in &text.paragraphs {
            let paragraph_style = self.paragraph_style_for(paragraph);
            let before = runs.len();
            if emitted_any {
                runs.push(TextRun::plain("\n"));
            }
            let content_start = runs.len();
            let mut paragraph_started = false;
            for run in &paragraph.runs {
                let mut run_style = self.run_style_for(object, run);
                let paragraph = if paragraph_started {
                    None
                } else {
                    paragraph_style.clone()
                };
                let mut rich = match &run.field_ref {
                    Some(raw) => match self.text_field_ref(object, raw, refs) {
                        Some(TextFieldRef::Field(path)) => TextRun::field(path),
                        Some(TextFieldRef::Script(script)) => {
                            TextRun::script(expr::expr_binding(&script))
                        }
                        Some(TextFieldRef::PageToken(template)) => TextRun::plain(template),
                        // An unsupported reference keeps its own ledger row
                        // (`loss.formula.print-state`) and no run.
                        None => continue,
                    },
                    None => {
                        if run.text.is_empty() {
                            continue;
                        }
                        TextRun::plain(run.text.clone())
                    }
                };
                rich.style = run_style.take();
                rich.paragraph = paragraph;
                runs.push(rich);
                paragraph_started = true;
            }
            if runs.len() == content_start {
                // The paragraph emitted nothing: drop the separator it opened
                // (empty paragraphs collapse, like the historical flatten).
                runs.truncate(before);
            } else {
                emitted_any = true;
            }
        }
        if runs.is_empty() {
            return Vec::new();
        }
        let id = self.ids.alloc(&object.name);
        let mut node = v2build::node(id, NodeKind::Text)
            .with_runs(runs)
            .with_frame(frame);
        node.style_hints = self.style_hints(object, &text.font_color, None);
        self.apply_grow(&mut node, object);
        vec![node]
    }

    fn text_field_ref(
        &mut self,
        object: &ReportObject,
        raw: &str,
        refs: &mut Vec<String>,
    ) -> Option<TextFieldRef> {
        let special = self.special_type_for(raw);
        if let Some(template) = special.and_then(page_number_template) {
            // WP6 Pagina: the run becomes a `{page}`/`{pages}` template token —
            // the surrounding literal text and the token render together.
            return Some(TextFieldRef::PageToken(template));
        }
        if special.is_some() {
            self.ledger
                .open(
                    "loss.formula.print-state",
                    object.name.clone(),
                    format!(
                        "special field '{raw}' inside object '{}' dropped",
                        object.name
                    ),
                )
                .with_payload(raw.to_string());
            return None;
        }
        // A linked subreport parameter (WP10): the run reads the parent value
        // that feeds the link — re-dispatch on the parent path (it can never
        // be a `?` reference, so the recursion terminates), or the parent
        // formula's script inlined on the run. The script carries no extra
        // refs: the parent formula's refs already emerged at its own lowering.
        if let Some(link) = self.link_param_for(raw).cloned() {
            return match link.main {
                MainRef::Path(main_path) => self.text_field_ref(object, &main_path, refs),
                MainRef::Script(script) => Some(TextFieldRef::Script(script)),
            };
        }
        if raw.starts_with('@') {
            match self.formula_script(raw, 0) {
                Ok((script, formula_refs)) => {
                    refs.extend(formula_refs);
                    return Some(TextFieldRef::Script(script));
                }
                Err(error) => {
                    self.note_formula_failure(&object.name, raw, &error, "inside object");
                }
            }
        }
        let synthetic = FieldObject {
            data_source: raw.to_string(),
            ref_kind: if raw.starts_with('@') {
                FieldRefKind::Formula
            } else {
                FieldRefKind::Unknown
            },
            ..FieldObject::default()
        };
        let path = self.ensure_path(raw, &synthetic);
        // Inference refs keep the source-qualified head (see `field_object`).
        refs.push(normalize_ref(raw));
        Some(TextFieldRef::Field(path))
    }

    // A subreport placeholder becomes a real section: the nested report is imported
    // with the same band mapping and merged into the parent (ids prefixed with the
    // section id so they cannot collide; fields/bindings/repeats merged by path).
    // Links (WP10): the nested import rewrites its `{?param}` references to the
    // parent fields that feed them (`link_params`).
    fn subreport_node(
        &mut self,
        object_name: &str,
        subreport_name: &str,
        object_links: &[rpt_model::SubreportLink],
        frame: rpt_core::Frame,
    ) -> Option<Node> {
        if self.depth >= MAX_SUBREPORT_DEPTH {
            self.ledger.open(
                "loss.kind.subreport",
                subreport_name.to_string(),
                format!(
                    "subreport '{subreport_name}' nesting limit reached; rendered as a placeholder"
                ),
            );
            return None;
        }
        let Some(nested_report) = self
            .report
            .subreports
            .iter()
            .find(|s| s.name == subreport_name)
            .map(|s| s.report.as_ref())
        else {
            self.ledger.open(
                "loss.kind.subreport",
                subreport_name.to_string(),
                format!(
                    "subreport '{subreport_name}' definition not found in the file; rendered as a placeholder"
                ),
            );
            return None;
        };

        let links = self.link_params(object_links, subreport_name);
        let nested = match import_at_depth(
            nested_report,
            subreport_name,
            &[],
            self.depth + 1,
            &links,
            false,
            Some(&self.page),
        ) {
            Ok(nested) => nested,
            Err(error) => {
                self.errors.push(error);
                return None;
            }
        };
        let section_id = self.ids.alloc(object_name);
        // Nested totals adopt with prefixed ids; a same-shape entry already in
        // the parent keeps its id, so the re-id pass rewrites the nested
        // display nodes' `totalId` to the effective one.
        let mut total_ids = HashMap::new();
        for total in &nested.ir.totals {
            let def = TotalDef {
                id: format!("{section_id}-{}", total.id),
                ..total.clone()
            };
            let effective = self.totals.adopt(def);
            total_ids.insert(total.id.clone(), effective);
        }
        // Nested data sources adopt with a section prefix (the field
        // `sourceId` links follow).
        let mut source_ids = HashMap::new();
        for source in &nested.ir.data_sources {
            let mut source = source.clone();
            let old = source.id.clone();
            source.id = format!("{section_id}-{old}");
            source_ids.insert(old, source.id.clone());
            self.data_sources.adopt(source);
        }
        let mut children: Vec<Node> = Vec::new();
        for child in nested.ir.document.children.iter().flatten() {
            let mut node = reid_node(child, section_id.as_str(), &total_ids);
            match node.role {
                // A subreport's report header/footer print once at its start
                // and end: inlined as plain sections they keep that semantics,
                // while a page role would tell the paginator to repeat them on
                // every parent page - not what an inline subreport does.
                Some(Role::ReportHeader | Role::ReportFooter) => node.role = None,
                // Page-level bands cannot be inlined inside a band; dropping
                // them is a real loss, never a silent flatten.
                Some(Role::PageHeader | Role::PageFooter) => {
                    self.ledger.open(
                        "loss.kind.subreport",
                        subreport_name.to_string(),
                        "subreport page header/footer cannot inline inside a band; dropped",
                    );
                    continue;
                }
                _ => {}
            }
            children.push(node);
        }
        if children.is_empty() {
            self.ledger.open(
                "loss.kind.subreport",
                subreport_name.to_string(),
                format!("subreport '{subreport_name}' has no body content; not inlined"),
            );
            return None;
        }
        for field in &nested.ir.fields {
            // A linked parameter's prompt definition never reaches the merged
            // catalog (WP10): the parent field feeds the value, the prompt is
            // moot — the parent field path is catalogued instead.
            if links
                .iter()
                .any(|l| field.path.eq_ignore_ascii_case(&format!("?{}", l.param)))
            {
                continue;
            }
            if !self.catalog.by_path.contains_key(&field.path) {
                let mut field = field.clone();
                field.source_id = field
                    .source_id
                    .as_ref()
                    .and_then(|source| source_ids.get(source).cloned());
                self.catalog
                    .by_path
                    .insert(field.path.clone(), v2build::legacy_field_type(&field.kind));
                self.catalog.fields.push(field);
            }
        }
        // Nested ledger entries are adopted under a provenance prefix: they keep
        // their catalogId and status, the prefixed sourceRef gets a fresh
        // occurrenceId (docs/LOSS-MAP.md §23, provenance). The nested typed
        // diagnostics adopt under the same prefix — the nested report's decode
        // decisions stay visible without ever becoming coverage rows.
        let provenance = format!("subreport '{subreport_name}': ");
        for nested_loss in &nested.ir.losses {
            self.ledger.adopt(nested_loss, &provenance);
        }
        self.ledger
            .adopt_diagnostics(&nested.diagnostics, &provenance);
        Some(framed_section(section_id, children, frame))
    }

    fn bound_node(
        &mut self,
        object: &ReportObject,
        kind: NodeKind,
        path: &str,
        model_format: Option<&rpt_model::FieldFormat>,
        style: StyleContext<'_>,
        frame: rpt_core::Frame,
    ) -> Node {
        let node_id = self.ids.alloc(&object.name);
        // WP6 Formato: the object's display format attaches to the catalog
        // field (first wins, conflicts stay `Open`).
        self.attach_format(path, model_format);
        let mut node = v2build::node(node_id, kind)
            .with_data_field(path)
            .with_frame(frame);
        node.style_hints = self.style_hints(object, style.font_color, style.run_font);
        self.apply_grow(&mut node, object);
        node
    }

    // Page bands become role sections (`pageHeader`/`pageFooter`): the
    // paginator stamps them on every page at their frame position (header at
    // the top of the content box, footer at the bottom). Objects map per
    // element with their own frames; page-number specials flip
    // `showPageNumbers`.
    fn page_band(&mut self, area: &Area, which: Running, out: &mut Vec<Node>) {
        let mut refs = Vec::new();
        let (children, height) = self.area_children(area, &mut refs);
        if children.is_empty() {
            return;
        }
        let id = self.ids.alloc(&format!("page-{}", which.name()));
        out.push(band_role_section(
            id,
            children,
            height,
            self.content_w_um,
            self.content_h_um,
            which.role(),
        ));
    }

    fn choose_collection(&mut self, refs: &[String]) -> (String, String) {
        // CE2 (D019): the repeat binds a declared table source — the table
        // most referenced by the detail band, else the first declared table,
        // else a source declared from the band's own columns. Never a
        // placeholder collection.
        let mut tally: HashMap<usize, usize> = HashMap::new();
        for r in refs {
            let head = r.split('.').next().unwrap_or(r);
            if let Some(index) = self.catalog.source_index_for_head(head) {
                *tally.entry(index).or_default() += 1;
            }
        }
        let best = tally
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(index, _)| *index);
        let index = match best.or_else(|| self.catalog.sources.first_index()) {
            Some(index) => index,
            None => self.catalog.sources.declare(
                &mut self.data_sources,
                "report-rows",
                "dataset",
                Some("rows of the report's detail band".to_string()),
                None,
            ),
        };
        (
            self.catalog.sources.id(index).to_string(),
            self.catalog.sources.alias(index).to_string(),
        )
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

    /// Attach the grow-to-fit intent (PR3, docs/FORMAT.md §Layout behavior
    /// tokens): text/field/image leaves and containers execute it; a kind with
    /// no measurable content height keeps the `loss.style.map` row.
    fn apply_grow(&mut self, node: &mut Node, object: &ReportObject) {
        if !object.format.can_grow {
            return;
        }
        let supported = matches!(
            node.kind,
            NodeKind::Text
                | NodeKind::Field
                | NodeKind::Image
                | NodeKind::Section
                | NodeKind::Repeat
                | NodeKind::Conditional
        );
        if !supported {
            self.note_style_map(
                "canGrow",
                format!(
                    "grow-to-fit has no content height on a {:?} node",
                    node.kind
                ),
            );
            return;
        }
        let mut style = node.style_hints.take().unwrap_or_default();
        style.can_grow = Some(true);
        node.style_hints = Some(style);
    }

    /// Lowers an object's conditional-format formulas (PR5, docs/FORMAT.md
    /// §Conditional styles). `Display_String` is a value-level condition and
    /// lowers to the field node's data expression; color formulas lower to
    /// `styleWhen` rules (the first matching rule overlays the base style);
    /// everything else keeps its `loss.style.conditional` row with the source
    /// payload — never a silent drop, never an unconditional guess.
    fn apply_condition_formulas(
        &mut self,
        object: &ReportObject,
        nodes: &mut [Node],
        refs: &mut Vec<String>,
    ) {
        if nodes.is_empty() {
            return;
        }
        let format_formulas: Vec<(String, String)> = object
            .format
            .condition_formulas
            .iter()
            .filter(|(name, _)| name != "Object_Visibility")
            .cloned()
            .collect();
        for (name, body) in &format_formulas {
            if name == "Display_String" {
                match self.inline_script(body, &object.name) {
                    Ok((script, formula_refs)) => {
                        refs.extend(formula_refs);
                        let mut applied = false;
                        for node in nodes.iter_mut() {
                            if node.kind == NodeKind::Field && node.total_id.is_none() {
                                node.data = Some(rpt_core::v2::NodeData {
                                    field_path: None,
                                    expr: Some(expr::expr_binding(&script)),
                                });
                                applied = true;
                            }
                        }
                        if !applied {
                            self.note_style_conditional(
                                &object.name,
                                &[(name.clone(), body.clone())],
                            );
                        }
                    }
                    Err(_) => {
                        self.note_style_conditional(&object.name, &[(name.clone(), body.clone())])
                    }
                }
                continue;
            }
            if name == "Graphic_Location" {
                // A picture's graphic-location formula swaps the image at
                // runtime. The documented closure (docs/LOSS-MAP.md §19) is a
                // **data-less placement**: clear any static asset the source
                // carried and keep the placement; the runtime renders the
                // empty box + warning and no ledger row is emitted.
                if matches!(&object.kind, ReportObjectKind::Picture(_)) {
                    for node in nodes.iter_mut() {
                        if node.kind == NodeKind::Image {
                            node.image = None;
                        }
                    }
                } else {
                    self.note_style_conditional(&object.name, &[(name.clone(), body.clone())]);
                }
                continue;
            }
            let target = match name.as_str() {
                "Back_Color" | "Section_Back_Color" | "Background_Color" => {
                    Some(ColorTarget::Background)
                }
                "Font_Color" => Some(ColorTarget::Font),
                "Fore_Color" => Some(ColorTarget::Border),
                _ => None,
            };
            let Some(target) = target else {
                self.note_style_conditional(&object.name, &[(name.clone(), body.clone())]);
                continue;
            };
            let base = nodes[0].style_hints.clone();
            self.apply_color_formula(
                object,
                nodes,
                base.as_ref(),
                ColorFormula { name, body, target },
                refs,
            );
        }
        for (name, body) in &object.border.condition_formulas {
            let target = match name.as_str() {
                "Back_Color" | "Background_Color" => ColorTarget::Background,
                "Fore_Color" => ColorTarget::Border,
                _ => {
                    self.note_style_conditional(&object.name, &[(name.clone(), body.clone())]);
                    continue;
                }
            };
            let base = nodes[0].style_hints.clone();
            self.apply_color_formula(
                object,
                nodes,
                base.as_ref(),
                ColorFormula { name, body, target },
                refs,
            );
        }
    }

    fn apply_color_formula(
        &mut self,
        object: &ReportObject,
        nodes: &mut [Node],
        base: Option<&NodeStyle>,
        formula: ColorFormula<'_>,
        refs: &mut Vec<String>,
    ) {
        match self.lower_color_formula(formula.body, formula.target, base, refs) {
            Ok(ColorLowering::Rules(rules)) => {
                for node in nodes.iter_mut() {
                    node.style_when.extend(rules.clone());
                }
            }
            Ok(ColorLowering::Unconditional(style)) => {
                for node in nodes.iter_mut() {
                    let mut current = node.style_hints.take().unwrap_or_default();
                    current.overlay(&style);
                    node.style_hints = current.into_option();
                }
            }
            Ok(ColorLowering::NoStyle) => {}
            Err(_) => self.note_style_conditional(
                &object.name,
                &[(formula.name.to_string(), formula.body.to_string())],
            ),
        }
    }

    fn lower_color_formula(
        &mut self,
        body: &str,
        target: ColorTarget,
        base: Option<&NodeStyle>,
        refs: &mut Vec<String>,
    ) -> Result<ColorLowering, String> {
        let text = strip_formula_comments(body);
        let text = text.trim();
        if text.is_empty() {
            return Ok(ColorLowering::NoStyle);
        }
        let Some((condition, then_text, else_text)) = split_conditional(text)? else {
            let color = parse_color_literal(text)?;
            return Ok(match color {
                Some(color) => match color_style(target, &color, base) {
                    Some(style) => ColorLowering::Unconditional(Box::new(style)),
                    None => ColorLowering::NoStyle,
                },
                None => ColorLowering::NoStyle,
            });
        };
        let then_color = parse_color_literal(&then_text)?;
        let else_color = parse_color_literal(&else_text)?;
        let then_style = then_color
            .as_deref()
            .and_then(|color| color_style(target, color, base));
        let else_style = else_color
            .as_deref()
            .and_then(|color| color_style(target, color, base));
        if then_style.is_none() && else_style.is_none() {
            return Ok(ColorLowering::NoStyle);
        }
        if then_style == else_style {
            return Ok(match then_style {
                Some(style) => ColorLowering::Unconditional(Box::new(style)),
                None => ColorLowering::NoStyle,
            });
        }
        let (script, formula_refs) = self
            .inline_script(&condition, "conditional format")
            .map_err(|error| error.reason_message())?;
        refs.extend(formula_refs);
        let mut rules = Vec::new();
        if let Some(style) = then_style {
            rules.push(StyleWhenRule {
                condition: Expr {
                    lang: "rhai".to_string(),
                    source: script.clone(),
                },
                style,
            });
        }
        if let Some(style) = else_style {
            rules.push(StyleWhenRule {
                condition: Expr {
                    lang: "rhai".to_string(),
                    source: format!("!({script})"),
                },
                style,
            });
        }
        Ok(ColorLowering::Rules(rules))
    }

    /// Conditional-format formulas of an object (beyond suppression, which is
    /// `loss.cond.suppress`): the rule expressions have no conditional-style
    /// construct in the IR yet — the `Open` row keeps the payload.
    fn note_style_conditional(&mut self, object_name: &str, formulas: &[(String, String)]) {
        if formulas.is_empty() {
            return;
        }
        let payload = formulas
            .iter()
            .map(|(name, text)| format!("{name}={text}"))
            .collect::<Vec<_>>()
            .join("\n");
        self.ledger
            .open(
                "loss.style.conditional",
                object_name.to_string(),
                format!(
                    "conditional format formulas on object '{object_name}' have no conditional-style construct yet; the style applies unconditionally"
                ),
            )
            .with_payload(payload);
    }

    /// WP6 Formato: the object's display format attaches to the catalog field
    /// the node binds (first mapping wins; a conflicting second format stays
    /// `Open`). Without a stored format the Crystal value-type defaults apply
    /// (numbers render `#,##0.00`, booleans `trueFalse`) — the engine's own
    /// effective formats, previously dropped silently.
    fn attach_format(&mut self, path: &str, model: Option<&rpt_model::FieldFormat>) {
        // A repeat-scoped node binds `command.name` while a page/report-scope
        // node binds `Command.name`; every catalog entry backing that column
        // (root and alias forms) receives the format.
        let entries = self.catalog.entries_for_binding(path);
        let Some(&first) = entries.first() else {
            return;
        };
        let key = self.catalog.fields[first].path.clone();
        let kind = self
            .catalog
            .by_path
            .get(&key)
            .copied()
            .unwrap_or_else(|| v2build::legacy_field_type(&self.catalog.fields[first].kind));
        let Some(format) = crystal_format(model, kind, &mut self.ledger, &key) else {
            return;
        };
        let format = v2build::field_format(format);
        let mut conflict = false;
        for &index in &entries {
            let field = &mut self.catalog.fields[index];
            match &field.format {
                None => field.format = Some(format.clone()),
                Some(existing) if existing == &format => {}
                Some(_) => conflict = true,
            }
        }
        if conflict {
            self.ledger.open(
                "loss.format.patterns",
                key,
                "conflicting display formats map onto the same field; the first mapping wins",
            );
        }
    }

    /// A page-number special as a `{page}`/`{pages}` template text node
    /// (WP6 Pagina): the tokens render via the runtime cursor (positioned
    /// HTML/PDF and the margin boxes). The `showPageNumbers` bool is no
    /// import destination — the template replaces it everywhere.
    fn page_token_node(
        &mut self,
        object: &ReportObject,
        font_color: &rpt_model::FontColor,
        template: &'static str,
        frame: rpt_core::Frame,
    ) -> Node {
        let mut node = v2build::text(self.ids.alloc(&object.name), template, frame);
        node.style_hints = self.style_hints(object, font_color, None);
        self.apply_grow(&mut node, object);
        node
    }

    /// The closed style struct of one object (WP6, EXECUTIVE-PLAN §3.5): font,
    /// colors, borders, alignments. Source attributes outside the struct keep
    /// their `Open` rows; nothing is written into a free map.
    fn style_hints(
        &mut self,
        object: &ReportObject,
        font_color: &rpt_model::FontColor,
        run_font: Option<&rpt_model::Font>,
    ) -> Option<NodeStyle> {
        let font = run_font.unwrap_or(&font_color.font);
        let format = &object.format;
        let mut style = NodeStyle::default();
        if !font.name.is_empty() {
            style.font_family = Some(font.name.clone());
        }
        if font.size_pt > 0.0 {
            style.font_size = Some(round1(f64::from(font.size_pt)));
        }
        if font.bold {
            style.bold = Some(true);
        }
        if font.italic {
            style.italic = Some(true);
        }
        if font.underline {
            style.underline = Some(true);
        }
        if font.strikethrough {
            style.strike = Some(true);
        }
        if let Some(color) = css_color(&font_color.color) {
            style.color = Some(color);
        }
        match format.horizontal_alignment {
            rpt_model::Alignment::LeftAlign => style.h_align = Some(HAlign::Left),
            rpt_model::Alignment::HorizontalCenterAlign => style.h_align = Some(HAlign::Center),
            rpt_model::Alignment::RightAlign => style.h_align = Some(HAlign::Right),
            rpt_model::Alignment::Justified => style.h_align = Some(HAlign::Justify),
            rpt_model::Alignment::Decimal => {
                self.note_style_map(
                    "hAlign",
                    "decimal alignment has no style token; the value aligns left".to_string(),
                );
            }
            _ => {}
        }
        match format.vertical_alignment {
            VerticalAlignment::VerticalCenter => style.v_align = Some(VAlign::Middle),
            VerticalAlignment::Bottom => style.v_align = Some(VAlign::Bottom),
            VerticalAlignment::Top => {}
            other => {
                self.note_style_map("vAlign", format!("vertical alignment {other:?} unmapped"));
            }
        }
        // Borders: per-side line style, one shared border color, background
        // fill (WP6 struct fields the map era dropped silently).
        let border = &object.border;
        let border_style =
            |line: rpt_model::LineStyle| -> Result<Option<BorderLineStyle>, rpt_model::LineStyle> {
                Ok(match line {
                    rpt_model::LineStyle::NoLine | rpt_model::LineStyle::BlankLine => None,
                    rpt_model::LineStyle::SingleLine => Some(BorderLineStyle::Solid),
                    rpt_model::LineStyle::DoubleLine => Some(BorderLineStyle::Double),
                    rpt_model::LineStyle::DashLine => Some(BorderLineStyle::Dashed),
                    rpt_model::LineStyle::DotLine => Some(BorderLineStyle::Dotted),
                    other => return Err(other),
                })
            };
        for (side_name, line, slot) in [
            ("borderTop", border.top, &mut style.border_top),
            ("borderRight", border.right, &mut style.border_right),
            ("borderBottom", border.bottom, &mut style.border_bottom),
            ("borderLeft", border.left, &mut style.border_left),
        ] {
            match border_style(line) {
                Ok(Some(line_style)) => {
                    *slot = Some(BorderSide {
                        style: Some(line_style),
                        color: border.border_color.as_ref().and_then(css_color),
                        width: None,
                    });
                }
                Ok(None) => {}
                Err(other) => {
                    self.note_style_map(
                        side_name,
                        format!("line style {other:?} has no border token"),
                    );
                }
            }
        }
        if let Some(background) = border.background_color.as_ref().and_then(css_color) {
            style.background = Some(background);
        }
        // Source attributes outside the struct: loud `Open` rows (WP6 rule).
        if format.css_class.is_some() {
            self.note_style_map("cssClass", "HTML-only CSS class name dropped".to_string());
        }
        if format.tooltip_text.is_some() {
            self.note_style_map("toolTipText", "tooltip text dropped".to_string());
        }
        if format.hyperlink.is_some() {
            self.note_style_map("hyperlink", "drill-down hyperlink dropped".to_string());
        }
        // PR3 layout behavior tokens (docs/FORMAT.md §Layout behavior tokens):
        // the rotation is a closed quarter-turn set; an unmapped angle keeps
        // its Open row with the payload (never a silent snap).
        match format.text_rotation {
            rpt_model::TextRotationAngle::Rotate0 => {}
            rpt_model::TextRotationAngle::Rotate90 => style.text_rotation = Some(90),
            rpt_model::TextRotationAngle::Rotate270 => style.text_rotation = Some(270),
            other => {
                let degrees = other.degrees();
                if matches!(degrees, 0 | 90 | 180 | 270) {
                    style.text_rotation = Some(degrees as u16);
                } else {
                    self.note_style_map(
                        "textRotation",
                        format!("text rotation {degrees}° is outside the closed set 0|90|180|270"),
                    );
                }
            }
        }
        // `canGrow` is kind-dependent: the node builders attach it through
        // `apply_grow` (text/field/image content, container children); a kind
        // with no content height keeps the Open row there.
        // `keepTogether` needs no token: a positioned node is atomic - the
        // paginator never splits a frame across pages, so the source intent is
        // already the model's behavior.
        if format.close_at_page_break {
            self.note_style_map(
                "closeAtPageBreak",
                "close-at-page-break has no style token".to_string(),
            );
        }
        if border.has_drop_shadow {
            style.drop_shadow = Some(true);
        }
        if border.tight_horizontal {
            self.note_style_map(
                "tightHorizontal",
                "tight horizontal padding has no style token".to_string(),
            );
        }
        Some(style).filter(|s| !s.is_empty())
    }
}

/// A decoded color as CSS (`#rrggbb`); `a == 0` means "no color set" (the
/// decode default), so it maps to nothing instead of black.
fn css_color(color: &rpt_model::Color) -> Option<String> {
    (color.a != 0).then(|| color.to_hex())
}

// Namespace every nested node id under the inline section's id; frames, roles,
// inline data/repeat/condition/hideWhen/totalId and the WP9 content shapes
// survive unchanged (they stay relative to their own parent box).
fn reid_node(node: &Node, prefix: &str, total_ids: &HashMap<String, String>) -> Node {
    let mut out = node.clone();
    out.id = NodeId::new(format!("{prefix}-{}", node.id)).expect("prefixed id");
    out.total_id = node.total_id.as_ref().map(|total_id| {
        total_ids
            .get(total_id)
            .cloned()
            .unwrap_or_else(|| format!("{prefix}-{total_id}"))
    });
    out.children = node.children.as_ref().map(|children| {
        children
            .iter()
            .map(|child| reid_node(child, prefix, total_ids))
            .collect()
    });
    if let Some(table) = &mut out.table {
        for row in &mut table.rows {
            for cell in &mut row.cells {
                cell.children = cell
                    .children
                    .iter()
                    .map(|child| reid_node(child, prefix, total_ids))
                    .collect();
            }
        }
    }
    if let Some(repeat) = &mut out.repeat {
        for group in &mut repeat.groups {
            group.id = crate::totals::sanitize_total_id(&format!("{prefix}-{}", group.id));
            group.header = group
                .header
                .as_ref()
                .map(|band| reid_node(band, prefix, total_ids));
            group.footer = group
                .footer
                .as_ref()
                .map(|band| reid_node(band, prefix, total_ids));
        }
    }
    out
}

fn placeholder_node(
    ids: &mut IdAlloc,
    object_name: &str,
    subreport_name: &str,
    frame: rpt_core::Frame,
) -> Node {
    v2build::text(
        ids.alloc(object_name),
        format!("[subreport: {subreport_name}]"),
        frame,
    )
}

#[derive(Clone, Copy)]
enum Running {
    Header,
    Footer,
}

const BUILTIN_SPECIALS: [(&str, SpecialFieldType); 18] = [
    ("Record Number", SpecialFieldType::RecordNumber),
    ("Page Number", SpecialFieldType::PageNumber),
    ("Page N of M", SpecialFieldType::PageNofM),
    ("Group Number", SpecialFieldType::GroupNumber),
    ("Total Page Count", SpecialFieldType::TotalPageCount),
    ("Print Date", SpecialFieldType::PrintDate),
    ("Print Time", SpecialFieldType::PrintTime),
    ("Modification Date", SpecialFieldType::ModificationDate),
    ("Modification Time", SpecialFieldType::ModificationTime),
    ("Data Date", SpecialFieldType::DataDate),
    ("Data Time", SpecialFieldType::DataTime),
    (
        "Record Selection Formula",
        SpecialFieldType::RecordSelection,
    ),
    ("Group Selection Formula", SpecialFieldType::GroupSelection),
    ("Report Title", SpecialFieldType::ReportTitle),
    ("Report Comments", SpecialFieldType::ReportComments),
    ("File Author", SpecialFieldType::FileAuthor),
    ("File Path", SpecialFieldType::FilePath),
    ("File Creation Date", SpecialFieldType::FileCreationDate),
];

impl Running {
    fn name(self) -> &'static str {
        match self {
            Running::Header => "header",
            Running::Footer => "footer",
        }
    }

    fn role(self) -> Role {
        match self {
            Running::Header => Role::PageHeader,
            Running::Footer => Role::PageFooter,
        }
    }
}

struct FieldCatalog {
    fields: Vec<Field>,
    by_path: HashMap<String, FieldType>,
    /// Declared table aliases (non-empty) with their source index: alias
    /// matches win over table-name matches, both case-insensitive.
    table_aliases: Vec<(String, usize)>,
    /// Declared table names (non-empty) with their source index.
    table_names: Vec<(String, usize)>,
    /// The declared table sources and their columns (CE2, D019).
    sources: Sources,
}

/// The outcome of collecting candidate source indices for one head.
enum HeadMatch {
    None,
    Unique(usize),
    Ambiguous,
}

fn unique_source_index(candidates: impl Iterator<Item = usize>) -> HeadMatch {
    let mut found = None;
    for index in candidates {
        match found {
            None => found = Some(index),
            Some(existing) if existing == index => {}
            Some(_) => return HeadMatch::Ambiguous,
        }
    }
    match found {
        Some(index) => HeadMatch::Unique(index),
        None => HeadMatch::None,
    }
}

/// Resolve a table head: exact alias match first, then exact table-name
/// match; otherwise accept only a unique case-insensitive match across
/// aliases/names. Case-only ambiguity is reported as
/// [`HeadMatch::Ambiguous`].
fn match_table_head(
    table_aliases: &[(String, usize)],
    table_names: &[(String, usize)],
    head: &str,
) -> HeadMatch {
    let exact_alias = unique_source_index(
        table_aliases
            .iter()
            .filter(|(declared, _)| declared == head)
            .map(|(_, index)| *index),
    );
    match exact_alias {
        HeadMatch::Unique(index) => return HeadMatch::Unique(index),
        HeadMatch::Ambiguous => return HeadMatch::Ambiguous,
        HeadMatch::None => {}
    }
    let exact_name = unique_source_index(
        table_names
            .iter()
            .filter(|(declared, _)| declared == head)
            .map(|(_, index)| *index),
    );
    match exact_name {
        HeadMatch::Unique(index) => return HeadMatch::Unique(index),
        HeadMatch::Ambiguous => return HeadMatch::Ambiguous,
        HeadMatch::None => {}
    }
    unique_source_index(
        table_aliases
            .iter()
            .chain(table_names.iter())
            .filter(|(declared, _)| declared.eq_ignore_ascii_case(head))
            .map(|(_, index)| *index),
    )
}

fn resolve_table_head(
    table_aliases: &[(String, usize)],
    table_names: &[(String, usize)],
    head: &str,
) -> Option<usize> {
    match match_table_head(table_aliases, table_names, head) {
        HeadMatch::Unique(index) => Some(index),
        HeadMatch::Ambiguous | HeadMatch::None => None,
    }
}

/// The outcome of resolving a table-headed path (`Head.Column`).
enum TableRef {
    Resolved {
        index: usize,
        column: String,
    },
    /// Not a table-headed path, or the head names no declared table.
    Unknown,
    /// The head matches several declared aliases/names case-insensitively.
    AmbiguousHead,
    /// The head resolved, but the column matches several declared columns
    /// differing only by case.
    AmbiguousColumn {
        index: usize,
        column: String,
    },
}

/// Resolve a table-headed path against the declared tables: exact-first,
/// unique case-insensitive matching; ambiguity is reported explicitly so the
/// importer can diagnose it while leaving the reference unbound.
fn resolve_table_ref(
    sources: &Sources,
    table_aliases: &[(String, usize)],
    table_names: &[(String, usize)],
    path: &str,
) -> TableRef {
    let Some((head, rest)) = path.split_once('.') else {
        return TableRef::Unknown;
    };
    let index = match match_table_head(table_aliases, table_names, head) {
        HeadMatch::Unique(index) => index,
        HeadMatch::Ambiguous => return TableRef::AmbiguousHead,
        HeadMatch::None => return TableRef::Unknown,
    };
    match sources.column_match(index, rest) {
        ColumnMatch::Declared(name) => TableRef::Resolved {
            index,
            column: name.to_string(),
        },
        ColumnMatch::Missing => TableRef::Resolved {
            index,
            column: rest.to_string(),
        },
        ColumnMatch::Ambiguous => TableRef::AmbiguousColumn {
            index,
            column: rest.to_string(),
        },
    }
}

fn ambiguous_ref_message(sources: &Sources, resolution: &TableRef, path: &str) -> Option<String> {
    match resolution {
        TableRef::AmbiguousHead => Some(format!(
            "reference '{path}' has an ambiguous case-insensitive table head; it stays unbound instead of guessing a source"
        )),
        TableRef::AmbiguousColumn { index, column } => Some(format!(
            "reference '{path}' has an ambiguous case-insensitive column '{column}' in source '{}'; it stays unbound instead of guessing a column",
            sources.id(*index)
        )),
        TableRef::Resolved { .. } | TableRef::Unknown => None,
    }
}

impl FieldCatalog {
    /// The primary catalog key of one path: a table-headed reference
    /// canonicalizes to `{source id}.{declared column case}` (`{Command.name}`
    /// and `{command.NAME}` both become `Command.name`); every other head
    /// (parameters, formulas, specials) stays verbatim.
    fn canonical_key(&self, path: &str) -> String {
        self.canonical_root_path(path)
    }

    /// Canonical declared-root form of one reference: `{source id}.{declared
    /// column case}` (`COMMAND.amount` -> `Command.Amount`); non-table or
    /// unresolved/ambiguous references stay verbatim.
    fn canonical_root_path(&self, path: &str) -> String {
        match resolve_table_ref(&self.sources, &self.table_aliases, &self.table_names, path) {
            TableRef::Resolved { index, column } => {
                format!("{}.{}", self.sources.id(index), column)
            }
            TableRef::Unknown | TableRef::AmbiguousHead | TableRef::AmbiguousColumn { .. } => {
                path.to_string()
            }
        }
    }

    /// Diagnostic message when a reference is ambiguous; `None` otherwise.
    fn ambiguous_ref(&self, path: &str) -> Option<String> {
        let resolution =
            resolve_table_ref(&self.sources, &self.table_aliases, &self.table_names, path);
        ambiguous_ref_message(&self.sources, &resolution, path)
    }

    /// All catalog entries that back one binding path: for a table column,
    /// every entry sharing the canonical `modelPath` (root and alias forms);
    /// otherwise the exact path entry (with a unique case-insensitive fallback).
    fn entries_for_binding(&self, path: &str) -> Vec<usize> {
        let root = self.canonical_root_path(path);
        let mut entries: Vec<usize> = self
            .fields
            .iter()
            .enumerate()
            .filter_map(|(index, field)| {
                (field.path == path
                    || field.path == root
                    || field.model_path.as_deref() == Some(root.as_str()))
                .then_some(index)
            })
            .collect();
        if entries.is_empty()
            && let Some(key) = self.resolve_key(path)
            && let Some(index) = self.fields.iter().position(|field| field.path == key)
        {
            entries.push(index);
        }
        entries
    }

    /// The source index named by a reference head (declared alias, table
    /// name, loop alias or source id; exact-first, unique case-insensitive).
    fn source_index_for_head(&self, head: &str) -> Option<usize> {
        resolve_table_head(&self.table_aliases, &self.table_names, head)
            .or_else(|| self.sources.index_of_head(head))
    }

    /// Resolve a binding path to its catalog key (`fields[].path`): accepts the
    /// repeat loop alias or the declared source-id root, and falls back to a
    /// unique case-insensitive match over the catalog paths and model paths.
    fn resolve_key(&self, path: &str) -> Option<String> {
        if self.by_path.contains_key(path) {
            return Some(path.to_string());
        }
        let key = self.canonical_key(path);
        if self.by_path.contains_key(&key) {
            return Some(key);
        }
        let mut matches = self.fields.iter().filter(|field| {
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

    /// The declared type of a binding path: the field catalog first, then the
    /// declared table column (a group key may be a table column that no placed
    /// object binds). `None` = the source declares no type for the path.
    fn type_of(&self, path: &str) -> Option<FieldType> {
        if let Some(kind) = self.by_path.get(path) {
            return Some(*kind);
        }
        let canonical = self.canonical_key(path);
        if let Some(kind) = self.by_path.get(&canonical) {
            return Some(*kind);
        }
        let (head, rest) = canonical.split_once('.')?;
        let index = self.source_index_for_head(head)?;
        let column = self.sources.column_name(index, rest).unwrap_or(rest);
        self.sources
            .kind(index, column)
            .map(|kind| v2build::legacy_field_type(&kind))
    }

    fn build(
        report: &Report,
        ledger: &mut LossLedger,
        data_sources: &mut v2build::DataSources,
    ) -> Self {
        // The database tables are the report's declared sources (CE2): each
        // carries its columns, its inert command text and a model. The `.rpt`
        // decoder exposes the table schema (columns and value types), not the
        // embedded XML/XSD payload an ADO.NET (XML) source may carry; the model
        // is the decoded table shape, never an invented hierarchy.
        let mut sources = Sources::default();
        let mut table_aliases: Vec<(String, usize)> = Vec::new();
        let mut table_names: Vec<(String, usize)> = Vec::new();
        for table in &report.database.tables {
            let head = non_empty(&table.alias)
                .or_else(|| non_empty(&table.name))
                .unwrap_or("command");
            let command = table
                .command_text
                .as_deref()
                .map(str::trim)
                .filter(|command| !command.is_empty())
                .map(str::to_string);
            let index = sources.declare(
                data_sources,
                head,
                "sql",
                Some(format!("Crystal command table '{head}'")),
                command,
            );
            let alias = table.alias.trim();
            if !alias.is_empty() {
                table_aliases.push((alias.to_string(), index));
            }
            let name = table.name.trim();
            if !name.is_empty() {
                table_names.push((name.to_string(), index));
            }
            for column in &table.data_fields {
                if column.name.trim().is_empty() {
                    continue;
                }
                let (kind, _) = field_type(column.value_type);
                sources.add_column(index, &column.name, v2build::field_type(kind));
            }
        }
        let mut fields = Vec::new();
        let mut by_path = HashMap::new();
        let mut add = |path: String,
                       kind: FieldType,
                       label: Option<String>,
                       param: Option<ParamExtras>,
                       ledger: &mut LossLedger,
                       by_path: &mut HashMap<String, FieldType>,
                       fields: &mut Vec<Field>| {
            let resolution = resolve_table_ref(&sources, &table_aliases, &table_names, &path);
            let resolved = match resolution {
                TableRef::Resolved { index, column } => Some((index, column)),
                other => {
                    if let Some(message) = ambiguous_ref_message(&sources, &other, &path) {
                        ledger.diagnostic("decode.field-ambiguous", path.clone(), message);
                    }
                    None
                }
            };
            // Primary/declared catalog entries use the canonical root form
            // (`SourceId.Column`); alias-form entries are added on repeat-scope
            // use in `ensure_path`.
            let path = match &resolved {
                Some((index, column)) => format!("{}.{}", sources.id(*index), column),
                None => path,
            };
            if path.trim().is_empty() || by_path.contains_key(&path) {
                return;
            }
            by_path.insert(path.clone(), kind);
            let (prompt, default, multi) = match param {
                Some(extras) => extras.into_parts(),
                None => (None, None, None),
            };
            let mut field = v2build::field(
                path,
                kind,
                label.filter(|s| !s.is_empty()),
                None,
                prompt,
                default,
                multi,
            );
            // A table-headed path carries its source and model path (CE2); a
            // column the table did not declare joins its model from the usage.
            if let Some((index, column)) = resolved {
                field.source_id = Some(sources.id(index).to_string());
                field.model_path = Some(format!("{}.{}", sources.id(index), column));
                if sources.kind(index, &column).is_none() {
                    sources.add_column(index, &column, v2build::field_type(kind));
                }
            }
            fields.push(field);
        };
        for def in &report.data_definition.field_definitions {
            match &def.kind {
                FieldKindData::Database(db) if !db.table_alias.is_empty() => {
                    let (kind, approx) = field_type(def.value_type);
                    let path = format!("{}.{}", db.table_alias, def.name);
                    if approx {
                        ledger.diagnostic(
                            "decode.field-type",
                            path.clone(),
                            format!(
                                "field '{path}' type {} is not carried by the source; the neutral model reads it as string",
                                def.value_type.sdk_name()
                            ),
                        );
                    }
                    add(
                        path,
                        kind,
                        def.heading_text.clone(),
                        None,
                        ledger,
                        &mut by_path,
                        &mut fields,
                    );
                }
                FieldKindData::Database(_) => {
                    if def.name.trim().is_empty() {
                        continue;
                    }
                    let claimed_by_table = report.database.tables.iter().any(|t| {
                        t.data_fields
                            .iter()
                            .any(|c| c.name.eq_ignore_ascii_case(&def.name))
                    });
                    if !claimed_by_table {
                        let (kind, _) = field_type(def.value_type);
                        add(
                            def.name.clone(),
                            kind,
                            def.heading_text.clone(),
                            None,
                            ledger,
                            &mut by_path,
                            &mut fields,
                        );
                    }
                }
                FieldKindData::Formula(_) => {
                    let (kind, _) = field_type(def.value_type);
                    add(
                        format!("@{}", def.name),
                        kind,
                        def.heading_text.clone(),
                        None,
                        ledger,
                        &mut by_path,
                        &mut fields,
                    );
                }
                FieldKindData::Parameter(pf) => {
                    let (kind, _) = field_type(def.value_type);
                    let extras = parameter_extras(pf, ledger);
                    add(
                        format!("?{}", def.name),
                        kind,
                        def.heading_text.clone(),
                        Some(extras),
                        ledger,
                        &mut by_path,
                        &mut fields,
                    );
                }
                FieldKindData::SqlExpression(_) => {
                    let (kind, _) = field_type(def.value_type);
                    add(
                        format!("%{}", def.name),
                        kind,
                        def.heading_text.clone(),
                        None,
                        ledger,
                        &mut by_path,
                        &mut fields,
                    );
                }
                FieldKindData::RunningTotal(_) => {
                    let (kind, _) = field_type(def.value_type);
                    add(
                        format!("#{}", def.name),
                        kind,
                        def.heading_text.clone(),
                        None,
                        ledger,
                        &mut by_path,
                        &mut fields,
                    );
                }
                FieldKindData::Unknown => {
                    if def.name.trim().is_empty() {
                        continue;
                    }
                    let (kind, approx) = field_type(def.value_type);
                    if approx {
                        ledger.diagnostic(
                            "decode.field-type",
                            def.name.clone(),
                            format!(
                                "field '{}' type {} is not carried by the source; the neutral model reads it as string",
                                def.name,
                                def.value_type.sdk_name()
                            ),
                        );
                    }
                    add(
                        def.name.clone(),
                        kind,
                        def.heading_text.clone(),
                        None,
                        ledger,
                        &mut by_path,
                        &mut fields,
                    );
                }
                FieldKindData::Summary(_)
                | FieldKindData::GroupName(_)
                | FieldKindData::Special(_) => {}
            }
        }
        for table in &report.database.tables {
            let alias = non_empty(&table.alias).unwrap_or(&table.name);
            for column in &table.data_fields {
                if column.name.trim().is_empty() || alias.trim().is_empty() {
                    continue;
                }
                let (kind, _) = field_type(column.value_type);
                add(
                    format!("{alias}.{}", column.name),
                    kind,
                    column.description.clone(),
                    None,
                    ledger,
                    &mut by_path,
                    &mut fields,
                );
            }
        }
        Self {
            fields,
            by_path,
            table_aliases,
            table_names,
            sources,
        }
    }

    fn column_kind(&self, index: usize, column: &str, field: &FieldObject) -> (FieldType, bool) {
        if let Some(kind) = self.sources.kind(index, column) {
            (v2build::legacy_field_type(&kind), false)
        } else {
            field_type(field.value_type)
        }
    }

    fn make_column_entry(
        &self,
        path: String,
        kind: FieldType,
        index: usize,
        column: &str,
    ) -> Field {
        let source_id = self.sources.id(index).to_string();
        let mut entry = v2build::field(path, kind, None, None, None, None, None);
        entry.source_id = Some(source_id.clone());
        entry.model_path = Some(format!("{source_id}.{column}"));
        entry
    }

    /// Ensure a canonical root-form catalog entry (`SourceId.Column`).
    /// `overwrite` lets an exact binding path take ownership of a colliding
    /// entry (case-only source/alias collision); companion entries never
    /// overwrite an existing distinct path.
    fn ensure_root_entry(
        &mut self,
        path: &str,
        field: &FieldObject,
        ledger: &mut LossLedger,
        index: usize,
        column: &str,
        overwrite: bool,
    ) {
        let source_id = self.sources.id(index).to_string();
        let model_path = format!("{source_id}.{column}");
        if let Some(position) = self.fields.iter().position(|entry| entry.path == path) {
            let same = self.fields[position].source_id.as_deref() == Some(&source_id)
                && self.fields[position].model_path.as_deref() == Some(&model_path);
            if same || !overwrite {
                return;
            }
            let (kind, _) = self.column_kind(index, column, field);
            let mut entry = self.make_column_entry(path.to_string(), kind, index, column);
            entry.format = self.fields[position].format.clone();
            self.by_path.insert(path.to_string(), kind);
            self.fields[position] = entry;
            return;
        }
        let (kind, approx) = self.column_kind(index, column, field);
        if approx {
            ledger.diagnostic(
                "decode.field-type",
                path.to_string(),
                format!(
                    "field '{path}' type is not carried by the source; the neutral model reads it as string"
                ),
            );
        }
        if self.sources.kind(index, column).is_none() {
            self.sources
                .add_column(index, column, v2build::field_type(kind));
        }
        let entry = self.make_column_entry(path.to_string(), kind, index, column);
        self.by_path.insert(path.to_string(), kind);
        self.fields.push(entry);
    }

    /// Ensure an alias-form catalog entry (`alias.Column`) for a column used
    /// inside a repeat scope, sharing the canonical root entry's kind, label,
    /// format and `modelPath`.
    fn ensure_alias_entry(
        &mut self,
        alias_path: &str,
        root_path: &str,
        field: &FieldObject,
        index: usize,
        column: &str,
        overwrite: bool,
    ) {
        let source_id = self.sources.id(index).to_string();
        let model_path = format!("{source_id}.{column}");
        let root_entry = self
            .fields
            .iter()
            .find(|entry| {
                entry.path == root_path
                    && entry.source_id.as_deref() == Some(&source_id)
                    && entry.model_path.as_deref() == Some(&model_path)
            })
            .cloned();
        let build_entry = |catalog: &Self| -> (Field, FieldType) {
            if let Some(mut entry) = root_entry.clone() {
                entry.path = alias_path.to_string();
                let legacy = v2build::legacy_field_type(&entry.kind);
                (entry, legacy)
            } else {
                let (kind, _) = catalog.column_kind(index, column, field);
                (
                    catalog.make_column_entry(alias_path.to_string(), kind, index, column),
                    kind,
                )
            }
        };
        if let Some(position) = self
            .fields
            .iter()
            .position(|entry| entry.path == alias_path)
        {
            let same = self.fields[position].source_id.as_deref() == Some(&source_id)
                && self.fields[position].model_path.as_deref() == Some(&model_path);
            if same || !overwrite {
                return;
            }
            let (mut entry, kind) = build_entry(self);
            entry.format = entry
                .format
                .or_else(|| self.fields[position].format.clone());
            self.by_path.insert(alias_path.to_string(), kind);
            self.fields[position] = entry;
            return;
        }
        if self.sources.kind(index, column).is_none() {
            let (kind, _) = field_type(field.value_type);
            self.sources
                .add_column(index, column, v2build::field_type(kind));
        }
        let (entry, kind) = build_entry(self);
        self.by_path.insert(alias_path.to_string(), kind);
        self.fields.push(entry);
    }

    /// Ensure the catalog entries of one reference exist and return its exact
    /// binding path. Primary/declared entries use the canonical root form
    /// (`Command.name`); repeat-scoped use adds the alias-form entry
    /// (`command.name`) sharing the same `modelPath`/`sourceId`. Table heads
    /// and columns resolve case-insensitively and canonicalize to declared
    /// case; ambiguity emits a typed diagnostic and stays unbound.
    fn ensure_path(
        &mut self,
        raw: &str,
        field: &FieldObject,
        ledger: &mut LossLedger,
        in_repeat: bool,
    ) -> String {
        let normalized = normalize_ref(raw);
        let resolution = resolve_table_ref(
            &self.sources,
            &self.table_aliases,
            &self.table_names,
            &normalized,
        );
        let resolved = match resolution {
            TableRef::Resolved { index, column } => Some((index, column)),
            other => {
                if let Some(message) = ambiguous_ref_message(&self.sources, &other, &normalized)
                    && !self.by_path.contains_key(&normalized)
                {
                    ledger.diagnostic("decode.field-ambiguous", normalized.clone(), message);
                }
                None
            }
        };
        let Some((index, column)) = resolved else {
            let key = normalized;
            if !self.by_path.contains_key(&key) {
                let (kind, approx) = field_type(field.value_type);
                if approx {
                    ledger.diagnostic(
                        "decode.field-type",
                        key.clone(),
                        format!(
                            "field '{key}' type is not carried by the source; the neutral model reads it as string"
                        ),
                    );
                }
                // The usage declares the field (CE2): no inference row.
                let entry = v2build::field(key.clone(), kind, None, None, None, None, None);
                self.by_path.insert(key.clone(), kind);
                self.fields.push(entry);
            }
            return key;
        };
        let root_key = format!("{}.{}", self.sources.id(index), column);
        let alias_key = format!("{}.{}", self.sources.alias(index), column);
        if in_repeat {
            self.ensure_root_entry(&root_key, field, ledger, index, &column, false);
            if alias_key == root_key {
                self.ensure_root_entry(&root_key, field, ledger, index, &column, true);
            } else {
                self.ensure_alias_entry(&alias_key, &root_key, field, index, &column, true);
            }
            alias_key
        } else {
            self.ensure_root_entry(&root_key, field, ledger, index, &column, true);
            root_key
        }
    }
}

fn field_type(value_type: FieldValueType) -> (FieldType, bool) {
    match value_type {
        FieldValueType::Number
        | FieldValueType::Currency
        | FieldValueType::Int8s
        | FieldValueType::Int16s
        | FieldValueType::Int32s
        | FieldValueType::Int32u => (FieldType::Number, false),
        FieldValueType::Date | FieldValueType::Time | FieldValueType::DateTime => {
            (FieldType::Date, false)
        }
        FieldValueType::Boolean => (FieldType::Boolean, false),
        FieldValueType::String | FieldValueType::PersistentMemo => (FieldType::String, false),
        FieldValueType::Blob => (FieldType::String, true),
        _ => (FieldType::String, true),
    }
}

/// Maps a Crystal `DateCondition` to the closed IR period set (PR5,
/// docs/FORMAT.md §Groups). The unsupported variants (bi-weekly, semi-monthly,
/// semi-annual, time-of-day and the boolean transition conditions) return the
/// source condition so the ledger row names it.
fn lower_group_period(
    condition: Option<rpt_model::GroupCondition>,
) -> Result<Option<GroupPeriod>, rpt_model::GroupCondition> {
    use rpt_model::GroupCondition;
    Ok(match condition {
        None => None,
        Some(GroupCondition::Daily) => Some(GroupPeriod::Day),
        Some(GroupCondition::Weekly) => Some(GroupPeriod::Week),
        Some(GroupCondition::Monthly) => Some(GroupPeriod::Month),
        Some(GroupCondition::Quarterly) => Some(GroupPeriod::Quarter),
        Some(GroupCondition::Annually) => Some(GroupPeriod::Year),
        Some(other) => return Err(other),
    })
}

/// The paint property a Crystal conditional color formula targets.
#[derive(Clone, Copy)]
enum ColorTarget {
    Background,
    Font,
    Border,
}

/// The lowered shape of one color condition formula.
enum ColorLowering {
    Rules(Vec<StyleWhenRule>),
    Unconditional(Box<NodeStyle>),
    NoStyle,
}

/// Builds the style patch of one literal color for the target property.
/// `Fore_Color` only paints borders that already exist: a color on a
/// border-less object has no visible effect and never invents a border.
fn color_style(target: ColorTarget, color: &str, base: Option<&NodeStyle>) -> Option<NodeStyle> {
    let mut style = NodeStyle::default();
    match target {
        ColorTarget::Background => style.background = Some(color.to_string()),
        ColorTarget::Font => style.color = Some(color.to_string()),
        ColorTarget::Border => {
            let base = base?;
            let mut painted = false;
            for (base_side, slot) in [
                (&base.border_top, &mut style.border_top),
                (&base.border_right, &mut style.border_right),
                (&base.border_bottom, &mut style.border_bottom),
                (&base.border_left, &mut style.border_left),
            ] {
                if let Some(side) = base_side {
                    let mut side = side.clone();
                    side.color = Some(color.to_string());
                    *slot = Some(side);
                    painted = true;
                }
            }
            if !painted {
                return None;
            }
        }
    }
    style.into_option()
}

/// Parses the closed literal color shape of a Crystal conditional formula:
/// `crNoColor`, the named `cr*` constants, or `Color(r, g, b)` with literal
/// 0..=255 components. Anything else is outside the closed shape (the row
/// keeps the source).
fn parse_color_literal(text: &str) -> Result<Option<String>, String> {
    let text = text.trim().trim_end_matches('.').trim();
    let lower = text.to_ascii_lowercase();
    if lower == "crnocolor" {
        return Ok(None);
    }
    let named = match lower.as_str() {
        "crblack" => Some("#000000"),
        "crmaroon" => Some("#800000"),
        "crgreen" => Some("#008000"),
        "crolive" => Some("#808000"),
        "crnavy" => Some("#000080"),
        "crpurple" => Some("#800080"),
        "crteal" => Some("#008080"),
        "crsilver" => Some("#c0c0c0"),
        "crred" => Some("#ff0000"),
        "crlime" => Some("#00ff00"),
        "cryellow" => Some("#ffff00"),
        "crblue" => Some("#0000ff"),
        "crfuchsia" => Some("#ff00ff"),
        "craqua" => Some("#00ffff"),
        "crwhite" => Some("#ffffff"),
        _ => None,
    };
    if let Some(hex) = named {
        return Ok(Some(hex.to_string()));
    }
    let Some(rest) = lower.strip_prefix("color") else {
        return Err(format!(
            "color expression '{text}' is outside the closed literal shape"
        ));
    };
    let rest = rest.trim();
    let Some(inner) = rest.strip_prefix('(').and_then(|s| s.strip_suffix(')')) else {
        return Err(format!(
            "color expression '{text}' is outside the closed literal shape"
        ));
    };
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(format!(
            "Color({inner}) does not carry exactly three components"
        ));
    }
    let mut rgb = [0u8; 3];
    for (slot, part) in rgb.iter_mut().zip(parts) {
        let value: u16 = part
            .parse()
            .map_err(|_| format!("Color component '{part}' is not a literal integer"))?;
        if value > 255 {
            return Err(format!("Color component {value} is outside 0..=255"));
        }
        *slot = value as u8;
    }
    Ok(Some(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])))
}

/// Removes the leading `//` comment lines Crystal stores inside conditional
/// formula bodies.
fn strip_formula_comments(body: &str) -> String {
    body.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Splits `IF <condition> THEN <then> ELSE <else>` at the top level (outside
/// parentheses and string literals). `None` = the body is a bare expression.
fn split_conditional(text: &str) -> Result<Option<(String, String, String)>, String> {
    let trimmed = text.trim_start();
    if !starts_with_word(trimmed, "if") {
        return Ok(None);
    }
    let rest = &trimmed[2..];
    let (condition, after_then) = split_top_level_word(rest, "then")
        .ok_or_else(|| "IF without a top-level THEN".to_string())?;
    let (then_text, else_text) = split_top_level_word(after_then, "else")
        .ok_or_else(|| "IF without a top-level ELSE".to_string())?;
    Ok(Some((
        condition.trim().to_string(),
        then_text.trim().to_string(),
        else_text.trim().to_string(),
    )))
}

fn starts_with_word(text: &str, word: &str) -> bool {
    text.len() >= word.len()
        && text[..word.len()].eq_ignore_ascii_case(word)
        && text[word.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_')
}

fn split_top_level_word<'a>(text: &'a str, word: &str) -> Option<(String, &'a str)> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut quote = false;
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if quote {
            if byte == b'"' && (index == 0 || bytes[index - 1] != b'\\') {
                quote = false;
            }
            index += 1;
            continue;
        }
        match byte {
            b'"' => quote = true,
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0
            && byte.is_ascii_alphabetic()
            && text[index..].len() >= word.len()
            && text[index..index + word.len()].eq_ignore_ascii_case(word)
            && (index == 0 || !bytes[index - 1].is_ascii_alphanumeric() && bytes[index - 1] != b'_')
            && bytes
                .get(index + word.len())
                .is_none_or(|next| !next.is_ascii_alphanumeric() && *next != b'_')
        {
            return Some((text[..index].to_string(), &text[index + word.len()..]));
        }
        index += 1;
    }
    None
}

fn normalize_ref(raw: &str) -> String {
    raw.split('{')
        .next_back()
        .unwrap_or(raw)
        .split('}')
        .next()
        .unwrap_or(raw)
        .trim()
        .to_string()
}

/// The level-matching key a group header area and its footer share: the area
/// name with its band token (`Header`/`Footer`) removed once (the rpt-rs
/// reader convention — `Group Header 1` ↔ `Group Footer 1` pair regardless of
/// the digit suffix).
fn group_area_key(name: &str, token: &str) -> String {
    name.replacen(token, "", 1)
}

/// SummaryOperation → the fixed WP4 kind list (exact semantics only: the
/// sample/population distinction is part of the SDK names, so the mapping is
/// lossless). Count is deliberately absent: the SDK counts **non-null values**,
/// the IR `count` counts rows — a value filter dropped silently would be a
/// fake match, so Count keeps its `Open` row.
fn summary_kind(operation: &SummaryOperation) -> Option<TotalKind> {
    Some(match operation {
        SummaryOperation::Sum => TotalKind::Sum,
        SummaryOperation::Average => TotalKind::Avg,
        SummaryOperation::Maximum => TotalKind::Max,
        SummaryOperation::Minimum => TotalKind::Min,
        SummaryOperation::DistinctCount => TotalKind::CountDistinct,
        SummaryOperation::SampleVariance => TotalKind::Var,
        SummaryOperation::PopVariance => TotalKind::VarP,
        SummaryOperation::SampleStandardDeviation => TotalKind::StDev,
        SummaryOperation::PopStandardDeviation => TotalKind::StDevP,
        _ => return None,
    })
}

/// Fallback for summaries without a decoded definition: parse the raw
/// `Op ({Table.Field})` source (operation word before the parenthesis,
/// case-insensitive). A bare `{Table.Field}` with no operation word is a Sum
/// (Crystal's default summary operation).
fn parse_summary_raw(raw: &str) -> Option<(TotalKind, String)> {
    let raw = raw.trim();
    let field = normalize_ref(raw);
    if field.is_empty() {
        return None;
    }
    let op = raw
        .split('(')
        .next()
        .unwrap_or(raw)
        .split('{')
        .next()
        .unwrap_or("")
        .trim();
    let kind = if op.is_empty() {
        TotalKind::Sum
    } else {
        match op.to_ascii_lowercase().as_str() {
            "sum" => TotalKind::Sum,
            "average" | "avg" => TotalKind::Avg,
            "maximum" | "max" => TotalKind::Max,
            "minimum" | "min" => TotalKind::Min,
            "distinctcount" => TotalKind::CountDistinct,
            "samplevariance" => TotalKind::Var,
            "popvariance" => TotalKind::VarP,
            "samplestandarddeviation" => TotalKind::StDev,
            "popstandarddeviation" => TotalKind::StDevP,
            _ => return None,
        }
    };
    Some((kind, field))
}

fn strip_braces(raw: &str) -> &str {
    let raw = raw.trim();
    let raw = raw.strip_prefix('{').unwrap_or(raw);
    raw.strip_suffix('}').unwrap_or(raw).trim()
}

/// A text-object run reference: a plain field binding, a lowered formula
/// script (D014 / WP5), or a `{page}`/`{pages}` template token (WP6).
enum TextFieldRef {
    Field(String),
    Script(String),
    PageToken(&'static str),
}

/// The page-token template of a page-number special (WP6 Pagina).
fn page_number_template(special: SpecialFieldType) -> Option<&'static str> {
    match special {
        SpecialFieldType::PageNumber => Some("{page}"),
        SpecialFieldType::PageNofM => Some("{page} / {pages}"),
        SpecialFieldType::TotalPageCount => Some("{pages}"),
        _ => None,
    }
}

/// Max nesting for inlining formula references inside formulas.
const MAX_FORMULA_DEPTH: usize = 4;

/// The lowering host for Crystal formulas (Crystal and Basic syntax): the
/// `{…}` reference syntaxes map onto the cursor (docs/EXPRESSIONS.md §2.5).
struct CrystalHost<'a, 'r> {
    ctx: &'a mut Ctx<'r>,
    depth: usize,
    refs: Vec<String>,
}

impl expr::Host for CrystalHost<'_, '_> {
    fn map_ref(
        &mut self,
        at: usize,
        src: &[char],
    ) -> Option<Result<expr::parser::Mapped, expr::LowerError>> {
        let rest: String = src[at..].iter().collect();
        let rest = rest.trim_start();
        let skipped = src[at..].len() - rest.chars().count();
        if !rest.starts_with('{') {
            return None;
        }
        let close = rest.find('}')?;
        let inner = rest[1..close].trim();
        let end = at + skipped + close + 1;
        let (script, path) = match self.map_crystal_ref(inner)? {
            Ok(pair) => pair,
            Err(err) => return Some(Err(err)),
        };
        Some(Ok(expr::parser::Mapped { script, path, end }))
    }

    fn register_aggregate(&mut self, kind: TotalKind, field_path: &str, hint: &str) -> String {
        let field_path = self.ctx.catalog.canonical_root_path(field_path);
        let shape = format!("{}|{}|report|", kind.as_str(), field_path);
        let id = self.ctx.totals.ensure(
            &shape,
            Some(&crate::totals::sanitize_total_id(&format!(
                "formula-{}",
                hint
            ))),
            kind,
            &field_path,
            TotalScope::Report,
            None,
        );
        self.refs.push(field_path);
        id
    }
}

impl CrystalHost<'_, '_> {
    /// One `{…}` reference of a Crystal formula body.
    fn map_crystal_ref(
        &mut self,
        inner: &str,
    ) -> Option<Result<(String, String), expr::LowerError>> {
        let trimmed = inner.trim();
        let path = normalize_ref(trimmed);
        if let Some(special) = self.ctx.special_type_for(trimmed) {
            let alias = special_alias(special);
            return Some(match alias {
                Some(call) => Ok((call.to_string(), String::new())),
                None => Err(expr::LowerError::Open(format!(
                    "special field '{trimmed}' has no cursor alias yet"
                ))),
            });
        }
        match trimmed.chars().next()? {
            '?' => {
                // A linked subreport parameter (WP10): the parent field feeds
                // the inlined subtree — the reference lowers to the parent
                // field (a cursor call, scope-first like any field ref), or
                // the parent formula's script inlines in place (the same
                // mechanism the formula-reference arm applies; no refs — the
                // parent formula's refs already emerged at its own lowering,
                // so the nested collection inference stays untouched).
                if let Some(link) = self.ctx.link_param_for(trimmed).cloned() {
                    return Some(match link.main {
                        MainRef::Path(main_path) => {
                            let bound = self.ctx.ensure_path(&main_path, &FieldObject::default());
                            let raw = normalize_ref(&main_path);
                            self.refs.push(raw.clone());
                            // The script reads the canonical binding form; the
                            // `Mapped.path` (aggregate operands only, parser
                            // §aggregate_call) keeps the source-qualified head.
                            Ok((format!("field(\"{bound}\")"), raw))
                        }
                        MainRef::Script(script) => Ok((format!("{{ {script} }}"), String::new())),
                    });
                }
                self.ctx.ensure_path(trimmed, &FieldObject::default());
                Some(Ok((
                    format!("param(\"{}\")", path.trim_start_matches('?')),
                    String::new(),
                )))
            }
            '%' => {
                let bound = self.ctx.ensure_path(&path, &FieldObject::default());
                self.refs.push(path.clone());
                Some(Ok((format!("field(\"{bound}\")"), path)))
            }
            '#' => {
                let name = path.trim_start_matches('#');
                if let Some((kind, field_path)) = self.ctx.running_total_shape(name) {
                    let id = expr::Host::register_aggregate(self, kind, &field_path, name);
                    return Some(Ok((format!("total(\"{id}\")"), field_path)));
                }
                let bound = self.ctx.ensure_path(&path, &FieldObject::default());
                self.refs.push(path.clone());
                Some(Ok((format!("field(\"{bound}\")"), path)))
            }
            '@' => {
                if self.depth >= MAX_FORMULA_DEPTH {
                    return Some(Err(expr::LowerError::Open(format!(
                        "formula '{trimmed}' exceeds the inline depth"
                    ))));
                }
                match self.ctx.formula_script(&path, self.depth + 1) {
                    // A formula body may be a statement sequence; a block
                    // expression carries its final value into the caller.
                    Ok((script, _)) => Some(Ok((format!("{{ {script} }}"), String::new()))),
                    Err(err) => Some(Err(err)),
                }
            }
            _ => {
                let bound = self.ctx.ensure_path(trimmed, &FieldObject::default());
                // The script reads the canonical binding form; the
                // `Mapped.path` (aggregate operands only, parser
                // §aggregate_call) keeps the source-qualified head for the
                // totals row-source rule and the collection inference.
                self.refs.push(path.clone());
                Some(Ok((format!("field(\"{bound}\")"), path)))
            }
        }
    }
}

/// The cursor alias of a Crystal special field (docs/EXPRESSIONS.md §2.2).
fn special_alias(special: SpecialFieldType) -> Option<&'static str> {
    Some(match special {
        SpecialFieldType::PageNumber => "page_number()",
        SpecialFieldType::TotalPageCount => "total_pages()",
        SpecialFieldType::RecordNumber => "record_number()",
        SpecialFieldType::GroupNumber => "group_number()",
        SpecialFieldType::PrintDate => "print_date()",
        SpecialFieldType::PrintTime => "print_time()",
        SpecialFieldType::ModificationDate => "modification_date()",
        SpecialFieldType::ModificationTime => "modification_time()",
        SpecialFieldType::DataDate => "data_date()",
        SpecialFieldType::DataTime => "data_time()",
        SpecialFieldType::ReportTitle => "report_title()",
        SpecialFieldType::ReportComments => "report_comments()",
        SpecialFieldType::FileAuthor => "file_author()",
        SpecialFieldType::FilePath => "file_path()",
        SpecialFieldType::FileCreationDate => "file_creation_date()",
        SpecialFieldType::RecordSelection => "record_selection_formula()",
        SpecialFieldType::GroupSelection => "group_selection_formula()",
        _ => return None,
    })
}

fn object_kind_name(kind: &ReportObjectKind) -> &'static str {
    match kind {
        ReportObjectKind::Field(_) => "field",
        ReportObjectKind::Text(_) => "text",
        ReportObjectKind::FieldHeading(_) => "field heading",
        ReportObjectKind::Box(_) => "box",
        ReportObjectKind::Line(_) => "line",
        ReportObjectKind::Picture(_) => "picture",
        ReportObjectKind::Subreport(_) => "subreport",
        ReportObjectKind::BlobField(_) => "blob field",
        ReportObjectKind::Chart(_) => "chart",
        ReportObjectKind::CrossTab(_) => "cross-tab",
        ReportObjectKind::OlapGrid => "OLAP grid",
        ReportObjectKind::Map => "map",
        ReportObjectKind::Flash => "flash",
        ReportObjectKind::Deferred(_) => "deferred",
        ReportObjectKind::Unknown => "unknown",
    }
}

/// A subdocument that stores no content box (typed DataSet-era files leave the
/// print options at the driver default) carries no page setup of its own.
fn print_options_unset(print_options: &PrintOptions) -> bool {
    print_options.content_width.0 == 0 && print_options.content_height.0 == 0
}

fn page_setup(print_options: &PrintOptions) -> PageSetup {
    let m = &print_options.margins;
    // The declared paper size is authoritative: older reports carry a zero
    // content box (or a printer-default one) while the paper is A4, so deriving
    // the page from content + margins alone would synthesize a page smaller
    // than its own margins. Content + margins stays the fallback for the
    // driver-default paper, where no size is declared.
    let (mut w, mut h) = match paper_size_mm(print_options.paper_size) {
        Some((width, height)) => (width, height),
        None => {
            let width_tw = i64::from(print_options.content_width.0)
                + i64::from(m.left.0)
                + i64::from(m.right.0);
            let height_tw = i64::from(print_options.content_height.0)
                + i64::from(m.top.0)
                + i64::from(m.bottom.0);
            (twips_to_mm(width_tw), twips_to_mm(height_tw))
        }
    };
    if matches!(print_options.paper_orientation, PaperOrientation::Landscape) && w < h {
        std::mem::swap(&mut w, &mut h);
    }
    let size = page_size(w, h);
    PageSetup {
        size,
        margins: Margins {
            top: mm1(m.top.0),
            right: mm1(m.right.0),
            bottom: mm1(m.bottom.0),
            left: mm1(m.left.0),
        },
        running_header: None,
        running_footer: None,
        show_page_numbers: None,
        columns: None,
        grid: None,
    }
}

/// The physical dimensions of a declared paper size in millimetres (portrait
/// orientation, as the Windows SDK defines it). `None` means the report left
/// the paper to the driver, so the content box + margins define the page.
fn paper_size_mm(paper: rpt_model::PaperSize) -> Option<(f64, f64)> {
    use rpt_model::PaperSize as P;
    Some(match paper {
        P::PaperLetter | P::PaperLetterSmall | P::PaperNote => (215.9, 279.4),
        P::PaperTabloid | P::Paper11x17 => (279.4, 431.8),
        P::PaperLedger => (431.8, 279.4),
        P::PaperLegal => (215.9, 355.6),
        P::PaperStatement => (139.7, 215.9),
        P::PaperExecutive => (184.15, 266.7),
        P::PaperA3 => (297.0, 420.0),
        P::PaperA4 | P::PaperA4Small => (210.0, 297.0),
        P::PaperA5 => (148.0, 210.0),
        P::PaperB4 => (250.0, 354.0),
        P::PaperB5 => (182.0, 257.0),
        P::PaperFolio => (215.9, 330.2),
        P::PaperQuarto => (215.0, 275.0),
        P::Paper10x14 => (254.0, 355.6),
        P::PaperEnvelope9 => (98.4, 225.4),
        P::PaperEnvelope10 => (104.8, 241.3),
        P::PaperEnvelope11 => (114.3, 263.5),
        P::PaperEnvelope12 => (120.7, 279.4),
        P::PaperEnvelope14 => (127.0, 292.1),
        P::PaperCsheet => (431.8, 558.8),
        P::PaperDsheet => (558.8, 863.6),
        P::PaperEsheet => (863.6, 1117.6),
        P::PaperEnvelopeDL => (110.0, 220.0),
        P::PaperEnvelopeC5 => (162.0, 229.0),
        P::PaperEnvelopeC3 => (324.0, 458.0),
        P::PaperEnvelopeC4 => (229.0, 324.0),
        P::PaperEnvelopeC6 => (114.0, 162.0),
        P::PaperEnvelopeC65 => (114.0, 229.0),
        P::PaperEnvelopeB4 => (250.0, 353.0),
        P::PaperEnvelopeB5 => (176.0, 250.0),
        P::PaperEnvelopeB6 => (176.0, 125.0),
        P::PaperEnvelopeItaly => (110.0, 230.0),
        P::PaperEnvelopeMonarch => (98.4, 190.5),
        P::PaperEnvelopePersonal => (92.1, 165.1),
        P::PaperFanfoldUS => (377.8, 279.4),
        P::PaperFanfoldStdGerman => (215.9, 304.8),
        P::PaperFanfoldLegalGerman => (215.9, 330.2),
        P::DefaultPaperSize | P::Code(_) => return None,
    })
}

fn twips_to_mm(twips: i64) -> f64 {
    (twips as f64) * 25.4 / 1440.0
}

fn mm1(twips: i32) -> Mm {
    mm(twips_to_mm(i64::from(twips)))
}

fn normalize_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

// ---------------------------------------------------------------------------
// WP6 Formato: Crystal FieldFormat -> closed token grammar
// ---------------------------------------------------------------------------

/// Parameter metadata extracted from a decoded `ParameterField` (WP6 Parametri:
/// `prompt`, `default`, `multi`).
struct ParamExtras {
    prompt: Option<String>,
    default: Option<serde_json::Value>,
    multi: Option<bool>,
}

impl ParamExtras {
    fn into_parts(self) -> (Option<String>, Option<serde_json::Value>, Option<bool>) {
        (self.prompt, self.default, self.multi)
    }
}

fn parameter_extras(pf: &rpt_model::ParameterField, ledger: &mut LossLedger) -> ParamExtras {
    let name = pf
        .prompt_text
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("parameter");
    // The default value: the first saved initial value, else the first pick-list
    // entry — only ever a discrete non-range value. The whole pick list and
    // range values stay `Open` (the IR carries one scalar default, not a list).
    let candidates = pf
        .initial_values
        .iter()
        .chain(pf.default_values.iter())
        .collect::<Vec<_>>();
    let mut default = None;
    for value in &candidates {
        if value.range.is_some() {
            ledger
                .open(
                    "loss.param.defaults",
                    name.to_string(),
                    "range default values map to a single scalar default only; the range is dropped",
                )
                .with_payload(value.value.clone());
            continue;
        }
        if default.is_none() {
            default = parameter_value(&value.value, pf.value_kind, name, ledger);
        }
    }
    if pf.default_values.len() > 1 {
        let list = pf
            .default_values
            .iter()
            .map(|v| v.value.clone())
            .collect::<Vec<_>>()
            .join(", ");
        ledger
            .open(
                "loss.param.defaults",
                name.to_string(),
                "the discrete pick list has no IR shape; the prompt carries a single default value",
            )
            .with_payload(list);
    }
    ParamExtras {
        prompt: pf.prompt_text.clone().filter(|s| !s.trim().is_empty()),
        default,
        multi: pf.allow_multiple_values.then_some(true),
    }
}

/// A stored parameter literal (`ParameterValue.value`) typed by
/// `ParameterValueKind`. Numbers are the shortest decimal that reads back;
/// dates are `Date(YYYY,MM,DD)` literals — unparseable literals stay `Open`
/// with the raw payload and no default.
fn parameter_value(
    raw: &str,
    kind: rpt_model::ParameterValueKind,
    name: &str,
    ledger: &mut LossLedger,
) -> Option<serde_json::Value> {
    use rpt_model::ParameterValueKind as K;
    let mut open = |message: String| {
        ledger
            .open("loss.param.defaults", name.to_string(), message)
            .with_payload(raw.to_string());
    };
    match kind {
        K::StringParameter => Some(serde_json::Value::String(raw.to_string())),
        K::NumberParameter | K::CurrencyParameter => raw
            .parse::<f64>()
            .ok()
            .and_then(|v| serde_json::Number::from_f64(v).map(serde_json::Value::Number))
            .or_else(|| {
                open(format!(
                    "numeric parameter default {raw:?} is not a decimal literal"
                ));
                None
            }),
        K::BooleanParameter => raw
            .parse::<bool>()
            .map(serde_json::Value::Bool)
            .ok()
            .or_else(|| {
                open(format!(
                    "boolean parameter default {raw:?} is not a boolean literal"
                ));
                None
            }),
        K::DateParameter => crystal_date_literal(raw, "Date", 3)
            .map(serde_json::Value::String)
            .or_else(|| {
                open(format!(
                    "date parameter default {raw:?} is not a Date(Y,M,D) literal"
                ));
                None
            }),
        K::DateTimeParameter => crystal_date_literal(raw, "DateTime", 6)
            .map(serde_json::Value::String)
            .or_else(|| {
                open(format!(
                    "datetime parameter default {raw:?} is not a DateTime(Y,M,D,H,M,S) literal"
                ));
                None
            }),
        K::TimeParameter => {
            open("time parameter defaults have no IR shape; the default is dropped".to_string());
            None
        }
        _ => {
            open(format!(
                "parameter value kind {:?} has no literal parser; the default is dropped",
                kind
            ));
            None
        }
    }
}

/// `Date(2024,03,05)`-style literals to ISO; `DateTime(Y,M,D,H,M,S)` gains a
/// `THH:mm:ss` tail. Anything else fails.
fn crystal_date_literal(raw: &str, prefix: &str, parts_len: usize) -> Option<String> {
    let inner = raw
        .trim()
        .strip_prefix(prefix)?
        .strip_prefix('(')?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != parts_len {
        return None;
    }
    let nums: Vec<i64> = parts
        .iter()
        .map(|p| p.parse::<i64>().ok())
        .collect::<Option<Vec<_>>>()?;
    if nums.iter().any(|n| *n < 0) {
        return None;
    }
    if parts_len == 3 {
        let (y, m, d) = (nums[0], nums[1], nums[2]);
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return None;
        }
        return Some(format!("{y:04}-{m:02}-{d:02}"));
    }
    let (y, mo, d, h, mi, s) = (nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 59 {
        return None;
    }
    Some(format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}"))
}

/// The effective display format of a bound field (WP6 Formato): the stored
/// `FieldFormat` leaf when present, else the Crystal value-type defaults
/// (numbers `#,##0.00`, booleans `True/False`). Unmappable tokens keep their
/// `Open` rows; the raw value stays visible.
fn crystal_format(
    model: Option<&rpt_model::FieldFormat>,
    kind: FieldType,
    ledger: &mut LossLedger,
    source_ref: &str,
) -> Option<FieldFormat> {
    match kind {
        FieldType::Number => {
            let numeric = match model {
                Some(m) => crystal_numeric_slot(m),
                None => rpt_model::NumericFieldFormat::default(),
            };
            crystal_numeric_format(&numeric, ledger, source_ref)
        }
        FieldType::Boolean => {
            let output = model.map(|m| m.boolean.output_type).unwrap_or_default();
            let token = match output {
                BooleanOutputType::TrueOrFalse => "trueFalse",
                BooleanOutputType::TOrF => "tF",
                BooleanOutputType::YesOrNo => "yesNo",
                BooleanOutputType::YOrN => "yN",
                BooleanOutputType::OneOrZero => "oneZero",
                rpt_model::BooleanOutputType::Other(code) => {
                    ledger
                        .open(
                            "loss.format.patterns",
                            source_ref.to_string(),
                            format!("boolean output type code {code} has no token; the raw value renders"),
                        )
                        .with_payload(format!("BooleanOutputType={code}"));
                    return None;
                }
            };
            Some(FieldFormat::new(
                rpt_core::FormatKind::Boolean,
                token.to_string(),
            ))
        }
        FieldType::Date => {
            let Some(m) = model else {
                return None; // locale-resolved dates render raw (no invented format)
            };
            crystal_date_format(&m.date, ledger, source_ref)
        }
        FieldType::String => None,
    }
}

/// The numeric slot the engine applies: the currency slot only when the plain
/// one is the default and the currency one is not.
fn crystal_numeric_slot(m: &rpt_model::FieldFormat) -> rpt_model::NumericFieldFormat {
    let numeric_is_default = m.numeric == rpt_model::NumericFieldFormat::default();
    let currency_differs = m.currency_numeric != rpt_model::NumericFieldFormat::default();
    if numeric_is_default && currency_differs {
        m.currency_numeric.clone()
    } else {
        m.numeric.clone()
    }
}

fn crystal_numeric_format(
    slot: &rpt_model::NumericFieldFormat,
    ledger: &mut LossLedger,
    source_ref: &str,
) -> Option<FieldFormat> {
    let mut open = |detail: String| {
        ledger
            .open("loss.format.patterns", source_ref.to_string(), detail)
            .with_payload(format!("{slot:?}"));
    };
    if slot.one_currency_symbol_per_page {
        // Page-scoped: the symbol appears on the first value of each page, a
        // page-level construct the closed pattern grammar cannot represent.
        open("one currency symbol per page is page-scoped and has no token".to_string());
        return None;
    }
    if !slot.use_lead_zero && slot.decimal_places > 0 {
        open("leading-zero suppression has no token".to_string());
        return None;
    }
    if slot.decimal_places < 0 {
        open(format!(
            "negative decimal count {} is not a display format",
            slot.decimal_places
        ));
        return None;
    }
    // A zero-value string only matters when zero is not suppressed; with
    // `suppressIfZero` the field renders empty and the literal never shows.
    let zero = slot.zero_value_string.trim();
    if !slot.suppress_if_zero && !zero.is_empty() && zero != "<Default Format>" {
        open(format!("zero-value string {zero:?} has no token"));
        return None;
    }
    // The separators are self-describing in the pattern grammar: `#.##0,00`
    // (decimal comma, dot grouping) is as valid as `#,##0.00`. The source's
    // own symbols ride the pattern, so the rendered value keeps them.
    let decimal = slot
        .decimal_symbol
        .chars()
        .next()
        .filter(|c| *c == '.' || *c == ',')
        .unwrap_or('.');
    let grouping = slot
        .thousand_symbol
        .chars()
        .next()
        .filter(|c| *c == '.' || *c == ',')
        .unwrap_or(',');
    if decimal == grouping {
        open(format!(
            "decimal and thousands symbols are both {decimal:?}; the pattern grammar needs distinct separators"
        ));
        return None;
    }
    let decimals = slot.decimal_places.max(0) as usize;
    let core = if slot.thousands_separator {
        format!("#{grouping}##0")
    } else {
        "0".to_string()
    };
    let core = if decimals > 0 {
        format!("{core}{decimal}{}", "0".repeat(decimals))
    } else {
        core
    };
    let (symbol, leading) = match slot.currency_symbol {
        CurrencySymbolFormat::NoSymbol => (None, true),
        CurrencySymbolFormat::FixedSymbol | CurrencySymbolFormat::FloatingSymbol => {
            let text = slot.currency_symbol_text.trim();
            if text.is_empty() {
                (None, true)
            } else {
                use rpt_model::CurrencyPosition as P;
                (
                    Some(text.to_string()),
                    !matches!(
                        slot.currency_position,
                        P::TrailingCurrencyInsideNegative | P::TrailingCurrencyOutsideNegative
                    ),
                )
            }
        }
        rpt_model::CurrencySymbolFormat::Other(code) => {
            open(format!("currency symbol format code {code} has no token"));
            return None;
        }
    };
    let positive = match symbol {
        Some(text) if leading => format!("'{text}'{core}"),
        Some(text) => format!("{core}'{text}'"),
        None => core,
    };
    // PR4 negative sections: the bracketed presentation wraps the positive
    // section in ASCII parentheses; the section renders the magnitude.
    let pattern = match slot.negative {
        NegativeFormat::NotNegative | NegativeFormat::LeadingMinus => positive,
        NegativeFormat::Bracketed => format!("{positive};({positive})"),
        NegativeFormat::TrailingMinus => {
            open("negative format TrailingMinus has no token; the raw value renders".to_string());
            return None;
        }
        NegativeFormat::Other(code) => {
            open(format!("negative format code {code} has no token"));
            return None;
        }
    };
    rpt_core::check_format_pattern(rpt_core::FormatKind::Number, &pattern)
        .ok()
        .map(|_| FieldFormat {
            kind: rpt_core::FormatKind::Number,
            pattern,
            suppress_if_zero: slot.suppress_if_zero,
            reverse_sign: slot.display_reverse_sign,
        })
}

/// The stored date format (explicit, non-locale fields) composed from the
/// element enums and literal separators. Locale-resolved (system-default)
/// fields and era/calendar decorations stay `Open`; the weekday element lowers
/// to `ddd`/`dddd` with its stored position/enclosure/separator (PR4).
fn crystal_date_format(
    f: &rpt_model::DateFieldFormat,
    ledger: &mut LossLedger,
    source_ref: &str,
) -> Option<FieldFormat> {
    let mut open = |detail: String| {
        ledger
            .open("loss.format.patterns", source_ref.to_string(), detail)
            .with_payload(format!("{f:?}"));
    };
    if f.system_default != DateSystemDefaultType::NotUsingWindowsDefaults {
        // The source genuinely stores no format: the Windows locale pattern is
        // a host setting, not source information. The neutral value renders
        // raw and the decision is a typed diagnostic, never a coverage row.
        ledger.diagnostic(
            "decode.date-default",
            source_ref.to_string(),
            "the source stores no date format (host Windows default); the neutral value renders raw",
        );
        return None;
    }
    let weekday = match f.day_of_week {
        DayOfWeekFormat::ShortDayOfWeek => Some("ddd"),
        DayOfWeekFormat::LongDayOfWeek => Some("dddd"),
        DayOfWeekFormat::NoDayOfWeek => None,
        DayOfWeekFormat::Other(code) => {
            open(format!("weekday format code {code} has no token"));
            return None;
        }
    };
    let year = match f.year {
        YearFormat::ShortYear => Some("yy"),
        YearFormat::LongYear => Some("yyyy"),
        YearFormat::NoYear => None,
        _ => {
            open("unknown year element".to_string());
            return None;
        }
    };
    let month = match f.month {
        MonthFormat::NumericMonth => Some("M"),
        MonthFormat::LeadingZeroNumericMonth => Some("MM"),
        MonthFormat::ShortMonth => Some("MMM"),
        MonthFormat::LongMonth => Some("MMMM"),
        MonthFormat::NoMonth => None,
        _ => {
            open("unknown month element".to_string());
            return None;
        }
    };
    let day = match f.day {
        DayFormat::NumericDay => Some("d"),
        DayFormat::LeadingZeroNumericDay => Some("dd"),
        DayFormat::NoDay => None,
        _ => {
            open("unknown day element".to_string());
            return None;
        }
    };
    let mut elements: Vec<&str> = Vec::new();
    match f.date_order {
        DateOrder::YearMonthDay => {
            elements.extend(year.into_iter().chain(month).chain(day));
        }
        DateOrder::DayMonthYear => {
            elements.extend(day.into_iter().chain(month).chain(year));
        }
        DateOrder::MonthDayYear => {
            elements.extend(month.into_iter().chain(day).chain(year));
        }
        _ => {
            open("unknown date order".to_string());
            return None;
        }
    }
    if elements.is_empty() {
        open("the stored date format shows no date element".to_string());
        return None;
    }
    let mut elements_part = String::new();
    elements_part.push_str(elements[0]);
    if elements.len() > 1 {
        elements_part.push_str(&f.first_separator);
        elements_part.push_str(elements[1]);
    }
    if elements.len() > 2 {
        elements_part.push_str(&f.second_separator);
        elements_part.push_str(elements[2]);
    }
    let pattern = match weekday {
        None => format!(
            "{}{}{}",
            f.prefix_separator, elements_part, f.suffix_separator
        ),
        Some(weekday) => {
            let (open_bracket, close_bracket) = match f.day_of_week_enclosure {
                rpt_model::DayOfWeekEnclosure::NotEnclosed => ("", ""),
                rpt_model::DayOfWeekEnclosure::InParentheses => ("(", ")"),
                rpt_model::DayOfWeekEnclosure::InFWParentheses => ("（", "）"),
                rpt_model::DayOfWeekEnclosure::InSquareBrackets => ("[", "]"),
                rpt_model::DayOfWeekEnclosure::InFWSquareBrackets => ("［", "］"),
                rpt_model::DayOfWeekEnclosure::Other(code) => {
                    open(format!("weekday enclosure code {code} has no token"));
                    return None;
                }
            };
            let weekday_part = format!("{open_bracket}{weekday}{close_bracket}");
            match f.day_of_week_position {
                rpt_model::DayOfWeekPosition::LeadingPosition => format!(
                    "{}{}{}{}{}",
                    f.prefix_separator,
                    weekday_part,
                    f.day_of_week_separator,
                    elements_part,
                    f.suffix_separator
                ),
                rpt_model::DayOfWeekPosition::TrailingPosition => format!(
                    "{}{}{}{}{}",
                    f.prefix_separator,
                    elements_part,
                    f.day_of_week_separator,
                    weekday_part,
                    f.suffix_separator
                ),
                rpt_model::DayOfWeekPosition::Other(code) => {
                    open(format!("weekday position code {code} has no token"));
                    return None;
                }
            }
        }
    };
    match rpt_core::check_format_pattern(rpt_core::FormatKind::Date, &pattern) {
        Ok(()) => Some(FieldFormat::new(rpt_core::FormatKind::Date, pattern)),
        Err(_) => {
            open("the stored date separators are outside the closed token grammar".to_string());
            None
        }
    }
}
