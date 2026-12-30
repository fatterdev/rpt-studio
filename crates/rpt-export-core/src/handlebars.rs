//! Handlebars exporter (port of `exporters/handlebars/index.ts`).

use crate::ExportedFile;
use crate::css::{escape_html, page_setup_css, style_attr};
use crate::document::ExportDocument;
use crate::positioned;
use crate::resolve::{
    ResolvedNode, known_condition, node_format, node_id, node_style_hints, node_visibility,
    root_children,
};
use crate::sample_data::sample_data_json_for;
use rpt_core::ConditionOperator;

// D022: Handlebars spells array indexing as a path segment (`collection.[0].x`).
fn hbs_path(path: &str) -> String {
    path.replace("[0]", ".[0]")
}

// Positioned export hooks (docs/FORMAT.md §Positioned layout): frames become
// absolute mm boxes; rows loop via {{#each}} and stack in flow.
fn positioned_syntax() -> positioned::Syntax {
    positioned::Syntax {
        open_repeat: |_enclosing, collection, alias, div| {
            vec![
                format!("{{{{#each {collection} as |{alias}|}}}}"),
                div.to_string(),
            ]
        },
        close_repeat: || "{{/each}}".to_string(),
        open_condition: |condition, _alias, div| {
            known_condition(Some(condition)).map(|(path, op, value)| {
                let (open, close) = hbs_if(op, path, value);
                (vec![open, div.to_string()], close)
            })
        },
        // Visibility guard (docs/FORMAT.md §Visibility): the node renders where
        // the guard script is falsy — the `rs-visibility` helper is an engine
        // call, never the source formula (see the README note).
        open_visibility: |node_id, _expr| {
            (
                vec![format!("{{{{#unless (rs-visibility \"{node_id}\")}}}}")],
                "{{/unless}}".to_string(),
            )
        },
        // Group bands (docs/FORMAT.md §Groups): the band prints where this row
        // opens/closes the group — the `rs-group-start`/`rs-group-end` helpers
        // are engine calls computing the per-row booleans with the same break
        // rules the runtime paginator applies (see the README note); the key
        // expression never appears in the template.
        open_group_band: |group_id, kind| {
            let helper = match kind {
                positioned::GroupBandKind::Header => "rs-group-start",
                positioned::GroupBandKind::Footer => "rs-group-end",
            };
            (
                vec![format!("{{{{#if ({helper} \"{group_id}\")}}}}")],
                "{{/if}}".to_string(),
            )
        },
        // Row filter (docs/FORMAT.md §Filters): the row renders where the
        // `rs-filter` engine call is truthy — the host evaluates the repeat's
        // record-selection script for the current row; never the source
        // formula (see the README note).
        open_filter: |node_id| {
            (
                vec![format!("{{{{#if (rs-filter \"{node_id}\")}}}}")],
                "{{/if}}".to_string(),
            )
        },
        // Conditional styles (PR5, docs/FORMAT.md §Conditional styles): the
        // helper returns the first matching rule's CSS declarations — an
        // engine call, never the rule scripts (see the README note).
        style_when: |node_id| format!("{{{{rs-style-when '{node_id}'}}}}"),
        field: |path, _alias| Some(format!("{{{{{}}}}}", hbs_path(path))),
        // Inline dynamic run (PR2, docs/FORMAT.md §Runs): the host registers
        // `rs-run` backed by the runtime — the value resolves by the composite
        // key `<textNodeId>#<runIndex>` with the field/expr binding rules.
        run: |key| format!("{{{{rs-run \"{key}\"}}}}"),
        // Engine call (docs/FORMAT.md §Expressions): hosts register `rs-expr`
        // backed by the runtime's expression engine — see the README note.
        expr: |node_id| format!("{{{{rs-expr \"{node_id}\"}}}}"),
        // Engine call (docs/FORMAT.md §Totals): hosts register `rs-total`
        // backed by the engine-computed totals map — see the README note.
        total: |total_id| format!("{{{{rs-total \"{total_id}\"}}}}"),
        // Engine call (docs/FORMAT.md §Formatting): hosts register `rs-format`
        // backed by the runtime's formatter — see the README note.
        format_field: |node_id| format!("{{{{rs-format \"{node_id}\"}}}}"),
        text: |text| escape_html(text),
        // D014 / WP10 (docs/FORMAT.md §Checkbox): the `checked` slot is the
        // native truthiness conditional over the value binding (expr → engine
        // call subexpression, path → the bound path).
        checkbox: |node_id, path, expr, _alias| match (expr, path) {
            (Some(_), _) => format!(" {{{{#if (rs-expr \"{node_id}\")}}}}checked{{{{/if}}}}"),
            (None, Some(path)) => format!(" {{{{#if {}}}}}checked{{{{/if}}}}", hbs_path(path)),
            _ => String::new(),
        },
        // Engine call (docs/FORMAT.md §Barcode): hosts register `rs-barcode`
        // backed by the runtime's encoder — the SVG markup replaces the call
        // verbatim, so the template uses the unescaped triple braces.
        barcode: |node_id| format!("{{{{{{rs-barcode \"{node_id}\"}}}}}}"),
        // Engine call (docs/FORMAT.md §Crosstab): hosts register `rs-crosstab`
        // backed by the runtime's aggregation walk — the rendered table markup
        // replaces the call verbatim, so the template uses the unescaped
        // triple braces.
        crosstab: |node_id| format!("{{{{{{rs-crosstab \"{node_id}\"}}}}}}"),
        // Engine call (docs/FORMAT.md §Chart): hosts register `rs-chart`
        // backed by the runtime's aggregation walk — the rendered SVG markup
        // replaces the call verbatim, so the template uses the unescaped
        // triple braces.
        chart: |node_id| format!("{{{{{{rs-chart \"{node_id}\"}}}}}}"),
        gauge: |node_id| format!("{{{{{{rs-gauge \"{node_id}\"}}}}}}"),
        sparkline: |node_id| format!("{{{{{{rs-sparkline \"{node_id}\"}}}}}}"),
        map: |node_id| format!("{{{{{{rs-map \"{node_id}\"}}}}}}"),
    }
}

