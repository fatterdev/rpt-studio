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

use rpt_core::v2::{ChartKind, ChartSeries, Field, GroupDef, Node, PageSetup, Role, TotalDef};
use rpt_core::{
    BorderLineStyle, BorderSide, Expr, FieldFormat, FieldType, HAlign, Margins, Mm, NodeId,
    NodeKind, NodeStyle, RunStyle, SortDir, TextRun, TotalKind, TotalScope, VAlign, units,
};
use rpt_model::{
    Area, AreaSectionKind, BooleanOutputType, CurrencySymbolFormat, DateOrder,
    DateSystemDefaultType, DayFormat, DayOfWeekFormat, FieldKindData, FieldObject, FieldRefKind,
    FieldValueType, MonthFormat, NegativeFormat, PaperOrientation, PrintOptions, Report,
    ReportObject, ReportObjectKind, Section, SpecialFieldType, SummaryOperation, TextObject,
    VerticalAlignment, YearFormat,
};

use crate::expr;
use crate::totals::TotalRegistry;
use crate::util::{
    IdAlloc, band_role_section, band_section, content_box_mm, frame_um, framed_section, mm,
    non_empty, page_size, round1, sanitize_alias,
};
use crate::v2build;
use crate::{ImportedProject, LossLedger, out_of_scope};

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

pub fn import_crystal(report: &Report, options: &CrystalImportOptions) -> ImportedProject {
    import_at_depth(report, &options.source_name, &options.decode_notes, 0, &[])
}

