//! DevExpress XtraReports `.repx` → Project IR.
//!
//! `.repx` is the XtraReports layout serializer XML: root
//! `<XtraReportsLayoutSerializer>` with attribute properties, `<Bands>`
//! holding `<ItemN ControlType="…">` elements and `<StyleSheet>` entries.
//! The import is **positioned** (schema `"1"`): geometry is in hundredths of
//! an inch (PageWidth 850 = Letter) and becomes `frame {x, y, width, height}`
//! in mm through `rpt-core::units` (bands `HeightF`; controls
//! `LocationF`/`SizeF`). Shapes:
//! - Root PageWidth/PageHeight + Margins "L,T,R,B" → `pageSetup`; the report
//!   `DataSource` execution stays with the host and the declared source name
//!   rides inert in `dataSources[]`.
//! - Bands print in declaration order and become framed sections:
//!   `ReportHeaderBand`/`ReportFooterBand` → sections with inert
//!   `reportHeader`/`reportFooter` roles; `GroupHeaderBand`/
//!   `GroupFooterBand` → the repeat's `groups[]` (WP8) with their content
//!   bound to the paired detail band's loop alias (WP23);
//!   `TopMarginBand`/`BottomMarginBand`/
//!   `PageHeaderBand`/`PageFooterBand` → sections with
//!   `role: "pageHeader"`/`"pageFooter"` stamped on every page (`XRPageInfo`
//!   page kinds → `showPageNumbers`, DateTime kinds dropped); `DetailBand` →
//!   one `repeat` (row stride = the band height; its `DataMember`/the root
//!   `DataMember` names the collection, else the `'data'` placeholder).
//! - Controls: `XRLabel`/`XRTableCell` → text/field nodes (static `Text` or
//!   `ExpressionBindings`/`DataBindings`); `XRTable`/`XRTableRow`/`XRPanel`
//!   recurse; `XRPageInfo` page kinds → page numbers (DateTime dropped);
//!   `XRSubreport` → `[subreport: …]` placeholder; pictures, charts, tables
//!   of the drawing kind, cross tabs etc. are dropped, reported.
//! - Expressions: `[Field]`/`[Source.Field]` → bindings (the column carries
//!   the repeat's loop alias inside a detail band); every other token lowers
//!   to whole Rhai (criteria/.NET dialect) and compiles on the engine without
//!   evaluating (D014 / WP5); failures keep the honest Open rows. `StyleSheet`
//!   entries resolve via `StyleName`/`OddStyleName`/`EvenStyleName` into
//!   `styleHints`; `StylePriority` and padding are ignored.

use std::collections::HashMap;

use rpt_core::v2::{Field, GroupDef, Node, PageSetup, Role};
use rpt_core::{
    CheckboxDef, FieldType, Margins, NodeId, NodeKind, SortDir, TotalKind, TotalScope, units,
};
type X<'a, 'input> = roxmltree::Node<'a, 'input>;

/// The criteria lowering dialect (docs/EXPRESSIONS.md): C#-like operators
/// already match Rhai; member calls spot custom methods (`foreignRuntime`),
/// BCL `Math` is ring 2; `Like` lowers to the pattern alias.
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

use crate::totals::TotalRegistry;
use crate::util::{
    IdAlloc, band_height_um, band_role_section, band_section, content_box_mm, decode_text,
    frame_um, mm, non_empty, page_size, round1, sanitize_alias,
};
use crate::v2build;
use crate::{ImportedProject, LossLedger, out_of_scope};

/// DevExpress criteria-language aggregate function → the fixed WP4 kind list.
/// Count is absent on purpose: the criteria `Count()` semantics over
/// non-empty arguments are undocumented, so the construct keeps its `Open`
/// row.
fn repx_aggregate_kind(function: &str) -> Option<TotalKind> {
    Some(match function.to_ascii_lowercase().as_str() {
        "sum" => TotalKind::Sum,
        "avg" | "average" => TotalKind::Avg,
        "min" => TotalKind::Min,
        "max" => TotalKind::Max,
        _ => return None,
    })
}

pub struct RepxImportOptions {
    pub source_name: String,
}

/// Probe: `Ok(())` when the bytes parse as a DevExpress report layout; `Err(reason)` otherwise.
pub fn probe_repx(bytes: &[u8]) -> Result<(), String> {
    let text = decode_text(bytes)?;
    let doc = roxmltree::Document::parse(&text).map_err(|err| format!("XML parse error: {err}"))?;
    check_root(doc.root_element())
}

pub fn import_repx(bytes: &[u8], options: &RepxImportOptions) -> Result<ImportedProject, String> {
    let text = decode_text(bytes)?;
    let doc = roxmltree::Document::parse(&text).map_err(|err| format!("XML parse error: {err}"))?;
    check_root(doc.root_element())?;
    Ok(import_root(doc.root_element(), &options.source_name))
}

fn check_root(root: X<'_, '_>) -> Result<(), String> {
    let local = root.tag_name().name();
    if local != "XtraReportsLayoutSerializer" {
        return Err(format!(
            "root element is '{local}', expected 'XtraReportsLayoutSerializer'"
        ));
    }
    if child(root, "Bands").is_none() {
        return Err("root element has no <Bands> (not a DevExpress report layout)".to_string());
    }
    Ok(())
}

// .repx geometry is in hundredths of an inch → integer µm through the units
// module (exact 3-decimal mm).
fn hundredths_to_mm(v: f64) -> f64 {
    v * 0.254
}

fn hundredths_um(v: f64) -> i64 {
    units::hundredth_inch_to_um(v)
}

/// A "x,y" attribute pair in hundredths of an inch (LocationF/SizeF), 0 when
/// absent.
fn attr_pair(el: X<'_, '_>, name: &str) -> (f64, f64) {
    let raw = attr(el, name).unwrap_or("");
    let mut parts = raw
        .split(',')
        .map(|p| p.trim().parse::<f64>().unwrap_or(0.0));
    let x = parts.next().unwrap_or(0.0);
    let y = parts.next().unwrap_or(0.0);
    (x, y)
}

/// The positioned frame of a control: LocationF "x,y" + SizeF "w,h"
/// (hundredths of an inch), relative to the parent band content box.
fn control_frame(el: X<'_, '_>) -> rpt_core::Frame {
    let (x, y) = attr_pair(el, "LocationF");
    let (w, h) = attr_pair(el, "SizeF");
    frame_um(
        hundredths_um(x),
        hundredths_um(y),
        hundredths_um(w),
        hundredths_um(h),
    )
}