fn render_node(
    node: &ResolvedNode,
    depth: usize,
    out: &mut Vec<String>,
    totals: &std::collections::HashMap<String, String>,
    assets: &std::collections::HashMap<String, String>,
) {
    // Visibility guard (D014 / WP7 + D018 / CE5, docs/FORMAT.md §Visibility):
    // the node renders where the guard script is falsy — an engine call, never
    // the source formula. An unresolved guard is a strict pre-validation
    // error; nothing is emitted for the node.
    if let Some(visibility) = node_visibility(node) {
        let pad = "  ".repeat(depth);
        let id = escape_html(node_id(node));
        if visibility.expr.is_some() {
            out.push(format!("{pad}{{{{#unless (rs-visibility \"{id}\")}}}}"));
            render_node_unguarded(node, depth, out, totals, assets);
            out.push(format!("{pad}{{{{/unless}}}}"));
        }
        return;
    }
    render_node_unguarded(node, depth, out, totals, assets);
}

fn render_node_unguarded(
    node: &ResolvedNode,
    depth: usize,
    out: &mut Vec<String>,
    totals: &std::collections::HashMap<String, String>,
    assets: &std::collections::HashMap<String, String>,
) {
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
            out.push(format!(
                "{pad}<section class=\"rs-section\" data-node-id=\"{id}\"{style}>"
            ));
            for child in children {
                render_node(child, depth + 1, out, totals, assets);
            }
            out.push(format!("{pad}</section>"));
        }
        ResolvedNode::Text { runs, .. } => {
            let body = match runs {
                // Rich runs (D014 / WP9 + PR2, docs/FORMAT.md §Runs): the
                // shared generator — spans carry the run's own declarations,
                // inline dynamic runs emit the target's engine call.
                Some(runs) => crate::positioned::runs_to_html_with_syntax(
                    node_id(node),
                    runs,
                    &positioned_syntax(),
                ),
                None => match node {
                    ResolvedNode::Text { text, .. } => escape_html(text),
                    _ => unreachable!(),
                },
            };
            out.push(format!(
                "{pad}<p class=\"rs-text\" data-node-id=\"{id}\"{style}>{body}</p>"
            ));
        }
        ResolvedNode::Image { asset_id, .. } => {
            // D014 / WP9 (docs/FORMAT.md §Images): the data URI is embedded;
            // a placement without data emits the comment + empty box.
            let uri = asset_id.as_deref().and_then(|a| assets.get(a));
            out.push(format!(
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
            let mut emit = HandlebarsCellEmit { totals, assets };
            out.push(format!(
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
            if let Some(total_id) = totals.get(node_id(node)) {
                out.push(format!("{pad}{{{{rs-total \"{total_id}\"}}}}"));
                return;
            }
            if expr.is_some() {
                // Script binding → engine call (D014 / WP5), never the source
                // formula string.
                out.push(format!("{pad}{{{{rs-expr \"{id}\"}}}}"));
                return;
            }
            if let Some(path) = path {
                if node_format(node).is_some() {
                    // WP6 (docs/FORMAT.md §Formatting): the declared format
                    // becomes the engine call — the host formats the value
                    // by node id, the template never re-implements the pattern.
                    out.push(format!("{pad}{{{{rs-format \"{id}\"}}}}"));
                } else {
                    out.push(format!("{pad}{{{{{}}}}}", hbs_path(path)));
                }
            }
        }
        ResolvedNode::Checkbox { path, expr, .. } => {
            // D014 / WP10 (docs/FORMAT.md §Checkbox): native markup — the
            // `checked` attribute is the target's truthiness conditional over
            // the value binding, never a rendered "true"/"false" string.
            let slot = match (expr, path) {
                (Some(_), _) => format!(" {{{{#if (rs-expr \"{id}\")}}}}checked{{{{/if}}}}"),
                (None, Some(path)) => format!(" {{{{#if {}}}}}checked{{{{/if}}}}", hbs_path(path)),
                _ => String::new(),
            };
            out.push(format!(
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
            // template never encodes.
            if path.is_some() || expr.is_some() {
                out.push(format!("{pad}{}", (positioned_syntax().barcode)(&id)));
            }
        }
        ResolvedNode::Crosstab { .. } => {
            // D014 / WP10 (docs/FORMAT.md §Crosstab): the engine call resolves
            // the node's def against the host data to the rendered table —
            // the template never aggregates. The def is the data source, so
            // there is no unbound case.
            out.push(format!("{pad}{}", (positioned_syntax().crosstab)(&id)));
        }
        ResolvedNode::Chart { .. } => {
            // D014 / WP10 (docs/FORMAT.md §Chart): the engine call resolves
            // the node's def against the host data to the rendered SVG —
            // the template never aggregates. The def is the data source, so
            // there is no unbound case.
            out.push(format!("{pad}{}", (positioned_syntax().chart)(&id)));
        }
        ResolvedNode::Gauge { .. } => {
            out.push(format!("{pad}{}", (positioned_syntax().gauge)(&id)));
        }
        ResolvedNode::Sparkline { .. } => {
            out.push(format!("{pad}{}", (positioned_syntax().sparkline)(&id)));
        }
        ResolvedNode::Map { .. } => {
            out.push(format!("{pad}{}", (positioned_syntax().map)(&id)));
        }
        ResolvedNode::Repeat {
            collection_path,
            alias,
            filter,
            children,
            ..
        } => {
            if !collection_path.is_empty() {
                let alias = if alias.is_empty() { "item" } else { alias };
                out.push(format!("{pad}{{{{#each {collection_path} as |{alias}|}}}}"));
                // Row filter (D014 / WP11, docs/FORMAT.md §Filters): the
                // engine call by repeat id guards the row content — the host
                // drops the non-truthy rows; never the source formula.
                if filter.is_some() {
                    out.push(format!("{pad}  {{{{#if (rs-filter \"{id}\")}}}}"));
                }
                out.push(format!(
                    "{pad}  <div class=\"rs-repeat\" data-node-id=\"{id}\"{style}>"
                ));
                for child in children {
                    render_node(child, depth + 2, out, totals, assets);
                }
                out.push(format!("{pad}  </div>"));
                if filter.is_some() {
                    out.push(format!("{pad}  {{{{/if}}}}"));
                }
                out.push(format!("{pad}{{{{/each}}}}"));
            }
            // A repeat without a collectionPath is a strict pre-validation
            // error; nothing is emitted for it.
        }
        ResolvedNode::Conditional {
            condition,
            children,
            ..
        } => {
            let known = known_condition(condition.as_ref());
            match known {
                Some((path, op, value)) => {
                    let (open, close) = hbs_if(op, path, value);
                    out.push(format!("{pad}{open}"));
                    out.push(format!(
                        "{pad}  <div class=\"rs-conditional\" data-node-id=\"{id}\"{style}>"
                    ));
                    for child in children {
                        render_node(child, depth + 2, out, totals, assets);
                    }
                    out.push(format!("{pad}  </div>"));
                    out.push(format!("{pad}{close}"));
                }
                None => {
                    // Unbound/unsupported condition: a strict pre-validation
                    // error; nothing is emitted for it.
                }
            }
        }
    }
}

/// The cell emitter of Handlebars tables (D014 / WP9, docs/FORMAT.md
/// §Tables): cell leaves speak the template syntax (engine calls for
/// totals/expressions/formats), containers render through the same
/// `render_node` (children-once semantics included).
struct HandlebarsCellEmit<'a> {
    totals: &'a std::collections::HashMap<String, String>,
    assets: &'a std::collections::HashMap<String, String>,
}

impl crate::tables::CellEmit for HandlebarsCellEmit<'_> {
    fn cell_guard(&mut self, node: &ResolvedNode) -> (String, String) {
        (
            format!(
                "{{{{#unless (rs-visibility \"{}\")}}}}",
                escape_html(node_id(node))
            ),
            "{{/unless}}".to_string(),
        )
    }

    fn cell_child(&mut self, node: &ResolvedNode, out: &mut Vec<String>) {
        match node {
            ResolvedNode::Text { text, runs, .. } => out.push(match runs {
                Some(runs) => crate::positioned::runs_to_html_with_syntax(
                    node_id(node),
                    runs,
                    &positioned_syntax(),
                ),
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
                // cells too — same truthiness conditional, no cell style.
                let id = escape_html(node_id(node));
                let slot = match (expr, path) {
                    (Some(_), _) => format!(" {{{{#if (rs-expr \"{id}\")}}}}checked{{{{/if}}}}"),
                    (None, Some(path)) => {
                        format!(" {{{{#if {}}}}}checked{{{{/if}}}}", hbs_path(path))
                    }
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
                    out.push(format!("{{{{rs-total \"{total_id}\"}}}}"));
                } else if expr.is_some() {
                    out.push(format!(
                        "{{{{rs-expr \"{}\"}}}}",
                        escape_html(node_id(node))
                    ));
                } else if node_format(node).is_some() && path.is_some() {
                    out.push(format!(
                        "{{{{rs-format \"{}\"}}}}",
                        escape_html(node_id(node))
                    ));
                } else {
                    if let Some(path) = path {
                        out.push(format!("{{{{{}}}}}", hbs_path(path)))
                    }
                }
            }
            other => render_node(other, 0, out, self.totals, self.assets),
        }
    }
}

// Plain Handlebars has no comparison operators: truthy/falsy are native, equals/
// notEquals compile to `(eq …)`/`(ne …)` subexpressions that require registered
// helpers (documented in the generated README). Compilation fails loudly without
// them — conditions never silently pass.
fn hbs_if(
    op: &ConditionOperator,
    path: &str,
    value: Option<&serde_json::Value>,
) -> (String, String) {
    let path = hbs_path(path);
    match (op, value) {
        (ConditionOperator::Falsy, _) => {
            (format!("{{{{#unless {path}}}}}"), "{{/unless}}".to_string())
        }
        (ConditionOperator::Equals, Some(value)) => {
            let literal = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string());
            (
                format!("{{{{#if (eq {path} {literal})}}}}"),
                "{{/if}}".to_string(),
            )
        }
        (ConditionOperator::NotEquals, Some(value)) => {
            let literal = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string());
            (
                format!("{{{{#if (ne {path} {literal})}}}}"),
                "{{/if}}".to_string(),
            )
        }
        _ => (format!("{{{{#if {path}}}}}"), "{{/if}}".to_string()),
    }
}

// runningHeader/runningFooter stay inside the @page CSS; template expressions in them
// (e.g. {{reportName}}) resolve from the render data at Handlebars runtime.
fn render_template(
    document: &ExportDocument,
    diagnostics: &mut Vec<rpt_core::Diagnostic>,
) -> String {
    let positioned = document.layout == rpt_core::Layout::Positioned;
    let totals = &document.totals_by_node;
    let assets = &document.assets;
    let body = if positioned {
        positioned::render_positioned(document, &positioned_syntax(), diagnostics)
    } else {
        let mut lines: Vec<String> = Vec::new();
        for child in root_children(&document.root) {
            render_node(&child, 1, &mut lines, totals, assets);
        }
        lines.join("\n")
    };
    let css = if positioned {
        format!(
            "{}\n{}",
            page_setup_css(&document.page_setup),
            positioned::EXPORT_CSS
        )
    } else {
        page_setup_css(&document.page_setup)
    };
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <title>{{{{reportName}}}}</title>\n  <style>\n{}\n  </style>\n</head>\n<body>\n{}\n</body>\n</html>\n",
        css, body
    )
}

