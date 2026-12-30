//! Razor exporter (port of `exporters/razor/index.ts`).

use crate::css::{escape_html, js_num, page_setup_css, style_attr};
use crate::document::ExportDocument;
use crate::model::{build_model_cs, pascal_case, pascal_path};
use crate::positioned;
use crate::resolve::{
    ResolvedNode, known_condition, node_filter, node_format, node_id, node_style_hints,
    node_visibility, root_children,
};
use crate::{ExportOptions, ExportedFile};
use rpt_core::ConditionOperator;
use serde_json::Value;

// Collection source for a repeat, nested under the outer loop alias when one
// is active (`item.tags` -> `item.Tags`), else `Model.X`.
fn repeat_source(collection: &str, enclosing: Option<&str>) -> String {
    match enclosing {
        Some(scope) => collection
            .strip_prefix(&format!("{scope}."))
            .map(|rest| format!("{scope}.{}", pascal_path(rest)))
            .unwrap_or_else(|| format!("Model.{}", pascal_path(collection))),
        None => format!("Model.{}", pascal_path(collection)),
    }
}

fn positioned_syntax() -> positioned::Syntax {
    positioned::Syntax {
        open_repeat: |enclosing, collection, alias, div| {
            vec![
                format!(
                    "@foreach (var {alias} in {})",
                    repeat_source(collection, enclosing)
                ),
                "{".to_string(),
                div.to_string(),
            ]
        },
        close_repeat: || "}".to_string(),
        open_condition: |condition, alias, div| {
            known_condition(Some(condition)).map(|(path, op, value)| {
                let expr = csharp_expression(path, alias);
                let comparison = match (op, value) {
                    (ConditionOperator::Equals, Some(value)) => {
                        format!("{expr} == {}", cs_literal(value))
                    }
                    (ConditionOperator::NotEquals, Some(value)) => {
                        format!("{expr} != {}", cs_literal(value))
                    }
                    (ConditionOperator::Falsy, _) => format!("!({expr})"),
                    _ => expr,
                };
                (
                    vec![
                        format!("@if ({comparison})"),
                        "{".to_string(),
                        div.to_string(),
                    ],
                    "}".to_string(),
                )
            })
        },
        field: |path, alias| Some(field_expression(path, alias)),
        // Inline dynamic run (PR2, docs/FORMAT.md §Runs): the host fills
        // `Model.Runs` with the engine-resolved values keyed by the composite
        // key `<textNodeId>#<runIndex>`.
        run: |key| format!("@Model.Runs[\"{key}\"]"),
        // Engine call (docs/FORMAT.md §Expressions): the host fills
        // `Model.Expressions` with the engine-computed script values keyed by
        // node id (D014 / WP5).
        expr: |node_id| format!("@Model.Expressions[\"{node_id}\"]"),
        // Engine call (docs/FORMAT.md §Totals): the host fills `Model.Totals`
        // with the engine-computed values keyed by total id.
        total: |total_id| format!("@Model.Totals[\"{total_id}\"]"),
        // Engine call (docs/FORMAT.md §Formatting): the host fills
        // `Model.Formats` with the engine-formatted strings keyed by node id.
        format_field: |node_id| format!("@Model.Formats[\"{node_id}\"]"),
        // Visibility guard (docs/FORMAT.md §Visibility): the host fills
        // `Model.Visibilities` with the engine-computed guards keyed by node
        // id — the node renders where its guard is false.
        open_visibility: |node_id, _expr| {
            (
                vec![
                    format!("@if (!(Model.Visibilities[\"{node_id}\"]))"),
                    "{".to_string(),
                ],
                "}".to_string(),
            )
        },
        // Group bands (docs/FORMAT.md §Groups): the band prints where this row
        // opens/closes the group — `Model.GroupStarts`/`Model.GroupEnds` carry
        // the engine-computed per-row booleans with the same break rules the
        // runtime paginator applies (see the README note); the key expression
        // never appears in the view.
        open_group_band: |group_id, kind| {
            let map = match kind {
                positioned::GroupBandKind::Header => "GroupStarts",
                positioned::GroupBandKind::Footer => "GroupEnds",
            };
            (
                vec![
                    format!("@if (Model.{map}[\"{group_id}\"])"),
                    "{".to_string(),
                ],
                "}".to_string(),
            )
        },
        // Row filter (docs/FORMAT.md §Filters): the row renders where
        // `Model.Filters` is true — the host fills the engine-computed
        // record-selection booleans keyed by repeat id (see the README note);
        // the source formula never appears in the view.
        open_filter: |node_id| {
            (
                vec![
                    format!("@if (Model.Filters[\"{node_id}\"])"),
                    "{".to_string(),
                ],
                "}".to_string(),
            )
        },
        // Conditional styles (PR5): `Model.StyleWhen["id"]` carries the CSS
        // declarations of the first matching rule (the model declares the
        // dictionary when the document calls it).
        style_when: |node_id| format!("@(Model.StyleWhen[\"{node_id}\"])"),
        text: |text| razor_escape_at(&escape_html(text)),
        // D014 / WP10 (docs/FORMAT.md §Checkbox): the `checked` slot is the C#
        // truthiness ternary over the value binding (`is true` on the bound
        // model expression / engine-computed Expressions entry).
        checkbox: |node_id, path, expr, alias| match (expr, path) {
            (Some(_), _) => {
                format!("@(Model.Expressions[\"{node_id}\"] is true ? \" checked\" : \"\")")
            }
            (None, Some(path)) => format!(
                "@({} is true ? \" checked\" : \"\")",
                csharp_expression(path, alias)
            ),
            _ => String::new(),
        },
        // Engine call (docs/FORMAT.md §Barcode): the host fills
        // `Model.Barcodes` with the runtime-encoded SVG markup keyed by node
        // id — `@Html.Raw` injects it verbatim.
        barcode: |node_id| format!("@Html.Raw(Model.Barcodes[\"{node_id}\"])"),
        // Engine call (docs/FORMAT.md §Crosstab): the host fills
        // `Model.Crosstabs` with the runtime-aggregated table markup keyed by
        // node id — `@Html.Raw` injects it verbatim.
        crosstab: |node_id| format!("@Html.Raw(Model.Crosstabs[\"{node_id}\"])"),
        // Engine call (docs/FORMAT.md §Chart): the host fills `Model.Charts`
        // with the runtime-aggregated SVG markup keyed by node id — the raw
        // helper outputs it verbatim (the markup must never be escaped).
        chart: |node_id| format!("@Html.Raw(Model.Charts[\"{node_id}\"])"),
        gauge: |node_id| format!("@Html.Raw(Model.Gauges[\"{node_id}\"])"),
        sparkline: |node_id| format!("@Html.Raw(Model.Sparklines[\"{node_id}\"])"),
        map: |node_id| format!("@Html.Raw(Model.Maps[\"{node_id}\"])"),
    }
}