fn import_at_depth(
    report: &Report,
    source_name: &str,
    decode_notes: &[String],
    depth: usize,
    links: &[LinkParam],
) -> ImportedProject {
    let mut ledger = LossLedger::new();
    for (i, note) in decode_notes.iter().enumerate() {
        ledger.decode(
            "loss.decode.stage",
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

    let page = page_setup(&report.print_options);
    let catalog = FieldCatalog::build(report, &mut ledger);
    let (content_w_mm, content_h_mm) = content_box_mm(&page);

    let mut ctx = Ctx {
        report,
        ledger,
        catalog,
        totals: TotalRegistry::new(),
        asset_index: std::collections::HashMap::new(),
        data_sources: v2build::DataSources::default(),
        content_w_um: units::mm_to_um(content_w_mm),
        content_h_um: units::mm_to_um(content_h_mm),
        flat_text_noted: false,
        mapping_detail: false,
        mapping_group_level: None,
        style_map_noted: HashSet::new(),
        ids: IdAlloc::default(),
        depth,
        links: links.to_vec(),
    };

    // The report's command tables carry the SQL text: declare it inert in
    // `dataSources[]` (rpts-v2 §9); execution stays with the host (D010).
    for table in &report.database.tables {
        let Some(command) = table
            .command_text
            .as_deref()
            .map(str::trim)
            .filter(|command| !command.is_empty())
        else {
            continue;
        };
        let hint = non_empty(&table.alias)
            .or_else(|| non_empty(&table.name))
            .unwrap_or("command");
        ctx.data_sources.declare(
            hint,
            "sql",
            Some(format!("Crystal command table '{hint}'")),
            Some(command.to_string()),
        );
    }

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

    let mut ledger = ctx.ledger;
    if document.children.is_none() {
        ledger.decode(
            "loss.meta.empty-body",
            "document",
            "no body content was mapped; check the page-band roles or the open-loss notes",
        );
    }

    let ir = v2build::project(
        meta,
        page_setup,
        ctx.catalog.fields,
        document,
        ctx.totals.finish(),
        ctx.data_sources.into_vec(),
        Vec::new(),
    );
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
    flat_text_noted: bool,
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
        let key = normalize_ref(raw_key);
        if key.is_empty() {
            return None;
        }
        self.report
            .data_definition
            .groups
            .iter()
            .position(|g| normalize_ref(&g.condition_field).eq_ignore_ascii_case(&key))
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
        // A group lowers when its key is a plain field value: period
        // (date/time/boolean condition) and specified/hierarchical grouping
        // stay `Open` — the key buckets by more than a field value.
        let lowerable: Vec<bool> = self
            .report
            .data_definition
            .groups
            .iter()
            .map(|g| {
                g.date_condition.is_none()
                    && g.hierarchical.is_empty()
                    && g.hierarchical_options.is_none()
            })
            .collect();
        for (level, group) in self.report.data_definition.groups.iter().enumerate() {
            if lowerable[level] {
                continue;
            }
            let reason = if group.date_condition.is_some() {
                "period grouping (date/time/boolean condition)"
            } else if !group.hierarchical.is_empty() {
                "specified-order grouping"
            } else {
                "hierarchical grouping"
            };
            self.ledger
                .open(
                    "loss.group.key",
                    format!("group[{level}]"),
                    format!("group {level}: {reason} does not lower to a field-value key"),
                )
                .with_payload(group.condition_field.clone());
        }

        // Group bands collected per level: (children, band height in µm).
        let mut header_bands: Vec<Option<(Vec<Node>, i64)>> = vec![None; group_count];
        let mut footer_bands: Vec<Option<(Vec<Node>, i64)>> = vec![None; group_count];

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
                    // its honest row.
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

        let groups = self.build_groups(&mut header_bands, &mut footer_bands);
        let any_pending_bands = header_bands
            .iter()
            .chain(footer_bands.iter())
            .any(|band| band.is_some());
        // The record selection (D014 / WP11, docs/FORMAT.md §Filters): the
        // report-level boolean lowers into the detail repeat's row filter.
        let record_filter = self.record_selection_filter();

        if !detail_children.is_empty() {
            let (collection, alias) = self.choose_collection(&detail_refs);
            let id = self.ids.alloc("detail");
            let node = v2build::node(id, NodeKind::Repeat)
                .with_children(detail_children)
                .with_frame(frame_um(0, 0, self.content_w_um, detail_height))
                .with_repeat(v2build::repeat(collection, alias, groups, record_filter));
            out.push(node);
        } else if !groups.is_empty() || any_pending_bands || record_filter.is_some() {
            // Groups (or their bands), or a lowered record selection without a
            // detail repeat cannot attach: every lowered construct keeps an
            // honest row.
            for group in &groups {
                self.ledger.open(
                    "loss.group.key",
                    format!("group {}", group.id),
                    "group lowered but the report has no detail repeat; dropped",
                );
            }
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
    /// level; unmappable sort/options keep their honest rows. Bands pending
    /// for an unlowerable group stay in the slots and keep their rows.
    fn build_groups(
        &mut self,
        header_bands: &mut [Option<(Vec<Node>, i64)>],
        footer_bands: &mut [Option<(Vec<Node>, i64)>],
    ) -> Vec<GroupDef> {
        use rpt_model::SortDirection;
        let mut out = Vec::new();
        let groups = &self.report.data_definition.groups;
        for (level, group) in groups.iter().enumerate() {
            if group.date_condition.is_some()
                || !group.hierarchical.is_empty()
                || group.hierarchical_options.is_some()
            {
                continue;
            }
            // Unmapped pagination options stay visible (WP8 scope: bands and
            // ordering; keep-together / per-page caps are not represented).
            if group.area_format.keep_group_together {
                self.ledger.open(
                    "loss.group.options",
                    format!("group[{}]", level + 1),
                    "group keep-together is not represented; the paginator breaks whole rows",
                );
            }
            if group.area_format.visible_groups_per_page != 0 {
                self.ledger.open(
                    "loss.group.options",
                    format!("group[{}]", level + 1),
                    format!(
                        "group visible-groups-per-page cap {} is not represented",
                        group.area_format.visible_groups_per_page
                    ),
                );
            }
            let sort_dir = match group.sort.direction {
                SortDirection::AscendingOrder => SortDir::Asc,
                SortDirection::DescendingOrder => SortDir::Desc,
                SortDirection::NoSortOrder => SortDir::None,
                rpt_model::SortDirection::TopNOrder | rpt_model::SortDirection::BottomNOrder => {
                    // The Top/Bottom-N order rides the summary-based group sort
                    // (sort.topn): the key order the IR can express stays
                    // unsorted, the row keeps the honest note.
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
            let key_path = normalize_ref(&group.condition_field);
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
                sort_dir,
                repeat_header: group.area_format.repeat_group_header,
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
                ReportObjectKind::FieldHeading(heading) => {
                    let id = self.ids.alloc(&object.name);
                    let mut node = v2build::text(id, heading.text.clone(), frame);
                    node.style_hints = self.style_hints(object, &heading.font_color, None);
                    out.push(node);
                }
                ReportObjectKind::Subreport(sub) => {
                    match self.subreport_node(
                        &object.name,
                        &sub.subreport_name,
                        &sub.links,
                        frame.clone(),
                    ) {
                        Some(node) => out.push(node),
                        None => out.push(placeholder_node(
                            &mut self.ids,
                            &object.name,
                            &sub.subreport_name,
                            frame,
                        )),
                    }
                }
                ReportObjectKind::CrossTab(ct) => {
                    match self.crosstab_node(&object.name, &ct, &frame, refs) {
                        Some(node) => out.push(node),
                        None => {
                            self.drop_object(&object.name, &ReportObjectKind::CrossTab(ct.clone()))
                        }
                    }
                }
                ReportObjectKind::Chart(chart) => {
                    match self.chart_node(&object.name, &chart, &frame, refs) {
                        Some(node) => out.push(node),
                        None => {
                            self.drop_object(&object.name, &ReportObjectKind::Chart(chart.clone()))
                        }
                    }
                }
                ReportObjectKind::Line(line) => {
                    // A diagonal line has no bordered-frame representation
                    // (the plan's WP3 closure is line/rect as axis-aligned
                    // borders): keep the honest Open row with the geometry.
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
                    let node = self.box_shape_node(object, &shape.shape, frame);
                    let node_id = node.id.clone();
                    out.push(node);
                    // Rounded corners are not part of the bordered frame: the
                    // box lowers square and the rounding keeps an honest row.
                    if shape.corner_ellipse_width.0 > 0 || shape.corner_ellipse_height.0 > 0 {
                        self.ledger
                            .open(
                                "loss.geometry.shapes",
                                object.name.clone(),
                                format!(
                                    "object '{}' (box) has rounded corners; the bordered frame is square",
                                    object.name
                                ),
                            )
                            .with_payload(format!(
                                "corner ellipse {}x{} twips",
                                shape.corner_ellipse_width.0, shape.corner_ellipse_height.0
                            ))
                            .with_node_ids(vec![node_id.to_string()]);
                    }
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
        shape: &rpt_model::DrawingShape,
        frame: rpt_core::Frame,
    ) -> Node {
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
        self.shape_text_node(object, frame, style)
    }

    fn shape_text_node(
        &mut self,
        object: &ReportObject,
        frame: rpt_core::Frame,
        style: NodeStyle,
    ) -> Node {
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
    /// honest `Open` row like every placed summary. The grand-total levels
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
        // not execute keep ONE consolidated honest row — never one row per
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
        let row_key_path = normalize_ref(&row_dim.field_ref);
        let col_key_path = normalize_ref(&col_dim.field_ref);
        let measure_path = normalize_ref(&measure.field);
        for path in [&row_key_path, &col_key_path] {
            let synthetic = FieldObject {
                data_source: path.clone(),
                ref_kind: FieldRefKind::DatabaseField,
                ..FieldObject::default()
            };
            self.catalog.ensure_path(path, &synthetic, &mut self.ledger);
            refs.push(path.clone());
        }
        if !measure_path.is_empty() {
            let synthetic = FieldObject {
                data_source: measure_path.clone(),
                ref_kind: FieldRefKind::DatabaseField,
                ..FieldObject::default()
            };
            self.catalog
                .ensure_path(&measure_path, &synthetic, &mut self.ledger);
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
    /// keeps its honest `Open` row. Category period bucketing, formula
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
        let measure_path = normalize_ref(data_refs[0]);
        if measure_path.starts_with('@') {
            return open(
                format!(
                    "chart value is a formula ({measure_path}); the closed shape aggregates a plain field path"
                ),
                measure_path.clone(),
            );
        }
        // The measure operation is attributed like a cross-tab measure: the
        // decode can name it only when the report carries exactly one summary
        // definition over the value field (Crystal's `Count` keeps the
        // placed-summary rationale — the SDK counts non-null values).
        let measures = rpt_model::crosstab_measures(self.report);
        let agg = match measures.as_slice() {
            [measure] if normalize_ref(&measure.field) == measure_path => {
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
            data_source: category_raw.clone(),
            ref_kind: FieldRefKind::DatabaseField,
            ..FieldObject::default()
        };
        self.catalog
            .ensure_path(&category_raw, &synthetic, &mut self.ledger);
        refs.push(category_raw.clone());
        let synthetic = FieldObject {
            data_source: measure_path.clone(),
            ref_kind: FieldRefKind::DatabaseField,
            ..FieldObject::default()
        };
        self.catalog
            .ensure_path(&measure_path, &synthetic, &mut self.ledger);
        refs.push(measure_path.clone());
        let id = self.ids.alloc(object_name);
        let mut node = v2build::node(id, NodeKind::Chart).with_frame(frame.clone());
        node.chart = Some(v2build::chart(
            kind,
            category_raw,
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
    /// side) keeps its honest `Open` row — never dropped silently. Duplicate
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
                        // keeps its honest Open row.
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
    /// placement without data (honest empty box, no row); a non-image payload
    /// (metafile/object) keeps its `Open` row with the hash as the payload.
    fn picture_node(
        &mut self,
        object: &ReportObject,
        picture: &rpt_model::PictureObject,
        frame: rpt_core::Frame,
    ) -> Option<Node> {
        // The runtime graphic-swap formula swaps the picture per row — a data
        // dependency the static asset shape cannot carry: the row stays Open.
        if let Some(formula) = &picture.location_formula {
            self.ledger
                .open(
                    "loss.kind.image",
                    object.name.clone(),
                    "the picture swaps at runtime through a graphic-location formula; the static asset shape cannot carry it",
                )
                .with_payload(formula.0.clone());
        }
        // Cropping lives outside the image shape: one honest row when set.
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
        if picture.data.is_empty() {
            // A placement whose bytes the source does not carry: the IR
            // represents exactly that (an image box without data).
            return Some(v2build::image(id, None, frame));
        }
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
        let Some(bytes) = bytes else {
            return Some(v2build::image(id, None, frame));
        };
        let source = self.asset_for(&bytes, mime);
        Some(v2build::image(id, Some(source), frame))
    }

    // -- rich runs (D014 / WP9, docs/FORMAT.md §Runs) ------------------------

    /// One run's style overrides over the object font (the closed grammar —
    /// `strikethrough` and the character spacing stay `Open` on the run).
    fn run_style_for(
        &mut self,
        object: &ReportObject,
        run: &rpt_model::TextRun,
    ) -> Option<RunStyle> {
        let font = run.font.as_ref()?;
        let mut style = RunStyle::default();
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
            self.ledger
                .open(
                    "loss.kind.rich-text",
                    object.name.clone(),
                    "run strikethrough stays outside the closed run-style grammar",
                )
                .with_payload("strikethrough");
        }
        if run.character_spacing.0 != 0 {
            self.ledger
                .open(
                    "loss.kind.rich-text",
                    object.name.clone(),
                    "run character spacing stays outside the closed run-style grammar",
                )
                .with_payload(format!("characterSpacing={}", run.character_spacing.0));
        }
        Some(style).filter(|s| !s.is_empty())
    }

    /// Paragraph attributes outside the run shape (indent, line spacing) keep
    /// their honest rows.
    fn note_paragraph_attributes(
        &mut self,
        object: &ReportObject,
        paragraph: &rpt_model::Paragraph,
    ) {
        if paragraph.indent.left_indent.0 != 0 {
            self.ledger
                .open(
                    "loss.kind.rich-text",
                    object.name.clone(),
                    "paragraph indent stays outside the run shape; the paragraph renders flush",
                )
                .with_payload(format!("leftIndent={}", paragraph.indent.left_indent.0));
        }
        match paragraph.indent.line_spacing.multiple() {
            Some(1.0) | None => {}
            Some(ratio) => {
                self.ledger
                    .open(
                        "loss.kind.rich-text",
                        object.name.clone(),
                        "paragraph line spacing stays outside the run shape; the natural line height renders",
                    )
                    .with_payload(format!("lineSpacing={ratio}"));
            }
        }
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
            self.ledger.decode(
                "loss.decode.fallback",
                object.name.clone(),
                format!(
                    "field object '{}' with empty data source dropped",
                    object.name
                ),
            );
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
                    let path = self
                        .catalog
                        .ensure_path(&main_path, field, &mut self.ledger);
                    // The inference refs keep the source-qualified head: the
                    // repeat's collection inference matches declared tables
                    // (WP4 follow-up), never the canonical binding form.
                    refs.push(normalize_ref(&main_path));
                    Some(self.bound_node(
                        object,
                        NodeKind::Field,
                        &path,
                        field.format.as_ref(),
                        &field.font_color,
                        None,
                        frame,
                    ))
                }
                MainRef::Script(script) => {
                    Some(self.script_node(object, &script, &field.font_color, None, frame))
                }
            };
        }
        let path = self.catalog.ensure_path(raw, field, &mut self.ledger);
        // Inference refs keep the source-qualified head: the detail repeat's
        // collection inference matches declared tables, never the canonical
        // binding form (WP4 follow-up).
        refs.push(normalize_ref(raw));
        Some(self.bound_node(
            object,
            NodeKind::Field,
            &path,
            field.format.as_ref(),
            &field.font_color,
            None,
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
        let path = self.catalog.ensure_path(raw, field, &mut self.ledger);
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
                &field.font_color,
                None,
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
                        Some(normalize_ref(&group.condition_field)),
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
            &field.font_color,
            None,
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
                if !field_path.is_empty() && def.secondary_summarized_field.trim().is_empty() {
                    if let Some(kind) = summary_kind(&def.operation) {
                        return Some((kind, field_path));
                    }
                }
                return None;
            }
        }
        parse_summary_raw(raw)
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
        if let expr::LowerError::Open(message) = error {
            if message.starts_with("EMPTY-BODY") {
                self.ledger.decode(
                    "loss.decode.fallback",
                    object_name.to_string(),
                    format!(
                        "formula '{raw}' {context} has an empty body; the node renders the honest placeholder"
                    ),
                );
                return;
            }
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
    /// that does not lower keeps the honest `loss.filter.expression` Open row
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
            return Some((TotalKind::RunningValue, field_path));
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
            let field_path = normalize_ref(&def.summarized_field);
            if def.operation == SummaryOperation::Sum
                && def.evaluation == rpt_model::EvaluationConditionType::NoCondition
                && def.reset == rpt_model::ResetConditionType::NoCondition
                && !field_path.is_empty()
            {
                self.catalog
                    .ensure_path(&field_path, field, &mut self.ledger);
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
            {
                if let Some(reset_on) = self.group_level_by_key(&def.on_change_field).map(|level| {
                    normalize_ref(&self.report.data_definition.groups[level].condition_field)
                }) {
                    self.catalog
                        .ensure_path(&field_path, field, &mut self.ledger);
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
        let path = self.catalog.ensure_path(raw, field, &mut self.ledger);
        refs.push(path.clone());
        Some(self.bound_node(
            object,
            NodeKind::Field,
            &path,
            field.format.as_ref(),
            &field.font_color,
            None,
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
        // D014 / WP9 (docs/FORMAT.md §Runs): a text object whose paragraphs
        // carry only literal runs lowers to ONE rich text node — the run tree
        // is the content shape, per-run styles ride the closed grammar, and
        // paragraph attributes outside it keep their honest rows. A mixed
        // object (field refs between the runs) keeps the flatten path: field
        // runs become field/script nodes, the `Open` row stays.
        let has_field_refs = text
            .paragraphs
            .iter()
            .any(|p| p.runs.iter().any(|r| r.field_ref.is_some()));
        if !has_field_refs && !text.paragraphs.is_empty() {
            let mut runs: Vec<TextRun> = Vec::new();
            let mut pending_break = false;
            for paragraph in &text.paragraphs {
                self.note_paragraph_attributes(object, paragraph);
                for run in &paragraph.runs {
                    if run.text.is_empty() {
                        continue;
                    }
                    if pending_break {
                        pending_break = false;
                        runs.push(TextRun::plain("\n"));
                    }
                    let style = self.run_style_for(object, run);
                    runs.push(match style {
                        Some(style) => TextRun::styled(run.text.clone(), style),
                        None => TextRun::plain(run.text.clone()),
                    });
                }
                pending_break = true;
            }
            if !runs.is_empty() {
                let id = self.ids.alloc(&object.name);
                let mut node = v2build::node(id, NodeKind::Text)
                    .with_runs(runs)
                    .with_frame(frame);
                node.style_hints = self.style_hints(object, &text.font_color, None);
                return vec![node];
            }
        }
        if !text.paragraphs.is_empty() && !self.flat_text_noted {
            self.flat_text_noted = true;
            self.ledger.open(
                "loss.kind.rich-text",
                object.name.clone(),
                "rich text objects with embedded field references flatten to a text/field node sequence",
            );
        }
        let mut out: Vec<Node> = Vec::new();
        let mut pending_break = false;
        for paragraph in &text.paragraphs {
            for run in &paragraph.runs {
                match &run.field_ref {
                    None => {
                        if run.text.is_empty() {
                            continue;
                        }
                        let content = if pending_break {
                            pending_break = false;
                            format!("\n{}", run.text)
                        } else {
                            run.text.clone()
                        };
                        let mut node =
                            v2build::text(self.ids.alloc(&object.name), content, frame.clone());
                        node.style_hints =
                            self.style_hints(object, &text.font_color, run.font.as_ref());
                        out.push(node);
                    }
                    Some(raw) => {
                        if pending_break {
                            pending_break = false;
                            out.push(v2build::text(self.ids.alloc("text"), "\n", frame.clone()));
                        }
                        if let Some(reference) = self.text_field_ref(object, raw, refs) {
                            match reference {
                                TextFieldRef::Field(path) => out.push(self.bound_node(
                                    object,
                                    NodeKind::Field,
                                    &path,
                                    None,
                                    &text.font_color,
                                    run.font.as_ref(),
                                    frame.clone(),
                                )),
                                TextFieldRef::Script(script) => out.push(self.script_node(
                                    object,
                                    &script,
                                    &text.font_color,
                                    run.font.as_ref(),
                                    frame.clone(),
                                )),
                                TextFieldRef::PageToken(template) => {
                                    let mut node = v2build::text(
                                        self.ids.alloc(&object.name),
                                        template,
                                        frame.clone(),
                                    );
                                    node.style_hints = self.style_hints(
                                        object,
                                        &text.font_color,
                                        run.font.as_ref(),
                                    );
                                    out.push(node);
                                }
                            }
                        }
                    }
                }
            }
            pending_break = true;
        }
        out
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
            ref_kind: raw
                .starts_with('@')
                .then_some(FieldRefKind::Formula)
                .unwrap_or(FieldRefKind::Unknown),
            ..FieldObject::default()
        };
        let path = self.catalog.ensure_path(raw, &synthetic, &mut self.ledger);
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
        let nested = import_at_depth(nested_report, subreport_name, &[], self.depth + 1, &links);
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
        let children: Vec<Node> = nested
            .ir
            .document
            .children
            .iter()
            .flatten()
            .map(|child| reid_node(child, section_id.as_str(), &total_ids))
            .collect();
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
        // occurrenceId (docs/LOSS-MAP.md, loss.decode.provenance).
        for nested_loss in &nested.ir.losses {
            self.ledger
                .adopt(nested_loss, &format!("subreport '{subreport_name}': "));
        }
        Some(framed_section(section_id, children, frame))
    }

    fn bound_node(
        &mut self,
        object: &ReportObject,
        kind: NodeKind,
        path: &str,
        model_format: Option<&rpt_model::FieldFormat>,
        font_color: &rpt_model::FontColor,
        run_font: Option<&rpt_model::Font>,
        frame: rpt_core::Frame,
    ) -> Node {
        let node_id = self.ids.alloc(&object.name);
        // WP6 Formato: the object's display format attaches to the catalog
        // field (first wins, conflicts stay `Open`).
        self.attach_format(path, model_format);
        let mut node = v2build::node(node_id, kind)
            .with_data_field(path)
            .with_frame(frame);
        node.style_hints = self.style_hints(object, font_color, run_font);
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
        let mut tally: HashMap<&str, usize> = HashMap::new();
        for r in refs {
            let head = r.split('.').next().unwrap_or(r);
            if self
                .report
                .database
                .tables
                .iter()
                .any(|t| t.alias == head || t.name == head)
            {
                *tally.entry(head).or_default() += 1;
            }
        }
        let best = tally
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(k, _)| (*k).to_string());
        let collection = best
            .or_else(|| self.report.database.tables.first().map(|t| t.alias.clone()))
            .unwrap_or_else(|| {
                self.ledger.decode(
                    "loss.data.inference",
                    "detail-repeat",
                    "no data table found; repeat bound to placeholder collection 'data'",
                );
                "data".to_string()
            });
        if tally.is_empty() && !self.report.database.tables.is_empty() {
            self.ledger
                .decode(
                    "loss.data.inference",
                    "detail-repeat",
                    format!(
                        "repeat collection '{collection}' inferred from the first table; no fields are referenced in the detail band"
                    ),
                )
                .with_payload(collection.clone());
        }
        let alias = sanitize_alias(&collection);
        (collection, alias)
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

    /// Conditional-format formulas of an object (beyond suppression, which is
    /// `loss.cond.suppress`): the rule expressions have no conditional-style
    /// construct in the IR yet — the honest `Open` row keeps the payload.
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
        let Some(kind) = self.catalog.by_path.get(path).copied() else {
            return;
        };
        let Some(format) = crystal_format(model, kind, &mut self.ledger, path) else {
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
        node
    }

    /// The closed style struct of one object: font,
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
        if format.text_rotation != rpt_model::TextRotationAngle::default() {
            self.note_style_map(
                "textRotation",
                "rotated text has no style token".to_string(),
            );
        }
        if format.can_grow {
            self.note_style_map(
                "canGrow",
                "grow-to-fit height has no positioned semantics yet".to_string(),
            );
        }
        if format.keep_together {
            self.note_style_map(
                "keepTogether",
                "keep-together has no style token (break control stays manual)".to_string(),
            );
        }
        if format.close_at_page_break {
            self.note_style_map(
                "closeAtPageBreak",
                "close-at-page-break has no style token".to_string(),
            );
        }
        if border.has_drop_shadow {
            self.note_style_map(
                "hasDropShadow",
                "drop shadow has no style token".to_string(),
            );
        }
        if border.tight_horizontal {
            self.note_style_map(
                "tightHorizontal",
                "tight horizontal padding has no style token".to_string(),
            );
        }
        self.note_style_conditional(
            &object.name,
            &format
                .condition_formulas
                .iter()
                .filter(|(name, _)| name != "Object_Visibility")
                .cloned()
                .collect::<Vec<_>>(),
        );
        self.note_style_conditional(&object.name, &border.condition_formulas);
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
    /// Declared table heads (alias and name, non-empty): a binding path whose
    /// head names one of them is canonicalized to its loop alias — the FORMAT
    /// convention the runtime and the sample-data generator resolve
    /// row-relative (WP4 follow-up).
    table_heads: Vec<String>,
}

/// The binding form of one path: a head that names a declared table is
/// replaced by `sanitize_alias(head)` (`{Command.name}` → `command.name`);
/// every other head (parameters, formulas, specials) stays verbatim.
fn canonical_path(path: &str, table_heads: &[String]) -> String {
    let Some((head, rest)) = path.split_once('.') else {
        return path.to_string();
    };
    if table_heads.iter().any(|candidate| candidate == head) {
        format!("{}.{}", sanitize_alias(head), rest)
    } else {
        path.to_string()
    }
}

impl FieldCatalog {
    fn canonical(&self, path: &str) -> String {
        canonical_path(path, &self.table_heads)
    }

    fn build(report: &Report, ledger: &mut LossLedger) -> Self {
        let table_heads: Vec<String> = {
            let mut heads: Vec<String> = Vec::new();
            for table in &report.database.tables {
                for head in [table.alias.trim(), table.name.trim()] {
                    if !head.is_empty() && !heads.iter().any(|h| h == head) {
                        heads.push(head.to_string());
                    }
                }
            }
            heads
        };
        let mut fields = Vec::new();
        let mut by_path = HashMap::new();
        let add = |path: String,
                   kind: FieldType,
                   label: Option<String>,
                   param: Option<ParamExtras>,
                   by_path: &mut HashMap<String, FieldType>,
                   fields: &mut Vec<Field>| {
            let path = canonical_path(&path, &table_heads);
            if path.trim().is_empty() || by_path.contains_key(&path) {
                return;
            }
            by_path.insert(path.clone(), kind);
            let (prompt, default, multi) = match param {
                Some(extras) => extras.into_parts(),
                None => (None, None, None),
            };
            fields.push(v2build::field(
                path,
                kind,
                label.filter(|s| !s.is_empty()),
                None,
                prompt,
                default,
                multi,
            ));
        };
        for def in &report.data_definition.field_definitions {
            match &def.kind {
                FieldKindData::Database(db) if !db.table_alias.is_empty() => {
                    let (kind, approx) = field_type(def.value_type);
                    let path = format!("{}.{}", db.table_alias, def.name);
                    if approx {
                        ledger.open(
                            "loss.format.field-types",
                            path.clone(),
                            format!(
                                "field '{path}' type {} treated as string",
                                def.value_type.sdk_name()
                            ),
                        );
                    }
                    add(
                        path,
                        kind,
                        def.heading_text.clone(),
                        None,
                        &mut by_path,
                        &mut fields,
                    );
                }
                FieldKindData::Database(_) => {
                    if def.name.trim().is_empty() {
                        continue;
                    }
                    let claimed_by_table = report
                        .database
                        .tables
                        .iter()
                        .any(|t| t.data_fields.iter().any(|c| c.name == def.name));
                    if !claimed_by_table {
                        let (kind, _) = field_type(def.value_type);
                        add(
                            def.name.clone(),
                            kind,
                            def.heading_text.clone(),
                            None,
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
                        ledger.open(
                            "loss.format.field-types",
                            def.name.clone(),
                            format!(
                                "field '{}' type {} treated as string",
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
                    &mut by_path,
                    &mut fields,
                );
            }
        }
        Self {
            fields,
            by_path,
            table_heads,
        }
    }

    fn ensure_path(&mut self, raw: &str, field: &FieldObject, ledger: &mut LossLedger) -> String {
        let path = self.canonical(&normalize_ref(raw));
        if !self.by_path.contains_key(&path) {
            let (kind, approx) = field_type(field.value_type);
            if approx {
                ledger.open(
                    "loss.format.field-types",
                    path.clone(),
                    format!("field '{path}' type treated as string"),
                );
            }
            ledger.decode(
                "loss.param.inference",
                path.clone(),
                format!(
                    "field '{path}' is not in the report's field definitions; added from its usage"
                ),
            );
            self.by_path.insert(path.clone(), kind);
            self.fields.push(v2build::field(
                path.clone(),
                kind,
                None,
                None,
                None,
                None,
                None,
            ));
        }
        path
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

fn normalize_ref(raw: &str) -> String {
    raw.split('{')
        .last()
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
        let shape = format!("{}|{}|report|", kind.as_str(), field_path);
        let id = self.ctx.totals.ensure(
            &shape,
            Some(&crate::totals::sanitize_total_id(&format!(
                "formula-{}",
                hint
            ))),
            kind,
            field_path,
            TotalScope::Report,
            None,
        );
        self.refs.push(field_path.to_string());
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
                            let bound = self.ctx.catalog.ensure_path(
                                &main_path,
                                &FieldObject::default(),
                                &mut self.ctx.ledger,
                            );
                            let raw = normalize_ref(&main_path);
                            self.refs.push(raw.clone());
                            // The script reads the canonical binding form; the
                            // `Mapped.path` (aggregate operands only, parser
                            // §aggregate_call) keeps the source-qualified head.
                            Ok((format!("field(\"{bound}\")"), raw))
                        }
                        MainRef::Script(script) => Ok((format!("({script})"), String::new())),
                    });
                }
                self.ctx.catalog.ensure_path(
                    trimmed,
                    &FieldObject::default(),
                    &mut self.ctx.ledger,
                );
                Some(Ok((
                    format!("param(\"{}\")", path.trim_start_matches('?')),
                    String::new(),
                )))
            }
            '%' => {
                let bound = self.ctx.catalog.ensure_path(
                    &path,
                    &FieldObject::default(),
                    &mut self.ctx.ledger,
                );
                self.refs.push(path.clone());
                Some(Ok((format!("field(\"{bound}\")"), path)))
            }
            '#' => {
                let name = path.trim_start_matches('#');
                if let Some((kind, field_path)) = self.ctx.running_total_shape(name) {
                    let id = expr::Host::register_aggregate(self, kind, &field_path, name);
                    return Some(Ok((format!("total(\"{id}\")"), field_path)));
                }
                let bound = self.ctx.catalog.ensure_path(
                    &path,
                    &FieldObject::default(),
                    &mut self.ctx.ledger,
                );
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
                    Ok((script, _)) => Some(Ok((format!("({script})"), String::new()))),
                    Err(err) => Some(Err(err)),
                }
            }
            _ => {
                let bound = self.ctx.catalog.ensure_path(
                    trimmed,
                    &FieldObject::default(),
                    &mut self.ctx.ledger,
                );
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

fn page_setup(print_options: &PrintOptions) -> PageSetup {
    let m = &print_options.margins;
    let width_tw =
        i64::from(print_options.content_width.0) + i64::from(m.left.0) + i64::from(m.right.0);
    let height_tw =
        i64::from(print_options.content_height.0) + i64::from(m.top.0) + i64::from(m.bottom.0);
    let (mut w, mut h) = (twips_to_mm(width_tw), twips_to_mm(height_tw));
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
            .map(|v| serde_json::Number::from_f64(v).map(serde_json::Value::Number))
            .flatten()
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
            Some(FieldFormat {
                kind: rpt_core::FormatKind::Boolean,
                pattern: token.to_string(),
            })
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
    if matches!(
        slot.negative,
        NegativeFormat::TrailingMinus | NegativeFormat::Bracketed
    ) {
        open(format!(
            "negative format {:?} has no token; the raw value renders",
            slot.negative
        ));
        return None;
    }
    if slot.display_reverse_sign || slot.one_currency_symbol_per_page || slot.suppress_if_zero {
        open("numeric presentation flags (reverse sign / one symbol per page / suppress zero) have no tokens".to_string());
        return None;
    }
    let zero = slot.zero_value_string.trim();
    if !zero.is_empty() && zero != "<Default Format>" {
        open(format!("zero-value string {zero:?} has no token"));
        return None;
    }
    if !slot.decimal_symbol.is_empty() && slot.decimal_symbol != "." {
        open(format!(
            "decimal symbol {:#?} has no token",
            slot.decimal_symbol
        ));
        return None;
    }
    if !slot.thousand_symbol.is_empty() && slot.thousand_symbol != "," {
        open(format!(
            "thousands symbol {:#?} has no token",
            slot.thousand_symbol
        ));
        return None;
    }
    let decimals = slot.decimal_places.max(0) as usize;
    let core = if slot.thousands_separator {
        "#,##0".to_string()
    } else {
        "0".to_string()
    };
    let core = if decimals > 0 {
        format!("{core}.{}", "0".repeat(decimals))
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
    let pattern = match symbol {
        Some(text) if leading => format!("'{text}'{core}"),
        Some(text) => format!("{core}'{text}'"),
        None => core,
    };
    rpt_core::check_format_pattern(rpt_core::FormatKind::Number, &pattern)
        .ok()
        .map(|_| FieldFormat {
            kind: rpt_core::FormatKind::Number,
            pattern,
        })
}

/// The stored date format (explicit, non-locale fields) composed from the
/// element enums and literal separators. Locale-resolved (system-default)
/// fields, weekday/era/calendar decorations and time parts stay `Open`.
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
        open(
            "the date renders with the host locale's Windows pattern; no stored format exists"
                .to_string(),
        );
        return None;
    }
    if f.day_of_week != DayOfWeekFormat::NoDayOfWeek {
        open("weekday elements have no date token".to_string());
        return None;
    }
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
    let mut pattern = String::new();
    pattern.push_str(&f.prefix_separator);
    pattern.push_str(elements[0]);
    if elements.len() > 1 {
        pattern.push_str(&f.first_separator);
        pattern.push_str(elements[1]);
    }
    if elements.len() > 2 {
        pattern.push_str(&f.second_separator);
        pattern.push_str(elements[2]);
    }
    pattern.push_str(&f.suffix_separator);
    match rpt_core::check_format_pattern(rpt_core::FormatKind::Date, &pattern) {
        Ok(()) => Some(FieldFormat {
            kind: rpt_core::FormatKind::Date,
            pattern,
        }),
        Err(_) => {
            open("the stored date separators are outside the closed token grammar".to_string());
            None
        }
    }
}