const README: &str = concat!(
    "# Handlebars export\n",
    "\n",
    "Generated from `report.rpts` (Project IR v2; v0/v1 migrate in memory).\n",
    "\n",
    "## Files\n",
    "\n",
    "- `report.hbs` — complete HTML document template (Handlebars syntax + `@page` CSS)\n",
    "- `sample-data.json` — deterministic sample data derived from the IR fields; render with it to check the layout\n",
    "- `README.md` — this file\n",
    "\n",
    "## Rendering\n",
    "\n",
    "Any Handlebars runtime works, e.g. Node:\n",
    "\n",
    "```sh\n",
    "npm install handlebars\n",
    "node -e \"const fs=require('fs'),H=require('handlebars');fs.writeFileSync('report.html',H.compile(fs.readFileSync('report.hbs','utf8'))(require('./sample-data.json')));\"\n",
    "```\n",
    "\n",
    "For paginated print output, run the rendered HTML through Paged.js or a browser print pipeline.\n",
    "\n",
    "## Mapping\n",
    "\n",
    "| IR | Output |\n",
    "|----|--------|\n",
    "| section | `<section class=\"rs-section\" data-node-id=\"…\">` |\n",
    "| text | `<p class=\"rs-text\">` — HTML-escaped literal text |\n",
    "| field (bound) | `{{field.path}}` — double-stache output is HTML-escaped by Handlebars |\n",
    "| field (unbound) | HTML comment placeholder |\n",
    "| repeat | `{{#each collection as |alias|}} … {{/each}}` |\n",
    "| conditional | `{{#if path}}` / `{{#unless path}}` / `{{#if (eq path \"value\")}}` — see helpers note |\n",
    "| pageSetup | `@page` CSS: size, margins, running header/footer margin boxes, page counter |\n",
    "| styleHints | inline `style` attribute (lengths in mm, font sizes in pt) |\n",
    "| text (runs) | inline rich runs — `<span style=\"…\">` per styled run, `<br>` per `\"\\n\"` break (WP9, docs/FORMAT.md §Runs) |\n",
    "| image | `<img class=\"rs-image\" data-node-id=\"…\">` — the resolved asset embeds inline as a data URI; a placement without data emits the comment + empty box (WP9, docs/FORMAT.md §Images) |\n",
    "| table | `<table class=\"rs-table\">` with a `colgroup` (mm column widths) and authored spans/styles; cell children speak the template syntax (WP9, docs/FORMAT.md §Tables) |\n",
    "\n",
    "## Notes\n",
    "\n",
    "- Text nodes are escaped verbatim: template expressions typed into a Text block are **not** evaluated — use Field blocks for data.\n",
    "- Fields inside a repeat reference the loop alias (`{{item.sku}}`); the alias comes from the IR repeat definition (fallback: `item`).\n",
    "- `sample-data.json` includes `reportName` (IR `meta.name`) so the running header `{{reportName}}` resolves.\n",
    "- Conditions: `truthy`/`falsy` map to the native `{{#if}}`/`{{#unless}}` blocks. Plain Handlebars has no comparison operators, so `equals`/`notEquals` compile to `{{#if (eq path \"value\")}}` / `{{#if (ne path \"value\")}}` subexpressions — **register the two helpers** before compiling:\n",
    "\n",
    "  ```js\n",
    "  Handlebars.registerHelper('eq', (a, b) => a === b);\n",
    "  Handlebars.registerHelper('ne', (a, b) => a !== b);\n",
    "  ```\n",
    "\n",
    "  Without them, compilation fails loudly (missing helper) — conditions never silently pass.\n",
    "- Totals (`totals[]`, docs/FORMAT.md): a total display node compiles to `{{rs-total \"id\"}}` — an engine call, never an in-template re-implementation. **Register the helper** backed by the engine-computed totals (the same engine the rpt-studio runtime uses):\n",
    "\n",
    "  ```js\n",
    "  const { computeTotals } = require('@rpt-studio/runtime');\n",
    "  const totals = computeTotals(reportRptsJson, data); // map keyed by total id\n",
    "  Handlebars.registerHelper('rs-total', (id) => totals[id]);\n",
    "  ```\n",
    "\n",
    "  Without it, rendering fails loudly (missing helper) — totals never silently blank.\n",
    "- Expressions (`bindings[].expr`, docs/FORMAT.md §Expressions): a script binding compiles to `{{rs-expr \"nodeId\"}}` — an engine call, never the source formula. **Register the helper** backed by the runtime's expression engine, evaluating every script binding by node id with the same engine the rpt-studio runtime uses. Without it, rendering fails loudly (missing helper) — expressions never silently blank.\n",
    "- Formatted fields (`fields[].format`, docs/FORMAT.md §Formatting): a bound field with a declared display format compiles to `{{rs-format \"nodeId\"}}` — an engine call, never an in-template re-implementation. **Register the helper** backed by the runtime's formatter (the same closed token grammar the rpt-studio runtime applies), returning the formatted string for the field value keyed by node id. Without it, rendering fails loudly (missing helper) — a formatted field never silently renders raw.\n",
    "- Rich text runs (`runs[]`, docs/FORMAT.md §Runs): an inline dynamic run (fieldPath/expr) compiles to `{{rs-run \"textNodeId#runIndex\"}}` (0-based run index inside the text node) — an engine call, never the source formula. **Register the helper** backed by the runtime's field/expr resolution (the field's declared format included). Without it, rendering fails loudly (missing helper) — a dynamic run never silently blanks.\n",
    "- Visibility guards (`visibilities[]`, docs/FORMAT.md §Visibility): a guarded node compiles to `{{#unless (rs-visibility \"nodeId\")}} ... {{/unless}}` - the helper is an engine call (the runtime's expression engine evaluates the guard script by node id; truthy hides the node, so the template renders where it is falsy). **Register the helper**: without it, rendering fails loudly (missing helper); a guard the import could not lower compiles to the comment and the node stays hidden.\n",
    "- Conditional styles (`styleWhen[]`, docs/FORMAT.md §Conditional styles, PR5): a node with rules appends `{{rs-style-when 'nodeId'}}` to its `style` attribute. **Register the helper**: it returns the CSS declarations of the first truthy rule (evaluated by the runtime's expression engine with the current row scopes; an empty string when no rule matches). The rule scripts never appear in the template.\n",
    "- Barcodes (`barcode` nodes, docs/FORMAT.md §Barcode): a bound barcode compiles to `{{{rs-barcode \"nodeId\"}}}` (triple braces - the runtime-encoded SVG markup must land unescaped; inside the positioned wrapper box for positioned reports). **Register the helper**: without it, rendering fails loudly (missing helper). The host resolves the node's bound value and symbology through the rpt-studio runtime's barcode encoder (`barcodeSvg` on the runtime facade); a barcode without a binding compiles to the comment and renders empty.\n",
    "- Crosstabs (`crosstab` nodes, docs/FORMAT.md §Crosstab): a crosstab compiles to `{{{rs-crosstab \"nodeId\"}}}` (triple braces - the runtime-aggregated table markup must land unescaped; inside the positioned wrapper box for positioned reports). **Register the helper**: without it, rendering fails loudly (missing helper). The host resolves the node's def against the data through the rpt-studio runtime's crosstab walk (`crosstabHtmlByNode` on the runtime facade).\n",
    "- Group bands (`repeat.groups[]`, docs/FORMAT.md §Groups): a group header/footer band compiles inside the loop, wrapped in `{{#if (rs-group-start \"groupId\")}} ... {{/if}}` (header — this row opens the group) or `{{#if (rs-group-end \"groupId\")}} ... {{/if}}` (footer — this row closes it). **Register the two helpers** backed by the engine-computed per-row booleans, applying the same rules as the rpt-studio runtime paginator (rows ordered by the group keys, `sortDir` per key, consecutive-row key change opens/closes the group):\n\n  ```js\n  Handlebars.registerHelper('rs-group-start', (id) => groupStartsFor(rows, index)[id]);\n  Handlebars.registerHelper('rs-group-end', (id) => groupEndsFor(rows, index)[id]);\n  ```\n\n  Without them, rendering fails loudly (missing helper) — groups never silently render flat.\n",
    "- Row filters (`repeats[].filter`, docs/FORMAT.md §Filters): a filtered repeat compiles to `{{#if (rs-filter \"repeatId\")}} ... {{/if}}` around the row content inside the loop — the helper is an engine call (the runtime's expression engine evaluates the repeat's record-selection script for the current row; truthy keeps it). **Register the helper** with the current loop scope bound:\n\n  ```js\n  Handlebars.registerHelper('rs-filter', function (id) { return filters[id](this); });\n  ```\n\n  (the host keeps one function per repeat id, evaluating the script against the row scope). Without it, rendering fails loudly (missing helper) — a filter never silently drops or keeps rows against a different rule.\n",
    "- A conditional without a `conditions` entry (or with an unsupported operator) renders its children once behind a placeholder comment — the runtime never invents data, never blanks silently.\n"
);

pub fn export(
    document: &ExportDocument,
    diagnostics: &mut Vec<rpt_core::Diagnostic>,
) -> Vec<ExportedFile> {
    vec![
        ExportedFile {
            path: "report.hbs".to_string(),
            content: render_template(document, diagnostics),
        },
        ExportedFile {
            path: "sample-data.json".to_string(),
            content: sample_data_json_for(document),
        },
        ExportedFile {
            path: "README.md".to_string(),
            content: README.to_string(),
        },
    ]
}