const DEFAULT_NAMESPACE: &str = "RptStudio.Reports";

struct EmitCtx<'a> {
    out: &'a mut Vec<String>,
    alias_scope: Option<String>,
    /// Display-node index (D014 WP4): node id → the `totals[]` id it renders.
    totals: &'a std::collections::HashMap<String, String>,
    /// `assets[]` → data URIs (D014 / WP9, docs/FORMAT.md §Images).
    assets: &'a std::collections::HashMap<String, String>,
}

// Razor treats a literal @ followed by an identifier as code; markup/CSS needs @@.
fn razor_escape_at(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        out.push(ch);
        if ch == '@' && chars.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            out.push('@');
        }
    }
    out
}

// D022: preserve explicit first-row indexing (`Collection[0].Column`) while
// pascal-casing every path segment.
fn csharp_path(path: &str) -> String {
    path.split('.')
        .filter(|part| !part.is_empty())
        .map(|segment| match segment.find('[') {
            Some(index) => format!("{}{}", pascal_case(&segment[..index]), &segment[index..]),
            None => pascal_case(segment),
        })
        .collect::<Vec<_>>()
        .join(".")
}

// C# expression without the `@` sigil — conditions compose it into `@if (…)`.
fn csharp_expression(path: &str, alias_scope: Option<&str>) -> String {
    if let Some(scope) = alias_scope
        && let Some(rest) = path.strip_prefix(&format!("{scope}."))
    {
        return format!("{scope}.{}", csharp_path(rest));
    }
    format!("Model.{}", csharp_path(path))
}

fn field_expression(path: &str, alias_scope: Option<&str>) -> String {
    format!("@{}", csharp_expression(path, alias_scope))
}

// Scalar literal for equals/notEquals. Strings get C# escaping; numbers carry the
// decimal `m` suffix (model leaf type is `decimal`; a bare double literal would
// fail to compare against it); booleans are bare keywords.
fn cs_literal(value: &Value) -> String {
    match value {
        Value::String(s) => {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('"');
            for ch in s.chars() {
                match ch {
                    '\\' => out.push_str("\\\\"),
                    '"' => out.push_str("\\\""),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    _ => out.push(ch),
                }
            }
            out.push('"');
            out
        }
        Value::Number(n) => format!("{}m", js_num(n)),
        Value::Bool(b) => b.to_string(),
        _ => "null".to_string(),
    }
}