enum Expr {
    Field(String),
    /// A lowered formula script (D014 / WP5): the node binds the Rhai source.
    Script(String),
    /// A mapped aggregate usage: the value is the `totals[]` entry with this
    /// id (the display node carries no binding).
    Total(String),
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
}

#[derive(Default, Clone)]
struct RepxStyle {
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

impl RepxStyle {
    /// The closed `NodeStyle` projection of a merged attribute set (WP6).
    fn into_node_style(self) -> rpt_core::NodeStyle {
        let mut style = rpt_core::NodeStyle::default();
        style.font_family = self.font;
        style.font_size = self.size.filter(|s| *s > 0.0).map(round1);
        style.bold = self.bold.filter(|b| *b);
        style.italic = self.italic.filter(|b| *b);
        style.underline = self.underline.filter(|b| *b);
        style.strike = self.strike.filter(|b| *b);
        style.h_align = self.align.as_deref().map(|a| match a {
            "left" => rpt_core::HAlign::Left,
            "center" => rpt_core::HAlign::Center,
            "right" => rpt_core::HAlign::Right,
            _ => rpt_core::HAlign::Justify,
        });
        style.v_align = self.v_align;
        style.color = self.color;
        style.background = self.background;
        style
    }
}

fn merge_style(parent: RepxStyle, own: RepxStyle) -> RepxStyle {
    RepxStyle {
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
    /// Declarative, inert data contract (rpts-v2 §9): the report data source
    /// query text, never executed (D006/D010).
    data_sources: v2build::DataSources,
    /// Page content box in µm (frames are relative to it).
    content_w_um: i64,
    content_h_um: i64,
    ids: IdAlloc,
    styles: HashMap<String, RepxStyle>,
    style_missing_noted: Vec<String>,
    /// Source style attributes outside the closed `NodeStyle` struct already
    /// noted (`loss.style.map`, one row per distinct attribute — WP6).
    style_map_noted: std::collections::HashSet<String>,
    field_prefix: Option<String>,
    /// Group shells (WP8): bands collected around a data band, paired to the
    /// band's repeat by `attach_groups` after the band walk. Each shell
    /// carries its `GroupFields` levels (one key per level) and the
    /// `GroupUnion`-derived repeat flag.
    group_shells: Vec<GroupShell>,
    /// The repeat nodes the detail bands created (the pairing anchor): index =
    /// creation order, value = the v2 node id.
    data_band_ids: Vec<NodeId>,
    /// Embedded media (D014 / WP9, docs/FORMAT.md §Images): `XRPictureBox`
    /// payloads carrying bytes become self-contained `data:` image sources.
    asset_index: HashMap<String, String>,
}

/// One collected group band (header or footer): its `GroupFields` keys in
/// order (each = one nesting level; the band content anchors on the
/// outermost) plus the repeat index it surrounds.
struct GroupShell {
    header: bool,
    label: String,
    keys: Vec<(String, SortDir)>,
    band: Option<Node>,
    repeat_header: bool,
    band_index: usize,
}

impl Ctx {
    /// Pair the collected group shells to their detail-band repeat (WP8,
    /// docs/FORMAT.md §Groups): headers collected before a detail band and
    /// footers after it attach to that band's repeat; headers in appearance
    /// order are the band levels, each band's `GroupFields` expand one level
    /// per key (the band content anchors on the outermost); footers pair by
    /// name key with the innermost-first fallback. Shells without a detail
    /// band keep honest rows (their band drops with the group).
    fn attach_groups(&mut self, out: &mut [Node]) {
        let shells = std::mem::take(&mut self.group_shells);
        if shells.is_empty() {
            return;
        }
        // The pairing anchor: the detail band nearest to each shell — a
        // header leans to the following band, a footer to the preceding one
        // (banded print order).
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
            let header_shells: Vec<&GroupShell> = shells
                .iter()
                .filter(|s| s.header && nearest(s.band_index, s.header) == Some(target))
                .collect();
            let footer_shells: Vec<&GroupShell> = shells
                .iter()
                .filter(|s| !s.header && nearest(s.band_index, s.header) == Some(target))
                .collect();
            if target >= self.data_band_ids.len() || header_shells.is_empty() {
                for shell in shells
                    .iter()
                    .filter(|s| nearest(s.band_index, s.header) == Some(target))
                {
                    self.ledger.open(
                        "loss.group.key",
                        shell.label.clone(),
                        "group band has no detail band to attach to; dropped",
                    );
                    if shell.band.is_some() {
                        self.ledger.open(
                            "loss.group.bands",
                            shell.label.clone(),
                            "group band dropped with its group (no detail band)",
                        );
                    }
                }
                continue;
            }
            // Footer bands pair to header bands by name key (the
            // Header/Footer token stripped once), falling back to the
            // innermost-first appearance order.
            let mut placed: Vec<Option<&GroupShell>> = vec![None; header_shells.len()];
            let mut all_matched = footer_shells.len() == header_shells.len();
            for footer in &footer_shells {
                match header_shells.iter().position(|h| {
                    group_area_key(&h.label, "Header") == group_area_key(&footer.label, "Footer")
                }) {
                    Some(level) if placed[level].is_none() => placed[level] = Some(footer),
                    _ => all_matched = false,
                }
            }
            if !(all_matched && placed.iter().all(Option::is_some)) {
                let mut fallback: Vec<Option<&GroupShell>> = vec![None; header_shells.len()];
                for (level, footer) in footer_shells
                    .iter()
                    .rev()
                    .enumerate()
                    .take(header_shells.len())
                {
                    fallback[level] = Some(footer);
                }
                placed = fallback;
            }
            let mut defs = Vec::new();
            let mut seq = 0_u32;
            for (level, header) in header_shells.iter().enumerate() {
                let footer = placed.get(level).copied().flatten();
                for (key_index, (key_path, sort_dir)) in header.keys.iter().enumerate() {
                    seq += 1;
                    let is_anchor = key_index == 0;
                    defs.push(GroupDef {
                        id: crate::totals::sanitize_total_id(&format!("group{seq}")),
                        key_path: key_path.clone(),
                        sort_dir: sort_dir.clone(),
                        repeat_header: header.repeat_header,
                        // The band content anchors on the outermost level of
                        // its band (one band box, not one per key).
                        header: if is_anchor { header.band.clone() } else { None },
                        footer: if is_anchor {
                            footer.and_then(|f| f.band.clone())
                        } else {
                            None
                        },
                    });
                }
            }
            let target_id = &self.data_band_ids[target];
            if let Some(node) = out.iter_mut().find(|node| &node.id == target_id) {
                if let Some(repeat) = &mut node.repeat {
                    repeat.groups = defs;
                }
            }
        }
    }

    fn collect_styles(&mut self, root: X<'_, '_>) {
        let Some(sheet) = child(root, "StyleSheet") else {
            return;
        };
        for item in sheet.children().filter(|c| c.is_element()) {
            let name = attr(item, "Name").unwrap_or("").trim().to_string();
            if name.is_empty() {
                continue;
            }
            if self.styles.contains_key(&name) {
                self.ledger.decode(
                    "loss.style.refs",
                    name.clone(),
                    format!("style '{name}' is declared more than once; using the first"),
                );
                continue;
            }
            let style = self.style_attrs(item);
            self.styles.insert(name, style);
        }
    }

    fn style_attrs(&mut self, el: X<'_, '_>) -> RepxStyle {
        let mut a = RepxStyle::default();
        if let Some(font) = attr_non_empty(el, "Font") {
            apply_font(font, &mut a);
        }
        a.align = align_from(attr(el, "TextAlignment"));
        if let Some(v) = argb_color(attr(el, "ForeColor")) {
            a.color = Some(v);
        }
        if let Some(v) =
            argb_color(attr(el, "BackColor")).filter(|c| c.to_ascii_lowercase() != "transparent")
        {
            a.background = Some(v);
        }
        a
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

    /// The closed style struct of one control (WP6). Unmapped source
    /// attributes keep loud `Open` rows.
    fn style_hints(&mut self, el: X<'_, '_>) -> Option<rpt_core::NodeStyle> {
        let mut a = RepxStyle::default();
        for style_ref in ["StyleName", "OddStyleName", "EvenStyleName"] {
            if let Some(name) = attr_non_empty(el, style_ref)
                && let Some(style) = self.styles.get(name)
            {
                a = merge_style(style.clone(), a);
                break;
            }
        }
        if let Some(name) = attr_non_empty(el, "StyleName")
            .or_else(|| attr_non_empty(el, "OddStyleName"))
            .or_else(|| attr_non_empty(el, "EvenStyleName"))
            && !self.styles.contains_key(name)
            && !self.style_missing_noted.iter().any(|n| n == name)
        {
            self.style_missing_noted.push(name.to_string());
            self.ledger.decode(
                "loss.style.refs",
                name,
                format!("style '{name}' is not declared; ignored"),
            );
        }
        a = merge_style(a, self.style_attrs(el));
        // Style attributes outside the struct: loud `Open` rows (WP6).
        // Content/geometry attributes (Name, Text, LocationF, ...) are not style.
        for name in [
            "Padding",
            "PaddingLeft",
            "PaddingRight",
            "PaddingTop",
            "PaddingBottom",
            "CanGrow",
            "CanShrink",
            "WordWrap",
            "Angle",
        ] {
            if attr(el, name).is_some() {
                self.note_style_map(
                    name,
                    format!("DevExpress style attribute {name:?} has no style token"),
                );
            }
        }
        a.into_node_style().into_option()
    }

    /// The `TextFormatString` attribute of a control (WP6 Formato): a
    /// recognized .NET token translates to a closed `FieldFormat`; anything
    /// else keeps the honest `Open` row and the raw value renders.
    fn control_format(&mut self, el: X<'_, '_>, owner: &str) -> Option<rpt_core::FieldFormat> {
        let raw = attr(el, "TextFormatString")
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
                            "TextFormatString {raw:?} is outside the closed token grammar; the raw value renders"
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

    fn ensure_field(&mut self, name: &str) -> String {
        let path = name.trim().to_string();
        if !self.catalog.contains(&path) {
            self.ledger.decode(
                "loss.param.inference",
                path.clone(),
                format!(
                    "field '{path}' is not declared in the report schema; added from its usage"
                ),
            );
            self.catalog.add(path.clone(), FieldType::String, None);
        }
        path
    }

    // Bind a field: inside a detail band the path carries the loop alias
    // (`{alias}.{column}`), matching the evaluation/sample-data contract.
    fn bind_field(&mut self, column: &str) -> String {
        let column = column.trim().to_string();
        let path = match &self.field_prefix {
            Some(alias) => format!("{alias}.{column}"),
            None => column,
        };
        self.ensure_field(&path)
    }

    // Dotted DevExpress expressions approximate to the last segment (noted
    // when they hop more than once); plain names bind verbatim.
    fn dequalify(&mut self, reference: &str) -> String {
        let Some((head, tail)) = reference.split_once('.') else {
            return reference.to_string();
        };
        let last = tail.rsplit('.').next().unwrap_or(tail);
        self.ledger
            .decode(
                "loss.data.relations",
                reference,
                format!("reference '[{reference}]' approximated as field '{last}'"),
            )
            .with_payload(reference.to_string());
        let _ = head;
        last.to_string()
    }

    fn map_token(&mut self, token: &str, owner: &str) -> Expr {
        let token = token.trim();
        if matches!(
            token,
            "PageNumber" | "PageNofM" | "PageOfPages" | "TotalPages" | "Page"
        ) {
            return Expr::PageToken(page_token_template(token));
        }
        if token.contains('(') || token.contains('?') {
            if token.contains('(') {
                // Whole-formula aggregate (D014 / WP4): `[Fn([Field])]` lowers
                // into `totals[]`; other compounds lower to Rhai (WP5).
                if let Some(mapped) = self.map_aggregate(token, owner) {
                    return mapped;
                }
            }
            return self.lower_formula(token, owner);
        }
        let refs = scan_field_refs(token);
        if refs.len() == 1 && !token.contains('?') {
            // A plain single data reference keeps the fieldPath binding —
            // no script for a bare `[Field]` (docs/FORMAT.md §Expressions).
            let column = self.dequalify(&refs[0]);
            let path = self.bind_field(&column);
            return Expr::Field(path);
        }
        // D014 / WP5: every other token lowers to whole Rhai and compiles on
        // the engine without evaluating; failures keep the honest Open row —
        // never silent, never a shortened formula.
        self.lower_formula(token, owner)
    }

    /// Lower one `[token]` formula (criteria/.NET dialect) and compile it on
    /// the engine; the ledger keeps failures honest (compound/fieldless Open,
    /// or ring-3 OutOfScope).
    fn lower_formula(&mut self, source: &str, owner: &str) -> Expr {
        let refs = scan_field_refs(source);
        let (outcome, host_refs) = {
            let mut host = RepxExprHost {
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

    /// The ledger row of a repx lowering failure (ring-3 OutOfScope, or the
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

    /// Aggregate token `[Fn([Field])]`: a whole-formula aggregate lowers into
    /// `totals[]` (D014 / WP4); the rest keeps the compound rows (WP5 lowers
    /// formulas to Rhai). Non-aggregate functions return `None`.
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
        let kind = repx_aggregate_kind(function)?;
        let argument = &token[open + 1..close];
        let refs = scan_field_refs(argument);
        if refs.len() != 1 {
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
        }
        // The ref keeps its source-qualified head — the runtime row-source
        // rule strips it against the repeat's collection.
        let field = refs.into_iter().next().expect("exactly one ref");
        let shape = format!("{}|{field}|report|", kind.as_str());
        let id = self
            .totals
            .ensure(&shape, None, kind, &field, TotalScope::Report, None);
        Some(Expr::Total(id))
    }

    // The text of a bindable control: the static `Text` attribute, else the
    // `ExpressionBindings`/`DataBindings` expression for PropertyName=Text.
    fn control_text(&self, el: X<'_, '_>) -> Option<String> {
        if let Some(text) = attr_non_empty(el, "Text") {
            return Some(text.to_string());
        }
        if let Some(bindings) = child(el, "ExpressionBindings") {
            for item in bindings.children().filter(|c| c.is_element()) {
                if attr(item, "PropertyName") == Some("Text")
                    && attr(item, "EventName").is_none_or(|e| e.eq_ignore_ascii_case("BeforePrint"))
                {
                    if let Some(expression) = attr_non_empty(item, "Expression") {
                        return Some(expression.to_string());
                    }
                }
            }
        }
        if let Some(bindings) = child(el, "DataBindings") {
            for item in bindings.children().filter(|c| c.is_element()) {
                if attr(item, "PropertyName") == Some("Text") {
                    if let Some(member) = attr_non_empty(item, "DataMember") {
                        return Some(format!("[{member}]"));
                    }
                }
            }
        }
        None
    }

    fn text_nodes(&mut self, el: X<'_, '_>, name: &str, refs: &mut Vec<String>) -> Vec<Node> {
        let Some(raw) = self.control_text(el) else {
            return Vec::new();
        };
        let owner = non_empty(name).unwrap_or("control").to_string();
        let hints = self.style_hints(el);
        let display_format = self.control_format(el, &owner);
        let frame = control_frame(el);
        let parts = split_parts(&raw);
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
                        // WP6 Pagina: a whole-control page token is the template
                        // text; mixed controls carry it as a literal the runtime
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
        // D014 / WP5: mixed and multi-token controls lower to one script —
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
                        "control '{owner}' does not lower to Rhai (the lowered script does not compile on the engine)"
                    ),
                )
                .with_payload(raw.to_string());
            return Vec::new();
        }
        let base = non_empty(name).unwrap_or("field");
        vec![self.script_node(base, &script, hints, frame)]
    }

    fn controls(&mut self, container: X<'_, '_>, refs: &mut Vec<String>) -> Vec<Node> {
        let Some(controls) = child(container, "Controls") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in controls.children().filter(|c| c.is_element()) {
            out.extend(self.control(item, refs));
        }
        out
    }

    fn control(&mut self, el: X<'_, '_>, refs: &mut Vec<String>) -> Vec<Node> {
        let kind = attr(el, "ControlType")
            .unwrap_or("")
            .rsplit('.')
            .next()
            .unwrap_or("");
        let name = attr(el, "Name").unwrap_or("");
        match kind {
            "XRLabel" | "XRTableCell" => self.text_nodes(el, name, refs),
            "XRTable" | "XRTableRow" | "XRPanel" => {
                // Layout containers: rows/cells/panels recurse into the flow.
                let mut out = Vec::new();
                for rows in [child(el, "Rows"), child(el, "Cells"), child(el, "Controls")]
                    .into_iter()
                    .flatten()
                {
                    for item in rows.children().filter(|c| c.is_element()) {
                        out.extend(self.control(item, refs));
                    }
                }
                out
            }
            "XRPageInfo" => {
                // (the format moves into the template text below)
                let page_kind = attr(el, "PageInfo").unwrap_or("");
                let source_ref = non_empty(name).unwrap_or("XRPageInfo");
                if page_kind.eq_ignore_ascii_case("DateTime")
                    || page_kind.eq_ignore_ascii_case("Time")
                {
                    self.ledger.open(
                        "loss.formula.print-state",
                        source_ref,
                        format!("object '{name}' (XRPageInfo {page_kind}) dropped"),
                    );
                    return Vec::new();
                }
                // WP6 Pagina: the XRPageInfo becomes a `{page}`/`{pages}`
                // template text node; the stored TextFormatString translates
                // when it names only the page placeholders.
                let template = attr(el, "TextFormatString")
                    .map(|f| f.trim().to_string())
                    .filter(|f| !f.is_empty())
                    .map(|f| xr_page_format(&f, &mut self.ledger))
                    .unwrap_or_else(|| page_token_template(page_kind).to_string());
                let text = template;
                let hints = self.style_hints(el);
                let mut node = v2build::text(self.ids.alloc(source_ref), text, control_frame(el));
                node.style_hints = hints;
                vec![node]
            }
            "XRSubreport" => {
                let target = attr_non_empty(el, "ReportSourceUrl")
                    .or_else(|| attr_non_empty(el, "ReportSourcePath"))
                    .or_else(|| non_empty(name))
                    .unwrap_or("subreport")
                    .to_string();
                self.ledger.open(
                    "loss.kind.subreport",
                    target.clone(),
                    format!(
                        "subreport '{target}' is external (.repx file); rendered as a placeholder"
                    ),
                );
                let id = self.ids.alloc(non_empty(name).unwrap_or("subreport"));
                vec![v2build::text(
                    id,
                    format!("[subreport: {target}]"),
                    control_frame(el),
                )]
            }
            "XRPictureBox" => self.picture_nodes(el, name),
            "XRCheckBox" => self.checkbox_node(el, name, refs),
            "XRChart" | "XRLine" | "XRShape" | "XRCrossTab" | "XRPivotGrid" | "XRSparkline"
            | "XRGauge" => {
                // LOSS-MAP splits this call-site per construct family.
                let catalog = match kind {
                    "XRChart" => "loss.kind.chart",
                    "XRLine" | "XRShape" => "loss.geometry.shapes",
                    "XRCrossTab" => "loss.kind.crosstab",
                    _ => "loss.meta.exotic-kind",
                };
                self.ledger.open(
                    catalog,
                    non_empty(name).unwrap_or("control"),
                    format!("object '{name}' ({}) dropped", control_kind(kind)),
                );
                Vec::new()
            }
            other => {
                self.ledger.decode(
                    "loss.decode.fallback",
                    non_empty(name).unwrap_or(other),
                    format!("object '{name}' (unsupported control '{other}') dropped"),
                );
                Vec::new()
            }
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

    /// An `XRPictureBox` → an image leaf (D014 / WP9, docs/FORMAT.md
    /// §Images): an `Image` property carrying bytes sniffs as an image and
    /// joins `assets[]`; a picture box without the property is a placement
    /// without data (honest empty box — no row); a payload that is not an
    /// image keeps its honest row.
    fn picture_nodes(&mut self, el: X<'_, '_>, name: &str) -> Vec<Node> {
        let owner = non_empty(name).unwrap_or("XRPictureBox").to_string();
        let raw = attr_non_empty(el, "Image")
            .map(str::trim)
            .map(str::to_string)
            .or_else(|| {
                child(el, "Image")
                    .and_then(|n| n.text())
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .map(str::to_string)
            });
        let Some(raw) = raw else {
            let mut node = v2build::image(
                self.ids.alloc(non_empty(name).unwrap_or("picture")),
                None,
                control_frame(el),
            );
            node.style_hints = self.style_hints(el);
            return vec![node];
        };
        let Some(bytes) = rpt_core::b64::decode(&raw) else {
            self.ledger
                .open(
                    "loss.kind.image",
                    owner,
                    "picture payload does not decode as base64",
                )
                .with_payload(rpt_core::sha256_hex(raw.as_bytes()));
            return Vec::new();
        };
        let mime = rpt_model::ImageFormat::sniff(&bytes).mime_type();
        if !mime.starts_with("image/") {
            let hash = rpt_core::sha256_hex(&bytes);
            self.ledger
                .open(
                    "loss.kind.image",
                    owner,
                    format!("picture payload is a {mime} object, not an embeddable image"),
                )
                .with_payload(hash);
            return Vec::new();
        }
        let source = self.asset_for(&bytes, mime);
        let mut node = v2build::image(
            self.ids.alloc(non_empty(name).unwrap_or("picture")),
            Some(source),
            control_frame(el),
        );
        node.style_hints = self.style_hints(el);
        vec![node]
    }

    /// The three checkbox placements (D014 / WP10, docs/FORMAT.md §Checkbox):
    /// the boolean value resolves through the bindings registry — path,
    /// lowered script, or nothing (honest unchecked placement).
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

    /// The value source of an `XRCheckBox` (D014 / WP10, docs/FORMAT.md
    /// §Checkbox): the static `CheckState` attribute, else the
    /// `ExpressionBindings`/`DataBindings` entry for PropertyName=CheckState,
    /// else the Text binding convention of a label (`control_text`).
    fn checkbox_source(&self, el: X<'_, '_>) -> Option<String> {
        if let Some(state) = attr_non_empty(el, "CheckState") {
            return Some(state.to_string());
        }
        if let Some(bindings) = child(el, "ExpressionBindings") {
            for item in bindings.children().filter(|c| c.is_element()) {
                if attr(item, "PropertyName") == Some("CheckState")
                    && attr(item, "EventName").is_none_or(|e| e.eq_ignore_ascii_case("BeforePrint"))
                {
                    if let Some(expression) = attr_non_empty(item, "Expression") {
                        return Some(expression.to_string());
                    }
                }
            }
        }
        if let Some(bindings) = child(el, "DataBindings") {
            for item in bindings.children().filter(|c| c.is_element()) {
                if attr(item, "PropertyName") == Some("CheckState") {
                    if let Some(member) = attr_non_empty(item, "DataMember") {
                        return Some(format!("[{member}]"));
                    }
                }
            }
        }
        self.control_text(el)
    }

    /// An `XRCheckBox` → a checkbox leaf (D014 / WP10, docs/FORMAT.md
    /// §Checkbox). The `Checked`/`Unchecked` state lowers to a constant
    /// script; a plain `[Member]` token keeps the fieldPath binding; a single
    /// formula expression binds the lowered script (boolean result expected).
    /// Static text and mixed formulas are not boolean values: the placement
    /// stays (unchecked) and the row keeps the source value as the payload.
    fn checkbox_node(&mut self, el: X<'_, '_>, name: &str, refs: &mut Vec<String>) -> Vec<Node> {
        let owner = non_empty(name).unwrap_or("XRCheckBox").to_string();
        let hints = self.style_hints(el);
        let frame = control_frame(el);
        let Some(source) = self.checkbox_source(el) else {
            // No value source: an unbound placement (the runtime warns) —
            // same rule as an image placement without bytes.
            return vec![self.unbound_checkbox(&owner, hints, frame)];
        };
        match source.trim() {
            "Checked" | "true" | "True" => {
                return vec![self.script_checkbox(&owner, "true", hints, frame)];
            }
            "Unchecked" | "false" | "False" => {
                return vec![self.script_checkbox(&owner, "false", hints, frame)];
            }
            _ => {}
        }
        let parts = split_parts(&source);
        if parts.len() == 1 {
            if let TextPart::Token(token) = &parts[0] {
                match self.map_token(token, &owner) {
                    Expr::Field(path) => {
                        refs.push(path.clone());
                        return vec![self.bound_checkbox(&owner, &path, hints, frame)];
                    }
                    // A whole-formula expression binds the lowered script; the
                    // checkbox expects a boolean result (docs/FORMAT.md
                    // §Checkbox).
                    Expr::Script(script) => {
                        return vec![self.script_checkbox(&owner, &script, hints, frame)];
                    }
                    _ => {}
                }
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
            .with_payload(source);
        vec![self.unbound_checkbox(&owner, hints, frame)]
    }

    // Page bands become role sections (`pageHeader`/`pageFooter`): the paginator
    // stamps them on every page at their frame position (header at the top of
    // the content box, footer at the bottom). Controls map per element with
    // their own frames; XRPageInfo page kinds flip `showPageNumbers`.
    fn page_band(&mut self, band: X<'_, '_>, which: Running) -> Vec<Node> {
        let Some(controls) = child(band, "Controls") else {
            return Vec::new();
        };
        if !controls.children().any(|c| c.is_element()) {
            return Vec::new();
        }
        let mut refs = Vec::new();
        let nodes = self.controls(band, &mut refs);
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

    /// Band height in hundredths of an inch (the `HeightF` attribute), if
    /// declared.
    fn band_height(&self, band: X<'_, '_>) -> Option<i64> {
        let raw = attr(band, "HeightF").or_else(|| attr(band, "Height"))?;
        let h: f64 = raw.trim().parse().ok()?;
        Some(hundredths_um(h))
    }
}

fn import_root(root: X<'_, '_>, source_name: &str) -> ImportedProject {
    let mut ctx = Ctx {
        ledger: LossLedger::new(),
        catalog: FieldCatalog::default(),
        totals: TotalRegistry::new(),
        data_sources: v2build::DataSources::default(),
        content_w_um: 0,
        content_h_um: 0,
        ids: IdAlloc::default(),
        styles: HashMap::new(),
        style_missing_noted: Vec::new(),
        style_map_noted: std::collections::HashSet::new(),
        field_prefix: None,
        group_shells: Vec::new(),
        data_band_ids: Vec::new(),
        asset_index: HashMap::new(),
    };

    ctx.collect_styles(root);
    if attr(root, "DataSource").is_some() || child(root, "DataSource").is_some() {
        // Execution stays with the host (D010); the declared source name is
        // kept inert in `dataSources[]` (rpts-v2 §9).
        if let Some(name) = attr_non_empty(root, "DataSource") {
            ctx.data_sources.declare(
                name,
                "dataset",
                Some(format!("DevExpress data source '{name}'")),
                None,
            );
        }
        ctx.ledger.out_of_scope(
            "loss.data.connections",
            "DataSource",
            out_of_scope::HOST_DATA,
            "report data source execution stays with the host (source declared inert in dataSources)",
        );
    }

    let page_setup = page_setup(root, &mut ctx.ledger);
    let (content_w_mm, content_h_mm) = content_box_mm(&page_setup);
    ctx.content_w_um = units::mm_to_um(content_w_mm);
    ctx.content_h_um = units::mm_to_um(content_h_mm);

    let mut out: Vec<Node> = Vec::new();
    if let Some(bands) = child(root, "Bands") {
        for band in bands.children().filter(|c| c.is_element()) {
            out.extend(ctx.band(band));
        }
        // WP8: the collected group shells pair to their detail-band repeat.
        ctx.attach_groups(&mut out);
    } else {
        ctx.ledger.decode(
            "loss.decode.no-body",
            "Report",
            "no <Bands> found; nothing mapped to the document body",
        );
    }

    let mut document = v2build::node(NodeId::new("root").expect("literal id"), NodeKind::Section)
        .with_frame(frame_um(0, 0, ctx.content_w_um, 0));
    if !out.is_empty() {
        document.children = Some(out);
    }

    let meta = v2build::meta(
        "repx",
        source_name.to_string(),
        attr(root, "DisplayName")
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(str::to_string),
    );

    let page_setup = PageSetup {
        running_header: None,
        running_footer: None,
        show_page_numbers: None,
        ..page_setup
    };

    let Ctx {
        mut ledger,
        catalog,
        totals,
        data_sources,
        ..
    } = ctx;

    if document.children.is_none() {
        ledger.decode(
            "loss.meta.empty-body",
            "document",
            "no body content was mapped; check the page-band roles or the dropped-object notes",
        );
    }

    let ir = v2build::project(
        meta,
        page_setup,
        catalog.fields,
        document,
        totals.finish(),
        data_sources.into_vec(),
        Vec::new(),
    );
    v2build::finish(ir, ledger, source_name)
}

impl Ctx {
    fn band(&mut self, band: X<'_, '_>) -> Vec<Node> {
        let kind = attr(band, "ControlType")
            .unwrap_or("")
            .rsplit('.')
            .next()
            .unwrap_or("");
        let name = attr(band, "Name").unwrap_or("");
        match kind {
            "TopMarginBand" | "PageHeaderBand" => self.page_band(band, Running::Header),
            "BottomMarginBand" | "PageFooterBand" => self.page_band(band, Running::Footer),
            "ReportHeaderBand" => self.static_band_role(band, "title", Some(Role::ReportHeader)),
            "ReportFooterBand" => self.static_band_role(band, "summary", Some(Role::ReportFooter)),
            "GroupHeaderBand" | "GroupFooterBand" => {
                let label = non_empty(name).unwrap_or("group").to_string();
                let is_header = kind == "GroupHeaderBand";
                let fields: Vec<(String, SortDir)> = child(band, "GroupFields")
                    .map(|gf| {
                        gf.children()
                            .filter(|c| c.is_element())
                            .filter_map(|f| {
                                attr(f, "FieldName").map(|name| {
                                    let sort = match attr(f, "SortOrder").unwrap_or("") {
                                        "Descending" => SortDir::Desc,
                                        "None" => SortDir::None,
                                        // Absent/Ascending: DevExpress orders
                                        // group instances ascending by default.
                                        other => {
                                            if !other.is_empty() && other != "Ascending" {
                                                self.ledger
                                                    .open(
                                                        "loss.group.sort",
                                                        format!("{label}.{name}"),
                                                        format!(
                                                            "group '{label}' sort order {other} is not mapped; rows keep the data order"
                                                        ),
                                                    )
                                                    .with_payload(other.to_string());
                                            }
                                            SortDir::Asc
                                        }
                                    };
                                    (name.to_string(), sort)
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                // A band's `GroupUnion` beyond the mapped shapes stays visible:
                // WithFirstDetail is the natural emission (the header prints
                // once per group, kept with the first row); OnEveryPage maps
                // to the header reprint.
                let repeat_header = match attr(band, "GroupUnion").unwrap_or("") {
                    "OnEveryPage" => true,
                    "" | "WithFirstDetail" => false,
                    other => {
                        self.ledger.open(
                            "loss.group.options",
                            label.clone(),
                            format!("group '{label}' GroupUnion={other} is not represented"),
                        );
                        false
                    }
                };
                if fields.is_empty() {
                    self.ledger.open(
                        "loss.group.key",
                        label.clone(),
                        format!("group '{label}' has no GroupFields"),
                    );
                    // The band maps as a static body section (the pre-WP8
                    // destination).
                    let mut refs = Vec::new();
                    let nodes = self.controls(band, &mut refs);
                    if nodes.is_empty() {
                        return Vec::new();
                    }
                    let id = self.ids.alloc(non_empty(name).unwrap_or("group"));
                    return vec![self.band_section_from(band, nodes, id)];
                }
                // WP8 (docs/FORMAT.md §Groups): the band collects into the
                // shell of the nearest data band; each GroupField is one
                // nesting level (the band content anchors on the outermost).
                // WP23 (D014): the content binds with that band's loop alias,
                // so row-shaped data resolves the header/footer fields like
                // the detail band's.
                let previous_prefix =
                    std::mem::replace(&mut self.field_prefix, group_band_alias(band, is_header));
                let mut refs = Vec::new();
                let nodes = self.controls(band, &mut refs);
                self.field_prefix = previous_prefix;
                let band_node = if nodes.is_empty() {
                    None
                } else {
                    let id = self.ids.alloc(non_empty(name).unwrap_or("group"));
                    Some(self.band_section_from(band, nodes, id))
                };
                self.group_shells.push(GroupShell {
                    header: is_header,
                    label,
                    keys: fields,
                    band: band_node,
                    repeat_header,
                    band_index: self.data_band_ids.len(),
                });
                Vec::new()
            }
            "DetailBand" => {
                let mut refs = Vec::new();
                let collection = attr_non_empty(band, "DataMember")
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        self.ledger
                            .decode(
                                "loss.data.inference",
                                "repeat-collection",
                                "detail band has no DataMember; repeat bound to placeholder collection 'data'",
                            )
                            .with_payload("data");
                        "data".to_string()
                    });
                let alias = sanitize_alias(&collection);
                let previous_prefix = self.field_prefix.replace(alias.clone());
                let nodes = self.controls(band, &mut refs);
                self.field_prefix = previous_prefix;
                if nodes.is_empty() {
                    return Vec::new();
                }
                // Nested detail bands → nested repeats: the mapping is final
                // (LOSS-MAP loss.band.detail-static, closure flow) — no ledger
                // entry. The band height is the row stride.
                let height = band_height_um(self.band_height(band), &nodes);
                let id = self.ids.alloc(non_empty(name).unwrap_or("detail"));
                let node = v2build::node(id.clone(), NodeKind::Repeat)
                    .with_children(nodes)
                    .with_frame(frame_um(0, 0, self.content_w_um, height))
                    .with_repeat(v2build::repeat(collection, alias, Vec::new(), None));
                self.data_band_ids.push(id);
                vec![node]
            }
            other => {
                self.ledger.decode(
                    "loss.decode.fallback",
                    non_empty(name).unwrap_or(other),
                    format!("band '{name}' (unsupported band '{other}') dropped"),
                );
                Vec::new()
            }
        }
    }

    /// A framed band section: width = page content box, height = the band
    /// `HeightF` (hundredths of an inch) or `max(y + height)` of the children.
    fn band_section_from(&self, band: X<'_, '_>, nodes: Vec<Node>, id: rpt_core::NodeId) -> Node {
        let height = band_height_um(self.band_height(band), &nodes);
        band_section(id, nodes, height, self.content_w_um)
    }

    // Report title/summary map to static sections: the flow mapping is final
    // (LOSS-MAP loss.band.static, closure flow) — no ledger entry.
    /// A static band with an optional **inert** provenance role (rpts-v2 §6):
    /// `reportHeader`/`reportFooter` label the imported band without any
    /// evaluation semantics.
    fn static_band_role(&mut self, band: X<'_, '_>, base: &str, role: Option<Role>) -> Vec<Node> {
        let mut refs = Vec::new();
        let nodes = self.controls(band, &mut refs);
        if nodes.is_empty() {
            return Vec::new();
        }
        let id = self.ids.alloc(base);
        let mut node = self.band_section_from(band, nodes, id);
        node.role = role;
        vec![node]
    }
}

fn page_setup<'a, 'input>(root: X<'a, 'input>, ledger: &mut LossLedger) -> PageSetup {
    let (mut w, mut h) = (215.9_f64, 279.4_f64);
    let (mut top, mut right, mut bottom, mut left) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    for (name, slot, default_in) in [
        ("PageWidth", &mut w, 8.5_f64),
        ("PageHeight", &mut h, 11.0_f64),
    ] {
        match attr(root, name) {
            Some(raw) => match raw.trim().parse::<f64>() {
                Ok(v) => *slot = hundredths_to_mm(v),
                Err(_) => {
                    ledger.decode(
                        "loss.decode.fallback",
                        name,
                        format!("{name} '{raw}' unparseable; letter default used"),
                    );
                }
            },
            None => {
                ledger.decode(
                    "loss.decode.fallback",
                    name,
                    format!("{name} attribute missing; {default_in}in (letter) assumed"),
                );
            }
        }
    }
    if let Some(raw) = attr(root, "Margins") {
        let parts: Vec<&str> = raw.split(',').collect();
        // DevExpress margins serialize as "Left,Top,Right,Bottom".
        for (slot, index) in [
            (&mut left, 0usize),
            (&mut top, 1usize),
            (&mut right, 2usize),
            (&mut bottom, 3usize),
        ] {
            if let Some(part) = parts.get(index) {
                *slot = match part.trim().parse::<f64>() {
                    Ok(v) => hundredths_to_mm(v),
                    Err(_) => {
                        ledger.decode(
                            "loss.decode.fallback",
                            "Margins",
                            format!("Margins '{raw}' unparseable; 0 used"),
                        );
                        0.0
                    }
                };
            }
        }
    }
    PageSetup {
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
    }
}

// Font string: "Arial, 14.25pt, style=Bold".
fn apply_font(raw: &str, style: &mut RepxStyle) {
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

// TextAlignment "MiddleRight"/"TopLeft"/"MiddleCenter" → horizontal align.
fn align_from(v: Option<&str>) -> Option<String> {
    let raw = v?.trim().to_ascii_lowercase();
    let align = if raw.ends_with("right") {
        "right"
    } else if raw.ends_with("center") {
        "center"
    } else if raw.ends_with("left") {
        "left"
    } else {
        return None;
    };
    Some(align.to_string())
}

// Colors: "255,75,75,75" (ARGB) / "75,75,75" (RGB) → rgb(...); named pass through.
fn argb_color(raw: Option<&str>) -> Option<String> {
    let raw = non_empty(raw?)?;
    if raw.starts_with('#') {
        return Some(raw.to_string());
    }
    let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
    let numeric = parts
        .iter()
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    if numeric && parts.len() >= 3 {
        let rgb = &parts[parts.len() - 3..];
        return Some(format!("rgb({}, {}, {})", rgb[0], rgb[1], rgb[2]));
    }
    if numeric {
        return None;
    }
    Some(raw.to_string())
}

// Split "[token]" sequences out of an expression/text value.
fn split_tokens(raw: &str) -> (Vec<String>, Vec<String>) {
    let mut literals = Vec::new();
    let mut tokens = Vec::new();
    let mut literal = String::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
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
                    literals.push(literal.trim().to_string());
                }
                literal = String::new();
                tokens.push(chars[start..j - 1].iter().collect());
                i = j;
                continue;
            }
        }
        literal.push(chars[i]);
        i += 1;
    }
    if !literal.trim().is_empty() {
        literals.push(literal.trim().to_string());
    }
    (literals, tokens)
}

// Identifier chains inside a token: bare identifiers and dotted chains are
// field references (bare names followed by '(' are function calls, skipped),
// e.g. `[Floor]`, `[Person.Office]`, `[Floor].ToString()`.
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
        let bare = !trimmed.contains('.');
        if bare {
            // Function name: skip when '(' follows the identifier.
            let mut j = i;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && chars[j] == '(' {
                continue;
            }
        }
        let dotted_ok = trimmed.split('.').all(|p| !p.is_empty());
        if !trimmed.is_empty() && dotted_ok && !refs.iter().any(|r| r == trimmed) {
            refs.push(trimmed.to_string());
        }
    }
    refs
}

/// The lowering host for repx expressions (docs/EXPRESSIONS.md §2.5): bare and
/// dotted identifier chains map onto the cursor (`field`/`param`); aggregates
/// register a `totals[]` entry and return its id.
struct RepxExprHost<'a> {
    ctx: &'a mut Ctx,
    refs: Vec<String>,
}

impl crate::expr::Host for RepxExprHost<'_> {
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

impl RepxExprHost<'_> {
    fn map_identifier(
        &mut self,
        candidate: &str,
        end: usize,
    ) -> Option<Result<crate::expr::parser::Mapped, crate::expr::LowerError>> {
        let param = format!("?{candidate}");
        if self.ctx.catalog.contains(&param) {
            return Some(Ok(mapped(format!("param(\"{candidate}\")"), param, end)));
        }
        if self.ctx.catalog.contains(candidate) {
            let path = self.ctx.bind_field(candidate);
            self.refs.push(path.clone());
            return Some(Ok(mapped(format!("field(\"{path}\")"), path, end)));
        }
        if candidate.contains('.') {
            let column = self.ctx.dequalify(candidate);
            let path = self.ctx.bind_field(&column);
            self.refs.push(path.clone());
            return Some(Ok(mapped(format!("field(\"{path}\")"), path, end)));
        }
        None
    }
}

fn mapped(script: String, path: String, end: usize) -> crate::expr::parser::Mapped {
    crate::expr::parser::Mapped { script, path, end }
}

/// The honest formula-family Open row of a lowering failure: fieldless tokens
/// have no field reference, compounds do.
fn formula_catalog(refs: &[String]) -> &'static str {
    if refs.is_empty() {
        "loss.formula.fieldless"
    } else {
        "loss.formula.compound"
    }
}

/// One part of a control text: a literal or a `[token]` (D014 / WP5).
enum TextPart {
    Literal(String),
    Token(String),
}

/// Interleaved split of DevExpress control text: literals keep their order
/// between tokens (the script preserves it; `split_tokens` discards it).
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

fn control_kind(kind: &str) -> &'static str {
    match kind {
        "XRPictureBox" => "picture",
        "XRChart" => "chart",
        "XRCheckBox" => "checkbox",
        "XRLine" => "line",
        "XRShape" => "shape",
        "XRCrossTab" => "cross tab",
        "XRPivotGrid" => "pivot grid",
        "XRSparkline" => "sparkline",
        "XRGauge" => "gauge",
        _ => "control",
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

fn attr<'a, 'input>(n: X<'a, 'input>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

// Attribute that is present and non-blank (trimmed), mirroring `util::non_empty`.
fn attr_non_empty<'a, 'input>(n: X<'a, 'input>, name: &str) -> Option<&'a str> {
    attr(n, name).filter(|v| !v.trim().is_empty())
}

/// A DevExpress XRPageInfo `TextFormatString` to the WP6 page template: the
/// .NET placeholders `{0}` (page number) and `{1}` (page count) map onto
/// `{page}`/`{pages}`; any other placeholder keeps the honest `Open` row and
/// the default template renders.
fn xr_page_format(raw: &str, ledger: &mut crate::LossLedger) -> String {
    if raw.contains("{2}") || raw.contains("{3}") {
        ledger.open(
            "loss.format.patterns",
            raw.to_string(),
            "XRPageInfo TextFormatString uses extra placeholders; the default page template renders",
        );
        return "{page} / {pages}".to_string();
    }
    raw.replace("{0}", "{page}").replace("{1}", "{pages}")
}

/// The page-token template of a DevExpress page-number token (WP6 Pagina).
fn page_token_template(token: &str) -> &'static str {
    match token.trim() {
        "PageNofM" | "PageOfPages" => "{page} / {pages}",
        "TotalPages" => "{pages}",
        _ => "{page}",
    }
}
/// The level-matching key a group header band and its footer share: the band
/// name with its Header/Footer token removed once (the rpt-rs pairing
/// convention).
fn group_area_key(name: &str, token: &str) -> String {
    name.replacen(token, "", 1)
}

/// The loop alias a group shell's content binds with (WP23, D014): the
/// `DetailBand` the shell pairs with is its nearest sibling in print order (a
/// header leans forward, a footer backward; the other direction is the
/// fallback for serializers that store the header after the detail band).
/// `None` when no detail-band sibling exists — the content stays unqualified
/// like any other static band.
fn group_band_alias(band: X<'_, '_>, header: bool) -> Option<String> {
    let detail_band = nearest_detail_band(band, header)?;
    let collection = attr_non_empty(detail_band, "DataMember").unwrap_or("data");
    Some(sanitize_alias(collection))
}

/// The nearest sibling `DetailBand` a group shell pairs with (WP23):
/// preferred direction first (headers forward, footers backward), the other
/// direction as the fallback.
fn nearest_detail_band<'a, 'input>(band: X<'a, 'input>, header: bool) -> Option<X<'a, 'input>> {
    fn scan<'a, 'input>(mut node: Option<X<'a, 'input>>, next: bool) -> Option<X<'a, 'input>> {
        while let Some(current) = node {
            if attr(current, "ControlType")
                .unwrap_or("")
                .rsplit('.')
                .next()
                == Some("DetailBand")
            {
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
