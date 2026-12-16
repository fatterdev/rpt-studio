//! Vue SFC exporter (SPA print views; single-file component with typed props).

use crate::ExportedFile;
use crate::css::{escape_html, page_setup_css, style_attr};
use crate::document::ExportDocument;
use crate::model::{PropDef, VERBATIM_NAMING, build_model_named};
use crate::positioned;
use crate::razor::replace_report_name;
use crate::resolve::{
    ResolvedNode, known_condition, node_filter, node_format, node_id, node_style_hints,
    node_visibility, root_children,
};
use rpt_core::ConditionOperator;

// Vue composes positioned boxes by inserting v-for / v-if attributes into the
// ready div tag (attribute-carrying target).
fn with_attr(div: &str, attr: &str) -> String {
    let mut d = div.to_string();
    if let Some(pos) = d.rfind('>') {
        d.insert_str(pos, &format!(" {attr}"));
    }
    d
}

fn positioned_syntax() -> positioned::Syntax {
    positioned::Syntax {
        open_repeat: |enclosing, collection, alias, div| {
            let source = vue_expression(collection, enclosing);
            let index = format!("{alias}Index");
            let attr = format!("v-for=\"({alias}, {index}) in {source}\" :key=\"{index}\"");
            vec![with_attr(div, &attr)]
        },
        close_repeat: || String::new(),
        open_condition: |condition, alias, div| {
            known_condition(Some(condition)).map(|(path, op, value)| {
                let expr = vue_expression(path, alias);
                let comparison = match (op, value) {
                    (ConditionOperator::Equals, Some(value)) => {
                        format!("{expr} === {}", js_literal(value))
                    }
                    (ConditionOperator::NotEquals, Some(value)) => {
                        format!("{expr} !== {}", js_literal(value))
                    }
                    (ConditionOperator::Falsy, _) => format!("!({expr})"),
                    _ => expr,
                };
                let attr = format!("v-if=\"{}\"", escape_html(&comparison));
                (vec![with_attr(div, &attr)], String::new())
            })
        },
        field: |path, alias| Some(format!("{{{{{}}}}}", vue_expression(path, alias))),
        // Inline dynamic run (PR2, docs/FORMAT.md §Runs): the component
        // receives the engine-resolved `runs` prop keyed by `<textNodeId>#<runIndex>`.
        run: |key| format!(r#"{{{{ runs['{key}'] }}}}"#),
        // Engine call (docs/FORMAT.md §Expressions): the component receives
        // the engine-computed `expressions` prop keyed by node id (D014/WP5).
        expr: |node_id| format!(r#"{{{{ expressions["{node_id}"] }}}}"#),
        // Engine call (docs/FORMAT.md §Totals): the component receives the
        // engine-computed `totals` prop keyed by total id.
        total: |total_id| format!("{{{{ totals.{total_id} }}}}"),
        // Engine call (docs/FORMAT.md §Formatting): the component receives the
        // engine-formatted `formats` prop keyed by node id (WP6).
        format_field: |node_id| format!(r#"{{{{ formats["{node_id}"] }}}}"#),
        // Visibility guard (docs/FORMAT.md §Visibility): the component
        // receives the engine-computed `visibilities` prop keyed by node id —
        // the node renders where its guard is falsy. The `<template v-if>`
        // wrapper is Vue's idiom for guarding without an extra DOM element.
        open_visibility: |node_id, _expr| {
            (
                vec![format!(r#"<template v-if="!(visibilities['{node_id}'])">"#)],
                "</template>".to_string(),
            )
        },
        // Group bands (docs/FORMAT.md §Groups): the component receives the
        // engine-computed `groupStarts`/`groupEnds` props keyed by group id —
        // the band prints where this row opens/closes the group (see the
        // README note); the key expression never appears in the template.
        open_group_band: |group_id, kind| {
            let map = match kind {
                positioned::GroupBandKind::Header => "groupStarts",
                positioned::GroupBandKind::Footer => "groupEnds",
            };
            (
                vec![format!(r#"<template v-if="{map}['{group_id}']">"#)],
                "</template>".to_string(),
            )
        },
        // Row filter (docs/FORMAT.md §Filters): the component receives the
        // engine-computed `filters` prop keyed by repeat id — the row renders
        // where the repeat's record-selection script is truthy (see the
        // README note); the source formula never appears in the template.
        open_filter: |node_id| {
            (
                vec![format!(r#"<template v-if="filters['{node_id}']">"#)],
                "</template>".to_string(),
            )
        },
        // Conditional styles (PR5): the `styleWhen` prop keyed by node id
        // carries the CSS declarations of the first matching rule.
        style_when: |node_id| format!("{{{{ styleWhen['{node_id}'] }}}}"),
        text: |text| escape_html(text),
        // D014 / WP10 (docs/FORMAT.md §Checkbox): the `checked` slot is the
        // Vue `:checked` binding over the value binding (expr → the
        // engine-computed `expressions` prop, D014 / WP5).
        checkbox: |node_id, path, expr, alias| match (expr, path) {
            (Some(_), _) => format!(r#" :checked="expressions['{node_id}']""#),
            (None, Some(path)) => format!(r#" :checked="{}""#, vue_expression(path, alias)),
            _ => String::new(),
        },
        // Engine call (docs/FORMAT.md §Barcode): the component receives the
        // runtime-encoded `barcodes` prop keyed by node id — the SVG markup
        // injects through `v-html` (Vue's raw-HTML idiom).
        barcode: |node_id| format!(r#"<span v-html="barcodes['{node_id}']"></span>"#),
        // Engine call (docs/FORMAT.md §Crosstab): the component receives the
        // runtime-aggregated `crosstabs` prop keyed by node id — the table
        // markup injects through `v-html` (Vue's raw-HTML idiom).
        crosstab: |node_id| format!(r#"<span v-html="crosstabs['{node_id}']"></span>"#),
        // Engine call (docs/FORMAT.md §Chart): the component receives the
        // runtime-aggregated `charts` prop keyed by node id — v-html outputs
        // the SVG markup verbatim (the markup must never be escaped).
        chart: |node_id| format!(r#"<span v-html="charts['{node_id}']"></span>"#),
        gauge: |node_id| format!(r#"<span v-html="gauges['{node_id}']"></span>"#),
        sparkline: |node_id| format!(r#"<span v-html="sparklines['{node_id}']"></span>"#),
        map: |node_id| format!(r#"<span v-html="maps['{node_id}']"></span>"#),
    }
}
use serde_json::Value;

struct EmitCtx<'a> {
    out: &'a mut Vec<String>,
    alias_scope: Option<String>,
    /// Display-node index (D014 WP4): node id → the `totals[]` id it renders.
    totals: &'a std::collections::HashMap<String, String>,
    /// `assets[]` → data URIs (D014 / WP9, docs/FORMAT.md §Images).
    assets: &'a std::collections::HashMap<String, String>,
}

// Template expressions reference the verbatim data keys: `model.customer.name` at
// the root, `item.sku` inside a repeat whose alias is `item` (loop scope first).
fn vue_expression(path: &str, alias_scope: Option<&str>) -> String {
    if let Some(scope) = alias_scope
        && let Some(rest) = path.strip_prefix(&format!("{scope}."))
    {
        return format!("{scope}.{rest}");
    }
    format!("model.{path}")
}

// JS literal for `v-if="…" === '…'"` expressions. Single quotes (the attribute is
// double-quoted); backslash/quote escaped JS-style.
fn js_literal(value: &Value) -> String {
    match value {
        Value::String(s) => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => "null".to_string(),
    }
}

fn render_node(node: &ResolvedNode, depth: usize, ctx: &mut EmitCtx) {
    // Visibility guard (D014 / WP7, docs/FORMAT.md §Visibility): the node
    // renders where the guard script is falsy — the engine-computed
    // `visibilities` prop, never the source formula. The `<template v-if>`
    // wrapper guards without an extra DOM element; an unresolved guard
    // (`expr: null`) hides the node behind the comment.
    if let Some(visibility) = node_visibility(node) {
        let pad = "  ".repeat(depth);
        let id = escape_html(node_id(node));
        if visibility.expr.is_some() {
            ctx.out
                .push(format!(r#"{pad}<template v-if="!(visibilities['{id}'])">"#));
            render_node_unguarded(node, depth, ctx);
            ctx.out.push(format!("{pad}</template>"));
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
        // v-pre keeps Text blocks literal: Vue would otherwise treat a typed
        // `{{ … }}` as an interpolation, breaking the "never evaluated" contract.
        // A text node with inline dynamic runs drops `v-pre` (the run slots are
        // interpolations) and escapes literal braces as entities instead.
        ResolvedNode::Text { runs, .. } => {
            let dynamic = runs
                .as_ref()
                .is_some_and(|runs| runs.iter().any(|run| run.is_dynamic()));
            let body = match runs {
                // Rich runs (D014 / WP9 + PR2, docs/FORMAT.md §Runs): the
                // shared generator; inline dynamic runs emit `runs['id#index']`.
                Some(runs) => {
                    let syntax = positioned_syntax();
                    if dynamic {
                        crate::css::runs_to_html_with_literal(
                            runs,
                            &mut |text| escape_html(text).replace('{', "&#123;"),
                            &mut |_, index| Some((syntax.run)(&format!("{id}#{index}"))),
                        )
                    } else {
                        crate::css::runs_to_html(runs)
                    }
                }
                None => match node {
                    ResolvedNode::Text { text, .. } => escape_html(text),
                    _ => unreachable!(),
                },
            };
            let v_pre = if dynamic { "" } else { " v-pre" };
            ctx.out.push(format!(
                "{pad}<p{v_pre} class=\"rs-text\" data-node-id=\"{id}\"{style}>{body}</p>"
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
            let mut emit = VueCellEmit {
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
                ctx.out.push(format!("{pad}{{{{ totals.{total_id} }}}}"));
                return;
            }
            if expr.is_some() {
                // Script binding → engine call (D014 / WP5), never the source
                // formula string.
                ctx.out
                    .push(format!(r#"{pad}{{{{ expressions["{id}"] }}}}"#));
                return;
            }
            if let Some(path) = path {
                if node_format(node).is_some() {
                    // WP6 (docs/FORMAT.md §Formatting): the declared format
                    // becomes the engine call — the component formats the
                    // value by node id, never re-implementing the pattern.
                    ctx.out.push(format!(r#"{pad}{{{{ formats["{id}"] }}}}"#));
                } else {
                    let expr = vue_expression(path, ctx.alias_scope.as_deref());
                    ctx.out.push(format!("{pad}{{{{{}}}}}", expr));
                }
            }
        }
        ResolvedNode::Checkbox { path, expr, .. } => {
            // D014 / WP10 (docs/FORMAT.md §Checkbox): native markup — the
            // `:checked` binding is the Vue truthiness of the value binding,
            // never a rendered "true"/"false" string.
            let slot = match (expr, path) {
                (Some(_), _) => format!(r#" :checked="expressions['{id}']""#),
                (None, Some(path)) => format!(
                    r#" :checked="{}""#,
                    vue_expression(path, ctx.alias_scope.as_deref())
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
            // component never encodes.
            if path.is_some() || expr.is_some() {
                ctx.out
                    .push(format!("{pad}{}", (positioned_syntax().barcode)(&id)));
            }
        }
        ResolvedNode::Crosstab { .. } => {
            // D014 / WP10 (docs/FORMAT.md §Crosstab): the engine call resolves
            // the node's def against the host data to the rendered table —
            // the component never aggregates. The def is the data source, so
            // there is no unbound case.
            ctx.out
                .push(format!("{pad}{}", (positioned_syntax().crosstab)(&id)));
        }
        ResolvedNode::Chart { .. } => {
            // D014 / WP10 (docs/FORMAT.md §Chart): the engine call resolves
            // the node's def against the host data to the rendered SVG —
            // the component never aggregates. The def is the data source, so
            // there is no unbound case.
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
            let source = vue_expression(collection_path, ctx.alias_scope.as_deref());
            let index = format!("{alias}Index");
            // Row filter (D014 / WP11, docs/FORMAT.md §Filters): the
            // engine-computed `filters` prop by repeat id guards the row
            // content via a `<template v-if>` (no extra DOM element); the
            // source formula never appears in the template.
            let filter = node_filter(node).is_some();
            if filter {
                ctx.out
                    .push(format!(r#"{pad}<template v-if="filters['{id}']">"#));
            }
            ctx.out.push(format!(
                "{pad}<div class=\"rs-repeat\" data-node-id=\"{id}\"{style} v-for=\"({alias}, {index}) in {source}\" :key=\"{index}\">"
            ));
            for child in children {
                render_node(
                    child,
                    depth + 1,
                    &mut EmitCtx {
                        out: ctx.out,
                        alias_scope: Some(alias.to_string()),
                        totals: ctx.totals,
                        assets: ctx.assets,
                    },
                );
            }
            ctx.out.push(format!("{pad}</div>"));
            if filter {
                ctx.out.push(format!("{pad}</template>"));
            }
        }
        ResolvedNode::Conditional {
            condition,
            children,
            ..
        } => match known_condition(condition.as_ref()) {
            Some((path, op, value)) => {
                let expr = vue_expression(path, ctx.alias_scope.as_deref());
                let comparison = match (op, value) {
                    (ConditionOperator::Equals, Some(value)) => {
                        format!("{expr} === {}", js_literal(value))
                    }
                    (ConditionOperator::NotEquals, Some(value)) => {
                        format!("{expr} !== {}", js_literal(value))
                    }
                    (ConditionOperator::Falsy, _) => format!("!({expr})"),
                    _ => expr,
                };
                ctx.out.push(format!(
                    "{pad}<div class=\"rs-conditional\" data-node-id=\"{id}\"{style} v-if=\"{}\">",
                    escape_html(&comparison)
                ));
                for child in children {
                    render_node(
                        child,
                        depth + 1,
                        &mut EmitCtx {
                            out: ctx.out,
                            alias_scope: ctx.alias_scope.clone(),
                            totals: ctx.totals,
                            assets: ctx.assets,
                        },
                    );
                }
                ctx.out.push(format!("{pad}</div>"));
            }
            None => {
                // Unbound/unsupported condition: a strict pre-validation
                // error; nothing is emitted for it.
            }
        },
    }
}

/// The cell emitter of Vue tables (D014 / WP9, docs/FORMAT.md §Tables): cell
/// leaves speak the template syntax (engine calls for totals, expressions and
/// formats, loop-scope data paths), containers render through `render_node`.
struct VueCellEmit<'a> {
    alias_scope: Option<String>,
    totals: &'a std::collections::HashMap<String, String>,
    assets: &'a std::collections::HashMap<String, String>,
}

impl crate::tables::CellEmit for VueCellEmit<'_> {
    fn cell_guard(&mut self, node: &ResolvedNode) -> (String, String) {
        (
            format!(
                r#"<template v-if="!(visibilities['{}'])">"#,
                escape_html(node_id(node))
            ),
            "</template>".to_string(),
        )
    }

    fn cell_child(&mut self, node: &ResolvedNode, out: &mut Vec<String>) {
        match node {
            ResolvedNode::Text { text, runs, .. } => out.push(match runs {
                Some(runs) => {
                    let syntax = positioned_syntax();
                    if runs.iter().any(|run| run.is_dynamic()) {
                        crate::css::runs_to_html_with_literal(
                            runs,
                            &mut |text| escape_html(text).replace('{', "&#123;"),
                            &mut |_, index| {
                                Some((syntax.run)(&format!("{}#{index}", node_id(node))))
                            },
                        )
                    } else {
                        crate::css::runs_to_html(runs)
                    }
                }
                None => escape_html(text),
            }),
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
                // cells too — same `:checked` binding, no cell style.
                let id = escape_html(node_id(node));
                let slot = match (expr, path) {
                    (Some(_), _) => format!(r#" :checked="expressions['{id}']""#),
                    (None, Some(path)) => format!(
                        r#" :checked="{}""#,
                        vue_expression(path, self.alias_scope.as_deref())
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
                    out.push(format!("{{{{ totals.{total_id} }}}}"));
                } else if expr.is_some() {
                    out.push(format!(
                        r#"{{{{ expressions["{}"] }}}}"#,
                        escape_html(node_id(node))
                    ));
                } else if node_format(node).is_some() && path.is_some() {
                    out.push(format!(
                        r#"{{{{ formats["{}"] }}}}"#,
                        escape_html(node_id(node))
                    ));
                } else {
                    if let Some(path) = path {
                        out.push(format!(
                            "{{{{{}}}}}",
                            vue_expression(path, self.alias_scope.as_deref())
                        ))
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

// C# leaf types → TS. `model.rs` builds with verbatim prop names so interfaces
// match the JSON keys the SFC receives.
fn ts_type(cs_type: &str, list: bool) -> String {
    let base = match cs_type {
        "string" => "string",
        "decimal" => "number",
        "DateTime" => "string",
        "bool" => "boolean",
        other => other,
    };
    if list {
        format!("{base}[]")
    } else {
        base.to_string()
    }
}

// WP6: any field node in the tree declares a display format — the component
// then receives the engine-formatted `formats` prop (docs/FORMAT.md §Formatting).
fn render_interfaces(document: &ExportDocument) -> String {
    let mut out = String::new();
    for class in build_model_named(document, &VERBATIM_NAMING) {
        out.push_str(&format!("interface {} {{\n", class.name));
        for PropDef { name, type_, list } in class.props() {
            out.push_str(&format!("  {name}: {};\n", ts_type(type_, *list)));
        }
        out.push_str("}\n\n");
    }
    // Totals (D014 / WP4): the engine-computed values keyed by total id; the
    // component receives the map alongside the model.
    if document.has_totals {
        out.push_str("type ReportTotals = Record<string, number | string>;\n");
    }
    // Script bindings (D014 / WP5): the engine-computed script values keyed by
    // node id, evaluated by the runtime's expression engine.
    if document.has_expressions {
        out.push_str("type ReportExpressions = Record<string, unknown>;\n");
    }
    // Inline dynamic runs (PR2): the engine-resolved values keyed by
    // `<textNodeId>#<runIndex>`.
    if document.has_runs {
        out.push_str("type ReportRuns = Record<string, unknown>;\n");
    }
    // Formatted fields (WP6): the engine-formatted strings keyed by node id.
    if document.has_formats {
        out.push_str("type ReportFormats = Record<string, string>;\n");
    }
    // Visibility guards (D014 / WP7): the engine-computed hide-when booleans
    // keyed by node id.
    if document.has_visibilities {
        out.push_str("type ReportVisibilities = Record<string, boolean>;\n");
    }
    // Row filters (D014 / WP11): the engine-computed record-selection booleans
    // keyed by repeat id.
    if document.has_filters {
        out.push_str("type ReportFilters = Record<string, boolean>;\n");
    }
    // Conditional styles (PR5): the engine-computed CSS declarations keyed by
    // node id.
    if !document.style_when_nodes.is_empty() {
        out.push_str("type ReportStyleWhen = Record<string, string>;\n");
    }
    // Group bands (D014 / WP8): the engine-computed per-row booleans keyed by
    // group id (this row opens/closes the group).
    if document.has_groups {
        out.push_str("type ReportGroupMarks = Record<string, boolean>;\n");
    }
    // Barcodes (D014 / WP10, docs/FORMAT.md §Barcode): the runtime-encoded
    // SVG markup keyed by node id.
    if document.has_barcodes {
        out.push_str("type ReportBarcodes = Record<string, string>;\n");
    }
    // Crosstabs (D014 / WP10, docs/FORMAT.md §Crosstab): the runtime-aggregated
    // table markup keyed by node id.
    if document.has_crosstabs {
        out.push_str("type ReportCrosstabs = Record<string, string>;\n");
    }
    // Charts (D014 / WP10, docs/FORMAT.md §Chart): the runtime-aggregated
    // SVG markup keyed by node id.
    if document.has_charts {
        out.push_str("type ReportCharts = Record<string, string>;\n");
    }
    // CE3 visual kinds (D018, docs/FORMAT.md §Gauge/§Sparkline/§Map): the
    // runtime SVG markup keyed by node id.
    if document.has_gauges {
        out.push_str("type ReportGauges = Record<string, string>;\n");
    }
    if document.has_sparklines {
        out.push_str("type ReportSparklines = Record<string, string>;\n");
    }
    if document.has_maps {
        out.push_str("type ReportMaps = Record<string, string>;\n");
    }
    out.trim_end_matches('\n').to_string()
}

// Vue <style> is static CSS: the `{{reportName}}` header convention is resolved at
// export time to the literal meta.name; other template expressions stay literal.
fn vue_css(document: &ExportDocument) -> String {
    let name = document
        .meta_name
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    replace_report_name(&page_setup_css(&document.page_setup), &name)
}

fn render_sfc(document: &ExportDocument, diagnostics: &mut Vec<rpt_core::Diagnostic>) -> String {
    let positioned_layout = document.layout == rpt_core::Layout::Positioned;
    let assets = &document.assets;
    let body = if positioned_layout {
        positioned::render_positioned(document, &positioned_syntax(), diagnostics)
    } else {
        let mut lines: Vec<String> = Vec::new();
        let totals = &document.totals_by_node;
        let mut ctx = EmitCtx {
            out: &mut lines,
            alias_scope: None,
            totals,
            assets,
        };
        for child in root_children(&document.root) {
            render_node(&child, 1, &mut ctx);
        }
        lines.join("\n")
    };
    let css = if positioned_layout {
        format!("{}\n{}", vue_css(document), positioned::EXPORT_CSS)
    } else {
        vue_css(document)
    };
    let mut props = "defineProps<{\n  model: ReportModel;".to_string();
    if document.has_totals {
        props.push_str("\n  totals: ReportTotals;");
    }
    if document.has_expressions {
        props.push_str("\n  expressions: ReportExpressions;");
    }
    if document.has_runs {
        props.push_str("\n  runs: ReportRuns;");
    }
    if document.has_formats {
        props.push_str("\n  formats: ReportFormats;");
    }
    if document.has_visibilities {
        props.push_str("\n  visibilities: ReportVisibilities;");
    }
    if document.has_filters {
        props.push_str("\n  filters: ReportFilters;");
    }
    if !document.style_when_nodes.is_empty() {
        props.push_str("\n  styleWhen: ReportStyleWhen;");
    }
    if document.has_groups {
        props.push_str("\n  groupStarts: ReportGroupMarks;");
        props.push_str("\n  groupEnds: ReportGroupMarks;");
    }
    if document.has_barcodes {
        props.push_str("\n  barcodes: ReportBarcodes;");
    }
    if document.has_crosstabs {
        props.push_str("\n  crosstabs: ReportCrosstabs;");
    }
    if document.has_charts {
        props.push_str("\n  charts: ReportCharts;");
    }
    if document.has_gauges {
        props.push_str("\n  gauges: ReportGauges;");
    }
    if document.has_sparklines {
        props.push_str("\n  sparklines: ReportSparklines;");
    }
    if document.has_maps {
        props.push_str("\n  maps: ReportMaps;");
    }
    props.push_str("\n}>();");
    format!(
        "<template>\n{}\n</template>\n\n<script setup lang=\"ts\">\n{}\n\n{}\n</script>\n\n<style>\n{}\n</style>\n",
        body,
        render_interfaces(document),
        props,
        css
    )
}

const README: &str = concat!(
    "# Vue export\n",
    "\n",
    "Generated from `report.rpts` (Project IR v2; v0/v1 migrate in memory). Single-file component (SFC) for Vue 3 `<script setup>` apps.\n",
    "\n",
    "## Files\n",
    "\n",
    "- `Report.vue` — print-view component (`<template>` + typed props + `@page` CSS)\n",
    "- `README.md` — this file\n",
    "\n",
    "## Usage\n",
    "\n",
    "```vue\n",
    "<script setup lang=\"ts\">\n",
    "import Report from './Report.vue';\n",
    "import data from './report-data.json';\n",
    "</script>\n",
    "\n",
    "<template>\n",
    "  <Report :model=\"data\" />\n",
    "</template>\n",
    "```\n",
    "\n",
    "The `model` prop is the report data object (same shape as the Handlebars `sample-data.json` convention: top-level field groups plus `reportName`).\n",
    "\n",
    "## Mapping\n",
    "\n",
    "| IR | Output |\n",
    "|----|--------|\n",
    "| section | `<section class=\"rs-section\" data-node-id=\"…\">` |\n",
    "| text | `<p v-pre class=\"rs-text\">` — literal, never compiled as template syntax |\n",
    "| field (bound) | `{{model.customer.name}}` (alias scope inside repeats: `{{item.sku}}`) |\n",
    "| field (unbound) | HTML comment placeholder |\n",
    "| repeat | `v-for=\"(item, itemIndex) in model.items\" :key=\"itemIndex\"` |\n",
    "| conditional | `v-if=\"model.x\"` / `v-if=\"!(model.x)\"` / `v-if=\"model.x === 'paid'\"` / `v-if=\"model.x !== 'paid'\"` |\n",
    "| pageSetup | `@page` CSS inside the SFC `<style>` |\n",
    "| styleHints | inline `style` attribute (lengths in mm, font sizes in pt) |\n",
    "| text (runs) | inline rich runs — `<span style=\"…\">` per styled run, `<br>` per `\"\\n\"` break (WP9, docs/FORMAT.md §Runs) |\n",
    "| image | `<img class=\"rs-image\" data-node-id=\"…\">` — the resolved asset embeds inline as a data URI; a placement without data emits the comment + empty box (WP9, docs/FORMAT.md §Images) |\n",
    "| table | `<table class=\"rs-table\">` with a `colgroup` (mm column widths) and authored spans/styles; cell children speak the template syntax (WP9, docs/FORMAT.md §Tables) |\n",
    "\n",
    "## Notes\n",
    "\n",
    "- Text nodes carry `v-pre`: template expressions typed into a Text block are **not** evaluated — use Field blocks for data.\n",
    "- The interfaces in the `<script setup>` block mirror the IR field paths verbatim (`customer.name` → `Customer.name`); declare your fields in the IR so types stay accurate.\n",
    "- Vue interpolations are auto-escaped (`{{model.x}}` is safe HTML output).\n",
    "- The running header `{{reportName}}` resolves to the literal IR `meta.name` at export time — Vue `<style>` is static CSS and cannot read props. Other template expressions in headers remain literal.\n",
    "- **Totals** (`totals[]`, docs/FORMAT.md): a total display node compiles to `{{ totals.id }}` — an engine call, never an in-template re-implementation. Pass the engine-computed `totals` map (keyed by total id, same engine as the rpt-studio runtime) as the `totals` prop; the component declares `totals: ReportTotals` when the report declares totals.\n",
    "- **Expressions** (`bindings[].expr`, docs/FORMAT.md §Expressions): a script binding compiles to `{{ expressions[\"nodeId\"] }}` — an engine call, never the source formula. Pass the engine-computed `expressions` map (keyed by node id, the runtime's expression engine) as the `expressions` prop; the component declares `expressions: ReportExpressions` when the report declares script bindings.\n",
    "- **Formatted fields** (`fields[].format`, docs/FORMAT.md §Formatting): a bound field with a declared display format compiles to `{{ formats[\"nodeId\"] }}` — an engine call, never an in-template re-implementation. Pass the engine-formatted `formats` map (keyed by node id, the runtime's formatter applies the same closed token grammar) as the `formats` prop; the component declares `formats: ReportFormats` when the report declares formatted fields.\n",
    "- **Rich text runs** (`runs[]`, docs/FORMAT.md §Runs): an inline dynamic run compiles to `{{ runs['textNodeId#runIndex'] }}` (0-based run index inside the text node) — an engine call, never the source formula. Pass the engine-resolved `runs` map as the `runs` prop; the component declares `runs: ReportRuns` when the report carries dynamic runs.\n",
    "- **Visibility guards** (`visibilities[]`, docs/FORMAT.md §Visibility): a guarded node compiles to `<template v-if=\"!(visibilities['nodeId'])\"> ... </template>` — the engine-computed `visibilities` map keyed by node id (the runtime's expression engine evaluates the guard script; truthy hides the node, so the component renders where it is falsy). Pass the `visibilities` prop; a guard the import could not lower compiles to the comment and the node stays hidden.\n",
    "- **Conditional styles** (`styleWhen[]`, docs/FORMAT.md §Conditional styles, PR5): a node with rules appends `{{ styleWhen['nodeId'] }}` to its `style` attribute. Pass the `styleWhen` prop with the CSS declarations of the first truthy rule (evaluated with the current row scopes; empty when no rule matches). The rule scripts never appear in the template.\n",
    "- **Group bands** (`repeat.groups[]`, docs/FORMAT.md §Groups): a group header/footer band compiles inside the `v-for`, wrapped in `<template v-if=\"groupStarts['groupId']\"> ... </template>` (header — this row opens the group) or `<template v-if=\"groupEnds['groupId']\"> ... </template>` (footer — this row closes it). Pass the `groupStarts`/`groupEnds` props per row with the engine-computed booleans, applying the same rules as the rpt-studio runtime paginator (rows ordered by the group keys, `sortDir` per key, consecutive-row key change opens/closes the group). Without them the groups never render — pass the maps, never the key expression.\n",
    "- **Row filters** (`repeats[].filter`, docs/FORMAT.md §Filters): a filtered repeat compiles to `<template v-if=\"filters['repeatId']\"> ... </template>` around the row content inside the `v-for` — the engine-computed `filters` prop keyed by repeat id (the runtime's expression engine evaluates the repeat's record-selection script for the current row; truthy keeps it). Pass the prop; never the source formula.\n",
    "- **Barcodes** (`barcode` nodes, docs/FORMAT.md §Barcode): a bound barcode compiles to `<span v-html=\"barcodes['nodeId']\"></span>` (inside the positioned wrapper box for positioned reports) — an engine call, never an in-template encoder. Pass the `barcodes` prop with the SVG markup the rpt-studio runtime's barcode encoder produces for the node's bound value and symbology (`barcodeSvg` on the runtime facade); a barcode without a binding compiles to the comment and renders empty.\n",
    "- **Crosstabs** (`crosstab` nodes, docs/FORMAT.md §Crosstab): a crosstab compiles to `<span v-html=\"crosstabs['nodeId']\"></span>` (inside the positioned wrapper box for positioned reports) — an engine call, never an in-template aggregation. Pass the `crosstabs` prop with the table markup the rpt-studio runtime's crosstab walk produces for the node's def against the data (`crosstabHtmlByNode` on the runtime facade); the component declares the prop only when the report carries crosstab nodes.\n",
    "- A conditional without a `conditions` entry (or with an unsupported operator) renders its children once behind a placeholder comment — the runtime never invents data, never blanks silently.\n"
);

pub fn export(
    document: &ExportDocument,
    diagnostics: &mut Vec<rpt_core::Diagnostic>,
) -> Vec<ExportedFile> {
    vec![
        ExportedFile {
            path: "Report.vue".to_string(),
            content: render_sfc(document, diagnostics),
        },
        ExportedFile {
            path: "README.md".to_string(),
            content: README.to_string(),
        },
    ]
}