fn render_node(node: &ResolvedNode, depth: usize, ctx: &mut EmitCtx) {
    // Visibility guard (D014 / WP7, docs/FORMAT.md §Visibility): the node
    // renders where the guard script is false — `Model.Visibilities` carries
    // the engine-computed guard by node id, never the source formula. An
    // unresolved guard is a strict pre-validation error; nothing is emitted
    // for the node.
    if let Some(visibility) = node_visibility(node) {
        let pad = "  ".repeat(depth);
        let id = escape_html(node_id(node));
        if visibility.expr.is_some() {
            ctx.out
                .push(format!("{pad}@if (!(Model.Visibilities[\"{id}\"]))"));
            ctx.out.push(format!("{pad}{{"));
            render_node_unguarded(node, depth, ctx);
            ctx.out.push(format!("{pad}}}"));
        }
        return;
    }
    render_node_unguarded(node, depth, ctx);
}

fn render_node_unguarded(node: &ResolvedNode, depth: usize, ctx: &mut EmitCtx) {
    let pad = "  ".repeat(depth);
    let id = escape_html(node_id(node));
    let style = if crate::resolve::node_style_when(node).is_empty() {
        style_attr(node_style_hints(node))
    } else {
        let suffix = (positioned_syntax().style_when)(node_id(node));
        crate::css::style_attr_with_suffix(node_style_hints(node), &suffix)
    };
    match node {
        ResolvedNode::Section { children, .. } => {
            ctx.out.push(format!(
                "{pad}<section class=\"rs-section\" data-node-id=\"{id}\"{style}>"
            ));
            for child in children {
                render_node(child, depth + 1, ctx);
            }
            ctx.out.push(format!("{pad}</section>"));
        }
        ResolvedNode::Text { runs, .. } => {
            let body = match runs {
                // Rich runs (D014 / WP9 + PR2, docs/FORMAT.md §Runs): literal
                // content stays `@`-escaped for Razor; inline dynamic runs emit
                // the target's engine call (`@Model.Runs[...]`) unescaped.
                Some(runs) => {
                    let syntax = positioned_syntax();
                    crate::css::runs_to_html_with_literal(
                        runs,
                        &mut |text| razor_escape_at(&escape_html(text)),
                        &mut |_, index| Some((syntax.run)(&format!("{id}#{index}"))),
                    )
                }
                None => match node {
                    ResolvedNode::Text { text, .. } => razor_escape_at(&escape_html(text)),
                    _ => unreachable!(),
                },
            };
            ctx.out.push(format!(
                "{pad}<p class=\"rs-text\" data-node-id=\"{id}\"{style}>{body}</p>"
            ));
        }
        ResolvedNode::Image { asset_id, .. } => {
            // D014 / WP9 (docs/FORMAT.md §Images): the data URI is embedded;
            // a placement without data emits the comment + empty box.
            let uri = asset_id.as_deref().and_then(|a| ctx.assets.get(a));
            ctx.out.push(format!(
                "{pad}{}",
                crate::tables::image_html(
                    node_id(node),
                    uri.map(String::as_str),
                    &crate::css::style_hints_to_css(node_style_hints(node))
                )
            ));
        }
        ResolvedNode::Table { table, .. } => {
            // D014 / WP9 (docs/FORMAT.md §Tables): cell content renders through
            // the same renderer (guards, totals, engine calls included).
            let mut emit = RazorCellEmit {
                alias_scope: ctx.alias_scope.clone(),
                totals: ctx.totals,
                assets: ctx.assets,
            };
            ctx.out.push(format!(
                "{pad}{}",
                crate::tables::table_html(
                    node_id(node),
                    table,
                    &mut emit,
                    &crate::css::style_hints_to_css(node_style_hints(node))
                )
            ));
        }
        ResolvedNode::Field { path, expr, .. } => {
            // Total display node → engine call, never a data expression (WP4).
            if let Some(total_id) = ctx.totals.get(node_id(node)) {
                ctx.out.push(format!("{pad}@Model.Totals[\"{total_id}\"]"));
                return;
            }
            if expr.is_some() {
                // Script binding → engine call (D014 / WP5), never the source
                // formula string.
                ctx.out.push(format!("{pad}@Model.Expressions[\"{id}\"]"));
                return;
            }
            if let Some(path) = path {
                if node_format(node).is_some() {
                    // WP6 (docs/FORMAT.md §Formatting): the declared format
                    // becomes the engine call — the host formats the value
                    // by node id, the view never re-implements the pattern.
                    ctx.out.push(format!("{pad}@Model.Formats[\"{id}\"]"));
                } else {
                    ctx.out.push(format!(
                        "{pad}{}",
                        field_expression(path, ctx.alias_scope.as_deref())
                    ));
                }
            }
        }
        ResolvedNode::Checkbox { path, expr, .. } => {
            // D014 / WP10 (docs/FORMAT.md §Checkbox): native markup — the
            // `checked` attribute is the C# truthiness ternary over the value
            // binding (`is true` works on boxed and native booleans alike),
            // never a rendered "true"/"false" string.
            let slot = match (expr, path) {
                (Some(_), _) => {
                    format!("@(Model.Expressions[\"{id}\"] is true ? \" checked\" : \"\")")
                }
                (None, Some(path)) => format!(
                    "@({} is true ? \" checked\" : \"\")",
                    csharp_expression(path, ctx.alias_scope.as_deref())
                ),
                _ => String::new(),
            };
            ctx.out.push(format!(
                "{pad}{}",
                crate::checkbox::checkbox_html(
                    node_id(node),
                    &crate::css::style_hints_to_css(node_style_hints(node)),
                    &slot
                )
            ));
        }
        ResolvedNode::Barcode { path, expr, .. } => {
            // D014 / WP10 (docs/FORMAT.md §Barcode): the engine call resolves
            // the node's value and symbology to the SVG on the host — the
            // view never encodes.
            if path.is_some() || expr.is_some() {
                ctx.out
                    .push(format!("{pad}{}", (positioned_syntax().barcode)(&id)));
            }
        }
        ResolvedNode::Crosstab { .. } => {
            // D014 / WP10 (docs/FORMAT.md §Crosstab): the engine call resolves
            // the node's def against the host data to the rendered table —
            // the view never aggregates. The def is the data source, so there
            // is no unbound case.
            ctx.out
                .push(format!("{pad}{}", (positioned_syntax().crosstab)(&id)));
        }
        ResolvedNode::Chart { .. } => {
            // D014 / WP10 (docs/FORMAT.md §Chart): the engine call resolves
            // the node's def against the host data to the rendered SVG —
            // the view never aggregates. The def is the data source, so there
            // is no unbound case.
            ctx.out
                .push(format!("{pad}{}", (positioned_syntax().chart)(&id)));
        }
        ResolvedNode::Gauge { .. } => {
            ctx.out
                .push(format!("{pad}{}", (positioned_syntax().gauge)(&id)));
        }
        ResolvedNode::Sparkline { .. } => {
            ctx.out
                .push(format!("{pad}{}", (positioned_syntax().sparkline)(&id)));
        }
        ResolvedNode::Map { .. } => {
            ctx.out
                .push(format!("{pad}{}", (positioned_syntax().map)(&id)));
        }
        ResolvedNode::Repeat {
            collection_path,
            alias,
            children,
            ..
        } => {
            if collection_path.is_empty() {
                // A repeat without a collectionPath is a strict pre-validation
                // error; nothing is emitted for it.
                return;
            }
            let alias = if alias.is_empty() { "item" } else { alias };
            let source = match ctx.alias_scope.as_deref() {
                Some(scope) => collection_path
                    .strip_prefix(&format!("{scope}."))
                    .map(|rest| format!("{scope}.{}", pascal_path(rest))),
                None => None,
            }
            .unwrap_or_else(|| format!("Model.{}", pascal_path(collection_path)));
            ctx.out
                .push(format!("{pad}@foreach (var {alias} in {source})"));
            ctx.out.push(format!("{pad}{{"));
            // Row filter (D014 / WP11, docs/FORMAT.md §Filters): the
            // engine-computed record-selection boolean by repeat id guards the
            // row content — the host fills `Model.Filters` per row; the source
            // formula never appears in the view.
            let filter = node_filter(node).is_some();
            if filter {
                ctx.out
                    .push(format!("{pad}    @if (Model.Filters[\"{id}\"])"));
                ctx.out.push(format!("{pad}    {{"));
            }
            ctx.out.push(format!(
                "{pad}    <div class=\"rs-repeat\" data-node-id=\"{id}\"{style}>"
            ));
            for child in children {
                render_node(
                    child,
                    depth + 2,
                    &mut EmitCtx {
                        out: ctx.out,
                        alias_scope: Some(alias.to_string()),
                        totals: ctx.totals,
                        assets: ctx.assets,
                    },
                );
            }
            ctx.out.push(format!("{pad}    </div>"));
            if filter {
                ctx.out.push(format!("{pad}    }}"));
            }
            ctx.out.push(format!("{pad}}}"));
        }
        ResolvedNode::Conditional {
            condition,
            children,
            ..
        } => {
            let known = known_condition(condition.as_ref());
            match known {
                Some((path, op, value)) => {
                    let expr = csharp_expression(path, ctx.alias_scope.as_deref());
                    let comparison = match (op, value) {
                        (ConditionOperator::Equals, Some(value)) => {
                            format!("{expr} == {}", cs_literal(value))
                        }
                        (ConditionOperator::NotEquals, Some(value)) => {
                            format!("{expr} != {}", cs_literal(value))
                        }
                        (ConditionOperator::Falsy, _) => format!("!({expr})"),
                        _ => expr,
                    };
                    ctx.out.push(format!("{pad}@if ({comparison})"));
                    ctx.out.push(format!("{pad}{{"));
                    ctx.out.push(format!(
                        "{pad}    <div class=\"rs-conditional\" data-node-id=\"{id}\"{style}>"
                    ));
                    for child in children {
                        render_node(
                            child,
                            depth + 2,
                            &mut EmitCtx {
                                out: ctx.out,
                                alias_scope: ctx.alias_scope.clone(),
                                totals: ctx.totals,
                                assets: ctx.assets,
                            },
                        );
                    }
                    ctx.out.push(format!("{pad}    </div>"));
                    ctx.out.push(format!("{pad}}}"));
                }
                None => {
                    // Unbound/unsupported condition: a strict pre-validation
                    // error; nothing is emitted for it.
                }
            }
        }
    }
}

/// The cell emitter of Razor tables (D014 / WP9, docs/FORMAT.md §Tables): cell
/// leaves speak the C# template syntax (engine calls for totals, expressions
/// and formats, loop-scope data paths), containers render through `render_node`.
struct RazorCellEmit<'a> {
    alias_scope: Option<String>,
    totals: &'a std::collections::HashMap<String, String>,
    assets: &'a std::collections::HashMap<String, String>,
}

impl crate::tables::CellEmit for RazorCellEmit<'_> {
    fn cell_guard(&mut self, node: &ResolvedNode) -> (String, String) {
        (
            format!(
                "@if (!(Model.Visibilities[\"{}\"])) {{",
                escape_html(node_id(node))
            ),
            "}".to_string(),
        )
    }

    fn cell_child(&mut self, node: &ResolvedNode, out: &mut Vec<String>) {
        match node {
            ResolvedNode::Text { text, runs, .. } => {
                let id = escape_html(node_id(node));
                let syntax = positioned_syntax();
                out.push(match runs {
                    Some(runs) => crate::css::runs_to_html_with_literal(
                        runs,
                        &mut |text| razor_escape_at(&escape_html(text)),
                        &mut |_, index| Some((syntax.run)(&format!("{id}#{index}"))),
                    ),
                    None => razor_escape_at(&escape_html(text)),
                });
            }
            ResolvedNode::Image { asset_id, .. } => {
                let uri = asset_id.as_deref().and_then(|a| self.assets.get(a));
                out.push(crate::tables::image_html(
                    node_id(node),
                    uri.map(String::as_str),
                    "",
                ));
            }
            ResolvedNode::Table { table, .. } => {
                out.push(crate::tables::table_html(node_id(node), table, self, ""));
            }
            ResolvedNode::Checkbox { path, expr, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Checkbox): native markup in
                // cells too — same truthiness ternary, no cell style.
                let id = escape_html(node_id(node));
                let slot = match (expr, path) {
                    (Some(_), _) => {
                        format!("@(Model.Expressions[\"{id}\"] is true ? \" checked\" : \"\")")
                    }
                    (None, Some(path)) => format!(
                        "@({} is true ? \" checked\" : \"\")",
                        csharp_expression(path, self.alias_scope.as_deref())
                    ),
                    _ => String::new(),
                };
                out.push(crate::checkbox::checkbox_html(node_id(node), "", &slot));
            }
            ResolvedNode::Barcode { path, expr, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Barcode): the engine call in
                // cells too — the host resolves value + symbology to the SVG.
                let id = escape_html(node_id(node));
                if path.is_some() || expr.is_some() {
                    out.push((positioned_syntax().barcode)(&id));
                }
            }
            ResolvedNode::Crosstab { .. } => {
                // D014 / WP10 (docs/FORMAT.md §Crosstab): the engine call in
                // cells too — the host resolves the def against the data to
                // the rendered table.
                let id = escape_html(node_id(node));
                out.push((positioned_syntax().crosstab)(&id));
            }
            ResolvedNode::Chart { .. } => {
                // D014 / WP10 (docs/FORMAT.md §Chart): the engine call in
                // cells too — the host resolves the def against the data to
                // the rendered SVG.
                let id = escape_html(node_id(node));
                out.push((positioned_syntax().chart)(&id));
            }
            ResolvedNode::Gauge { .. } => {
                let id = escape_html(node_id(node));
                out.push((positioned_syntax().gauge)(&id));
            }
            ResolvedNode::Sparkline { .. } => {
                let id = escape_html(node_id(node));
                out.push((positioned_syntax().sparkline)(&id));
            }
            ResolvedNode::Map { .. } => {
                let id = escape_html(node_id(node));
                out.push((positioned_syntax().map)(&id));
            }
            ResolvedNode::Field { path, expr, .. } => {
                if let Some(total_id) = self.totals.get(node_id(node)) {
                    out.push(format!("@Model.Totals[\"{total_id}\"]"));
                } else if expr.is_some() {
                    out.push(format!(
                        "@Model.Expressions[\"{}\"]",
                        escape_html(node_id(node))
                    ));
                } else if node_format(node).is_some() && path.is_some() {
                    out.push(format!(
                        "@Model.Formats[\"{}\"]",
                        escape_html(node_id(node))
                    ));
                } else {
                    if let Some(path) = path {
                        out.push(field_expression(path, self.alias_scope.as_deref()))
                    }
                }
            }
            other => {
                let mut lines: Vec<String> = Vec::new();
                let mut ctx = EmitCtx {
                    out: &mut lines,
                    alias_scope: self.alias_scope.clone(),
                    totals: self.totals,
                    assets: self.assets,
                };
                render_node(other, 0, &mut ctx);
                out.extend(lines);
            }
        }
    }
}

// @@-escape the @page block, then rewrite the {{reportName}} header convention so the
// margin box resolves at render time. Matches the TS regex /\{\{\s*reportName\s*\}\}/g.
// (Razor: → @Model.ReportName; Vue reuses this with a literal — its <style> is static.)
pub fn replace_report_name(css: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if css[i..].starts_with("{{") {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if css[j..].starts_with("reportName") {
                let mut k = j + "reportName".len();
                while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                if css[k..].starts_with("}}") {
                    out.push_str(replacement);
                    i = k + 2;
                    continue;
                }
            }
        }
        out.push(chars_next(css, &mut i));
    }
    out
}

fn chars_next(s: &str, i: &mut usize) -> char {
    let ch = s[*i..].chars().next().unwrap_or('\u{fffd}');
    *i += ch.len_utf8();
    ch
}

fn razor_css(document: &ExportDocument) -> String {
    replace_report_name(
        &razor_escape_at(&page_setup_css(&document.page_setup)),
        "@Model.ReportName",
    )
}

fn render_cshtml(
    document: &ExportDocument,
    namespace: &str,
    diagnostics: &mut Vec<rpt_core::Diagnostic>,
) -> String {
    let positioned_layout = document.layout == rpt_core::Layout::Positioned;
    let body = if positioned_layout {
        positioned::render_positioned(document, &positioned_syntax(), diagnostics)
    } else {
        let mut out: Vec<String> = Vec::new();
        let totals = &document.totals_by_node;
        let assets = &document.assets;
        let mut ctx = EmitCtx {
            out: &mut out,
            alias_scope: None,
            totals,
            assets,
        };
        for child in root_children(&document.root) {
            render_node(&child, 1, &mut ctx);
        }
        out.join("\n")
    };
    let css = if positioned_layout {
        format!("{}\n{}", razor_css(document), positioned::EXPORT_CSS)
    } else {
        razor_css(document)
    };
    format!(
        "@model {namespace}.ReportModel\n<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <title>@Model.ReportName</title>\n  <style>\n{}\n  </style>\n</head>\n<body>\n{}\n</body>\n</html>\n",
        css, body
    )
}

const README: &str = concat!(
    "# Razor export\n",
    "\n",
    "Generated from `report.rpts` (Project IR v2; v0/v1 migrate in memory). Targets .NET 6+ (file-scoped namespaces, collection initializers).\n",
    "\n",
    "## Files\n",
    "\n",
    "- `Report.cshtml` — complete HTML document view (`@model ReportModel` + `@page` CSS)\n",
    "- `ReportModel.cs` — POCO model generated from the IR fields/repeats\n",
    "- `README.md` — this file\n",
    "\n",
    "## Rendering\n",
    "\n",
    "- ASP.NET Core (MVC/Razor Pages): copy `Report.cshtml` into the app under the model namespace and render with a `ReportModel` instance.\n",
    "- Console/services: [RazorLight](https://github.com/toddams/RazorLight) or similar compiles `.cshtml` at runtime.\n",
    "- For paginated print output, run the rendered HTML through Paged.js or a browser print pipeline.\n",
    "\n",
    "## Model mapping\n",
    "\n",
    "- `ReportName` (string) = IR `meta.name`.\n",
    "- Top-level field paths become nested POCOs: `customer.name` → `@Model.Customer.Name`.\n",
    "- Repeats become collections from the loop alias: `items as item` → `List<Item> Items`, rendered with `@foreach (var item in Model.Items)`; fields inside use the alias (`@item.Sku`).\n",
    "- Conditionals render as `@if (Model.X)` / `@if (!(Model.X))` / `@if (Model.X == \"paid\")`; inside a repeat the condition uses the alias (`@if (item.Flag)`). Number literals carry the decimal `m` suffix (`@if (Model.Total == 100m)`).\n",
    "- A conditional without a `conditions` entry (or with an unsupported operator) renders its children once behind a `@* … *@` comment placeholder — the runtime never invents data, never blanks silently.\n",
    "- A collection path nested under an outer repeat alias (`item.tags as tag`) nests on the item class: `@foreach (var tag in item.Tags)`.\n",
    "- Leaf types: string → `string`, number → `decimal`, date → `DateTime`, boolean → `bool`.\n",
    "- Conflicting paths collapse; unbound fields/repeats are not part of the model.\n",
    "- **Totals** (`totals[]`, docs/FORMAT.md): a total display node compiles to `@Model.Totals[\"id\"]` — an engine call, never an in-template re-implementation. Fill `Model.Totals` with the engine-computed values keyed by total id (the same engine the rpt-studio runtime uses); the generated model carries the `Dictionary<string, decimal> Totals` member when the report declares totals.\n",
    "- **Expressions** (`bindings[].expr`, docs/FORMAT.md §Expressions): a script binding compiles to `@Model.Expressions[\"nodeId\"]` — an engine call, never the source formula. Fill `Model.Expressions` with the engine-computed script values keyed by node id (the runtime's expression engine); the generated model carries the `Dictionary<string, object> Expressions` member when the report declares script bindings.\n",
    "- **Formatted fields** (`fields[].format`, docs/FORMAT.md §Formatting): a bound field with a declared display format compiles to `@Model.Formats[\"nodeId\"]` — an engine call, never an in-template re-implementation. Fill `Model.Formats` with the engine-formatted strings keyed by node id (the runtime's formatter applies the same closed token grammar).\n",
    "- **Rich text runs** (`runs[]`, docs/FORMAT.md §Runs): an inline dynamic run compiles to `@Model.Runs[\"textNodeId#runIndex\"]` (0-based run index inside the text node) — an engine call, never the source formula. Fill `Model.Runs` with the resolved values (the runtime's field/expr rules, the field's declared format included); the generated model declares the dictionary when the report carries dynamic runs.\n",
    "- **Visibility guards** (`visibilities[]`, docs/FORMAT.md §Visibility): a guarded node compiles to `@if (!(Model.Visibilities[\"nodeId\"])) { ... }` — the engine-computed `Visibilities` map keyed by node id (the runtime's expression engine evaluates the guard script; truthy hides the node, so the view renders where it is false). Fill `Model.Visibilities` (`Dictionary<string, bool>`); a guard the import could not lower compiles to the comment and the node stays hidden.\n",
    "- **Conditional styles** (`styleWhen[]`, docs/FORMAT.md §Conditional styles, PR5): a node with rules appends `@(Model.StyleWhen[\"nodeId\"])` to its `style` attribute. Fill `Model.StyleWhen` (`Dictionary<string, string>`) with the CSS declarations of the first truthy rule (evaluated with the current row scopes; empty when no rule matches). The rule scripts never appear in the template.\n",
    "- **Barcodes** (`barcode` nodes, docs/FORMAT.md §Barcode): a bound barcode compiles to `@Html.Raw(Model.Barcodes[\"nodeId\"])` inside the positioned wrapper box (or as a flow leaf) — an engine call, never an in-template encoder. Fill `Model.Barcodes` (`Dictionary<string, string>`) with the SVG markup the rpt-studio runtime's barcode encoder produces for the node's bound value and symbology (`@rpt-studio/runtime` exposes `barcodeSvg`); a barcode without a binding compiles to the comment and renders empty.\n",
    "- **Crosstabs** (`crosstab` nodes, docs/FORMAT.md §Crosstab): a crosstab compiles to `@Html.Raw(Model.Crosstabs[\"nodeId\"])` inside the positioned wrapper box (or as a flow leaf) — an engine call, never an in-template aggregation. Fill `Model.Crosstabs` (`Dictionary<string, string>`) with the table markup the rpt-studio runtime's crosstab walk produces for the node's def against the data (`@rpt-studio/runtime` exposes `crosstabHtmlByNode`); the generated model carries the member only when the report declares crosstab nodes.\n",
    "- **Group bands** (`repeat.groups[]`, docs/FORMAT.md §Groups): a group header/footer band compiles inside the `@foreach`, wrapped in `@if (Model.GroupStarts[\"groupId\"]) { ... }` (header — this row opens the group) or `@if (Model.GroupEnds[\"groupId\"]) { ... }` (footer — this row closes it). Fill `Model.GroupStarts`/`Model.GroupEnds` (`Dictionary<string, bool>`) per row with the engine-computed booleans, applying the same rules as the rpt-studio runtime paginator (rows ordered by the group keys, `sortDir` per key, consecutive-row key change opens/closes the group). Without them the groups never render — fill the maps, never the key expression.\n",
    "- **Row filters** (`repeats[].filter`, docs/FORMAT.md §Filters): a filtered repeat compiles to `@if (Model.Filters[\"repeatId\"]) { ... }` around the row content inside the `@foreach` — an engine call, never the source formula. Fill `Model.Filters` (`Dictionary<string, bool>`) per row with the engine-computed record-selection booleans keyed by repeat id (the runtime's expression engine evaluates the repeat's lowered script for the current row; truthy keeps it); the generated model carries the member only when the report declares filters.\n",
    "- **Rich runs, images and tables** (WP9, docs/FORMAT.md §Runs/§Images/§Tables): a text node's rich runs emit inline (`<span style=\"…\">` per styled run, `<br>` per `\"\\n\"` break run); an image node embeds the resolved asset inline as a data URI (`<img class=\"rs-image\" data-node-id=\"…\">` — a placement without data emits the comment + empty box); a table node emits the shared `<table class=\"rs-table\">` grid (`colgroup` with mm column widths, authored spans/cell styles) whose cell content speaks the same template syntax. No engine call — the span/img/table constructs exist in the target.\n",
    "- **Positioned documents** (`document.layout = \"positioned\"`): every node exports as an absolute millimetre box (`rs-abs`); repeat rows loop via `@foreach` and stack in flow inside the repeat anchor; page headers/footers (`role`) export as static stamps. Pagination is the runtime's job (docs/FORMAT.md): run the rendered view through the runtime or a browser print pipeline for paged output; `pageSetup.columns` is a paginator concern (single-column export).\n",
    "\n",
    "## Escaping notes\n",
    "\n",
    "- Razor HTML-encodes expressions automatically (`@Model.X`, `@item.X`).\n",
    "- Literal `@` in markup/CSS is emitted escaped (`@@page`, `@@top-center`, `@@bottom-right`).\n",
    "- The IR running header `{{reportName}}` is rewritten to `@Model.ReportName` in the CSS margin box.\n",
    "\n",
    "## Namespace\n",
    "\n",
    "Configured via the `rpt-studio.razorModelNamespace` setting (default: `RptStudio.Reports`).\n"
);

pub fn export(
    document: &ExportDocument,
    options: &ExportOptions,
    diagnostics: &mut Vec<rpt_core::Diagnostic>,
) -> Vec<ExportedFile> {
    let namespace = options
        .razor_namespace
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_NAMESPACE);
    vec![
        ExportedFile {
            path: "Report.cshtml".to_string(),
            content: render_cshtml(document, namespace, diagnostics),
        },
        ExportedFile {
            path: "ReportModel.cs".to_string(),
            content: build_model_cs(document, namespace),
        },
        ExportedFile {
            path: "README.md".to_string(),
            content: README.to_string(),
        },
    ]
}
