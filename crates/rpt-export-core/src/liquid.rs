//! Liquid exporter (docs/CMS print templates; Shopify Liquid, Fluid on .NET).

use crate::css::{escape_html, page_setup_css, style_attr};
use crate::document::ExportDocument;
use crate::positioned;
use crate::resolve::{
    known_condition, node_format, node_id, node_style_hints, node_visibility, root_children,
    ResolvedNode,
};
use crate::sample_data::sample_data_json_for;
use crate::ExportedFile;
use rpt_core::ConditionOperator;

// Positioned export hooks: absolute mm frames; rows loop via {% for %} and
// stack in flow inside the repeat anchor.
fn positioned_syntax() -> positioned::Syntax {
    positioned::Syntax {
        open_repeat: |_enclosing, collection, alias, div| {
            vec![
                format!("{{% for {alias} in {collection} %}}"),
                div.to_string(),
            ]
        },
        close_repeat: || "{% endfor %}".to_string(),
        open_condition: |condition, _alias, div| {
            known_condition(Some(condition)).map(|(path, op, value)| {
                let (open, close) = liquid_if(op, path, value);
                (vec![open, div.to_string()], close)
            })
        },
        // Visibility guard (docs/FORMAT.md §Visibility): the host injects the
        // engine-computed `visibilities` map keyed by node id — the node
        // renders where its guard is falsy.
        open_visibility: |node_id, _expr| {
            (
                vec![format!("{{% unless visibilities[\"{node_id}\"] %}}")],
                "{% endunless %}".to_string(),
            )
        },
        // Group bands (docs/FORMAT.md §Groups): the host injects the
        // engine-computed `groupStarts`/`groupEnds` maps keyed by group id —
        // the band prints where this row opens/closes the group (see the
        // README note); the key expression never appears in the template.
        open_group_band: |group_id, kind| {
            let map = match kind {
                positioned::GroupBandKind::Header => "groupStarts",
                positioned::GroupBandKind::Footer => "groupEnds",
            };
            (
                vec![format!("{{% if {map}[\"{group_id}\"] %}}")],
                "{% endif %}".to_string(),
            )
        },
        // Row filter (docs/FORMAT.md §Filters): the row renders where the
        // engine-computed `filters` map (keyed by repeat id) is truthy — the
        // host evaluates the repeat's record-selection script per row (see the
        // README note); the source formula never appears in the template.
        open_filter: |node_id| {
            (
                vec![format!("{{% if filters[\"{node_id}\"] %}}")],
                "{% endif %}".to_string(),
            )
        },
        field: |path, _alias| Some(format!("{{{{{path}}}}}")),
        // Engine call (docs/FORMAT.md §Expressions): the host injects the
        // engine-computed `expressions` map keyed by node id (D014 / WP5).
        expr: |node_id| format!("{{{{ expressions[\"{node_id}\"] }}}}"),
        // Engine call (docs/FORMAT.md §Totals): the host injects the
        // engine-computed `totals` map keyed by total id.
        total: |total_id| format!("{{{{ totals.{total_id} }}}}"),
        // Engine call (docs/FORMAT.md §Formatting): the host injects the
        // engine-formatted `formats` map keyed by node id.
        format_field: |node_id| format!("{{{{ formats[\"{node_id}\"] }}}}"),
        text: |text| escape_html(text),
        // D014 / WP10 (docs/FORMAT.md §Checkbox): the `checked` slot is the
        // native `{% if %}` truthiness conditional over the value binding
        // (expr → the engine-computed `expressions` map, D014 / WP5).
        checkbox: |node_id, path, expr, _alias| match (expr, path) {
            (Some(_), _) => format!(" {{% if expressions[\"{node_id}\"] %}} checked{{% endif %}}"),
            (None, Some(path)) => format!(" {{% if {path} %}} checked{{% endif %}}"),
            _ => String::new(),
        },
        // Engine call (docs/FORMAT.md §Barcode): the host injects the
        // runtime-encoded `barcodes` map keyed by node id — Liquid outputs
        // interpolation markup unescaped, so the SVG lands verbatim.
        barcode: |node_id| format!("{{{{ barcodes[\"{node_id}\"] }}}}"),
        // Engine call (docs/FORMAT.md §Crosstab): the host injects the
        // runtime-aggregated `crosstabs` map keyed by node id — Liquid outputs
        // interpolation markup unescaped, so the table lands verbatim.
        crosstab: |node_id| format!("{{{{ crosstabs[\"{node_id}\"] }}}}"),
        // Engine call (docs/FORMAT.md §Chart): the host injects the
        // runtime-aggregated `charts` map keyed by node id — Liquid outputs
        // the SVG markup verbatim (the pipe-less expression prints raw).
        chart: |node_id| format!("{{{{ charts[\"{node_id}\"] }}}}"),
    }
}
use serde_json::Value;

fn render_node(
    node: &ResolvedNode,
    depth: usize,
    out: &mut Vec<String>,
    totals: &std::collections::HashMap<String, String>,
    assets: &std::collections::HashMap<String, String>,
) {
    // Visibility guard (D014 / WP7, docs/FORMAT.md §Visibility): the node
    // renders where the guard script is falsy — the engine-computed
    // `visibilities` map, never the source formula. An unresolved guard
    // (`expr: null`) hides the node behind the honest comment.
    if let Some(visibility) = node_visibility(node) {
        let pad = "  ".repeat(depth);
        let id = escape_html(node_id(node));
        match &visibility.expr {
            Some(_expr) => {
                out.push(format!("{pad}{{% unless visibilities[\"{id}\"] %}}"));
                render_node_unguarded(node, depth, out, totals, assets);
                out.push(format!("{pad}{{% endunless %}}"));
                return;
            }
            None => {
                out.push(format!(
                    "{pad}<!-- rpt-studio: visibility \"{id}\" could not be lowered to Rhai; the object stays hidden -->"
                ));
                return;
            }
        }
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
    let style = style_attr(node_style_hints(node));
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
                // Rich runs (D014 / WP9, docs/FORMAT.md §Runs): the shared
                // generator — spans carry the run's own declarations.
                Some(runs) => crate::css::runs_to_html(runs),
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
            // a placement without data emits the honest comment + empty box.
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
            let mut emit = LiquidCellEmit { totals, assets };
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
                out.push(format!("{pad}{{{{ totals.{total_id} }}}}"));
                return;
            }
            if expr.is_some() {
                // Script binding → engine call (D014 / WP5), never the source
                // formula string.
                out.push(format!("{pad}{{{{ expressions[\"{id}\"] }}}}"));
                return;
            }
            match path {
                Some(path) => {
                    if node_format(node).is_some() {
                        // WP6 (docs/FORMAT.md §Formatting): the declared format
                        // becomes the engine call — the host formats the value
                        // by node id, the template never re-implements the pattern.
                        out.push(format!(r#"{pad}{{{{ formats["{id}"] }}}}"#));
                    } else {
                        out.push(format!("{pad}{{{{{path}}}}}"));
                    }
                }
                None => out.push(format!(
                    "{pad}<!-- rpt-studio: field \"{id}\" is not bound to a data field -->"
                )),
            }
        }
        ResolvedNode::Checkbox { path, expr, .. } => {
            // D014 / WP10 (docs/FORMAT.md §Checkbox): native markup — the
            // `checked` attribute is the target's truthiness conditional over
            // the value binding, never a rendered "true"/"false" string.
            let slot = match (expr, path) {
                (Some(_), _) => {
                    format!(" {{% if expressions[\"{id}\"] %}} checked{{% endif %}}")
                }
                (None, Some(path)) => format!(" {{% if {path} %}} checked{{% endif %}}"),
                _ => {
                    out.push(format!(
                        "{pad}<!-- rpt-studio: checkbox \"{id}\" is not bound to a data field -->"
                    ));
                    String::new()
                }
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
            // template never encodes. Unbound emits the honest comment.
            if path.is_none() && expr.is_none() {
                out.push(format!(
                    "{pad}<!-- rpt-studio: barcode \"{id}\" is not bound to a data field -->"
                ));
            } else {
                out.push(format!("{pad}{{{{ barcodes[\"{id}\"] }}}}"));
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
        ResolvedNode::Repeat {
            collection_path,
            alias,
            filter,
            children,
            ..
        } => {
            if !collection_path.is_empty() {
                let alias = if alias.is_empty() { "item" } else { alias };
                out.push(format!("{pad}{{% for {alias} in {collection_path} %}}"));
                // Row filter (D014 / WP11, docs/FORMAT.md §Filters): the
                // engine-computed `filters` map by repeat id guards the row
                // content; never the source formula.
                if filter.is_some() {
                    out.push(format!("{pad}  {{% if filters[\"{id}\"] %}}"));
                }
                out.push(format!(
                    "{pad}  <div class=\"rs-repeat\" data-node-id=\"{id}\"{style}>"
                ));
                for child in children {
                    render_node(child, depth + 2, out, totals, assets);
                }
                out.push(format!("{pad}  </div>"));
                if filter.is_some() {
                    out.push(format!("{pad}  {{% endif %}}"));
                }
                out.push(format!("{pad}{{% endfor %}}"));
            } else {
                out.push(format!(
                    "{pad}<!-- rpt-studio: repeat \"{id}\" has no collectionPath; rendering children once -->"
                ));
                out.push(format!(
                    "{pad}<div class=\"rs-repeat\" data-node-id=\"{id}\"{style}>"
                ));
                for child in children {
                    render_node(child, depth + 1, out, totals, assets);
                }
                out.push(format!("{pad}</div>"));
            }
        }
        ResolvedNode::Conditional {
            condition,
            children,
            ..
        } => match known_condition(condition.as_ref()) {
            Some((path, op, value)) => {
                let (open, close) = liquid_if(op, path, value);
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
                out.push(format!(
                    "{pad}<!-- rpt-studio: condition \"{id}\" {} rendering children once -->",
                    unbound_condition_reason(condition.as_ref())
                ));
                out.push(format!(
                    "{pad}<div class=\"rs-conditional\" data-node-id=\"{id}\"{style}>"
                ));
                for child in children {
                    render_node(child, depth + 1, out, totals, assets);
                }
                out.push(format!("{pad}</div>"));
            }
        },
    }
}

// Liquid supports truthiness plus == / != natively; no helper registration needed.
fn liquid_if(op: &ConditionOperator, path: &str, value: Option<&Value>) -> (String, String) {
    match (op, value) {
        (ConditionOperator::Falsy, _) => (
            format!("{{% unless {path} %}}"),
            "{% endunless %}".to_string(),
        ),
        (ConditionOperator::Equals, Some(value)) => (
            format!("{{% if {path} == {} %}}", liquid_literal(value)),
            "{% endif %}".to_string(),
        ),
        (ConditionOperator::NotEquals, Some(value)) => (
            format!("{{% if {path} != {} %}}", liquid_literal(value)),
            "{% endif %}".to_string(),
        ),
        _ => (format!("{{% if {path} %}}"), "{% endif %}".to_string()),
    }
}

// Liquid string literals have no backslash escapes: pick a quote the value does not
// contain (double quotes preferred, single quotes as fallback).
fn liquid_literal(value: &Value) -> String {
    match value {
        Value::String(s) => {
            let quote = if s.contains('"') && !s.contains('\'') {
                "'"
            } else {
                "\""
            };
            format!("{quote}{s}{quote}")
        }
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => "nil".to_string(),
    }
}

fn unbound_condition_reason(condition: Option<&rpt_core::Condition>) -> String {
    match condition {
        None => "is unbound (no conditions entry);".to_string(),
        Some(c) => format!(
            "uses operator {:?} which is not supported here;",
            c.operator.as_str()
        ),
    }
}

fn render_template(document: &ExportDocument) -> String {
    let positioned_layout = document.layout == rpt_core::Layout::Positioned;
    let assets = &document.assets;
    let body = if positioned_layout {
        positioned::render_positioned(document, &positioned_syntax())
    } else {
        let mut lines: Vec<String> = Vec::new();
        let totals = &document.totals_by_node;
        for child in root_children(&document.root) {
            render_node(&child, 1, &mut lines, totals, assets);
        }
        lines.join("\n")
    };
    let css = if positioned_layout {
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

/// The cell emitter of Liquid tables (D014 / WP9, docs/FORMAT.md §Tables):
/// cell leaves speak the template syntax (engine calls for totals,
/// expressions and formats), containers render through the same `render_node`.
struct LiquidCellEmit<'a> {
    totals: &'a std::collections::HashMap<String, String>,
    assets: &'a std::collections::HashMap<String, String>,
}

impl crate::tables::CellEmit for LiquidCellEmit<'_> {
    fn cell_guard(&mut self, node: &ResolvedNode) -> (String, String) {
        (
            format!(
                "{{% unless visibilities[\"{}\"] %}}",
                escape_html(node_id(node))
            ),
            "{% endunless %}".to_string(),
        )
    }

    fn cell_child(&mut self, node: &ResolvedNode, out: &mut Vec<String>) {
        match node {
            ResolvedNode::Text { text, runs, .. } => out.push(match runs {
                Some(runs) => crate::css::runs_to_html(runs),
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
                    (Some(_), _) => {
                        format!(" {{% if expressions[\"{id}\"] %}} checked{{% endif %}}")
                    }
                    (None, Some(path)) => format!(" {{% if {path} %}} checked{{% endif %}}"),
                    _ => {
                        out.push(format!(
                            "<!-- rpt-studio: checkbox \"{id}\" is not bound to a data field -->"
                        ));
                        String::new()
                    }
                };
                out.push(crate::checkbox::checkbox_html(node_id(node), "", &slot));
            }
            ResolvedNode::Barcode { path, expr, .. } => {
                // D014 / WP10 (docs/FORMAT.md §Barcode): the engine call in
                // cells too — the host resolves value + symbology to the SVG.
                let id = escape_html(node_id(node));
                if path.is_none() && expr.is_none() {
                    out.push(format!(
                        "<!-- rpt-studio: barcode \"{id}\" is not bound to a data field -->"
                    ));
                } else {
                    out.push(format!("{{{{ barcodes[\"{id}\"] }}}}"));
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
            ResolvedNode::Field { path, expr, .. } => {
                if let Some(total_id) = self.totals.get(node_id(node)) {
                    out.push(format!("{{{{ totals.{total_id} }}}}"));
                } else if expr.is_some() {
                    out.push(format!(
                        "{{{{ expressions[\"{}\"] }}}}",
                        escape_html(node_id(node))
                    ));
                } else if node_format(node).is_some() && path.is_some() {
                    out.push(format!(
                        r#"{{{{ formats["{}"] }}}}"#,
                        escape_html(node_id(node))
                    ));
                } else {
                    match path {
                        Some(path) => out.push(format!("{{{{{path}}}}}")),
                        None => out.push(format!(
                            "<!-- rpt-studio: field \"{}\" is not bound to a data field -->",
                            escape_html(node_id(node))
                        )),
                    }
                }
            }
            other => render_node(other, 0, out, self.totals, self.assets),
        }
    }
}

const README: &str = concat!(
    "# Liquid export\n",
    "\n",
    "Generated from `report.rpts` (Project IR v2; v0/v1 migrate in memory). Targets Shopify Liquid-compatible runtimes (Fluid on .NET, liquidjs on Node).\n",
    "\n",
    "## Files\n",
    "\n",
    "- `report.liquid` — complete HTML document template (Liquid syntax + `@page` CSS)\n",
    "- `sample-data.json` — deterministic sample data derived from the IR fields; render with it to check the layout\n",
    "- `README.md` — this file\n",
    "\n",
    "## Rendering\n",
    "\n",
    "Any Liquid runtime works, e.g. liquidjs on Node:\n",
    "\n",
    "```sh\n",
    "npm install liquidjs\n",
    "node -e \"const fs=require('fs'),{Liquid}=require('liquidjs');new Liquid().parseAndRender(fs.readFileSync('report.liquid','utf8'),require('./sample-data.json')).then(h=>fs.writeFileSync('report.html',h));\"\n",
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
    "| field (bound) | `{{field.path}}` |\n",
    "| field (unbound) | HTML comment placeholder |\n",
    "| repeat | `{% for alias in collection %} … {% endfor %}` (alias fallback `item`) |\n",
    "| conditional | `{% if path %}` / `{% unless path %}` / `{% if path == \"value\" %}` / `{% if path != \"value\" %}` |\n",
    "| pageSetup | `@page` CSS: size, margins, running header/footer margin boxes, page counter |\n",
    "| styleHints | inline `style` attribute (lengths in mm, font sizes in pt) |\n",
    "| text (runs) | inline rich runs — `<span style=\"…\">` per styled run, `<br>` per `\"\\n\"` break (WP9, docs/FORMAT.md §Runs) |\n",
    "| image | `<img class=\"rs-image\" data-node-id=\"…\">` — the resolved asset embeds inline as a data URI; a placement without data emits the honest comment + empty box (WP9, docs/FORMAT.md §Images) |\n",
    "| table | `<table class=\"rs-table\">` with a `colgroup` (mm column widths) and authored spans/styles; cell children speak the template syntax (WP9, docs/FORMAT.md §Tables) |\n",
    "\n",
    "## Notes\n",
    "\n",
    "- Text nodes are escaped verbatim: template expressions typed into a Text block are **not** evaluated — use Field blocks for data.\n",
    "- Fields inside a repeat reference the loop alias (`{{item.sku}}`); the alias comes from the IR repeat definition (fallback: `item`).\n",
    "- Conditions use native Liquid semantics (truthiness, `==`, `!=`) — no helper registration is required.\n",
    "- Liquid output is **not** auto-escaped: add `| escape` to field expressions if your source data may contain HTML.\n",
    "- `sample-data.json` includes `reportName` (IR `meta.name`) so the running header `{{reportName}}` resolves.\n",
    "- **Totals** (`totals[]`, docs/FORMAT.md): a total display node compiles to `{{ totals.id }}` — an engine call, never an in-template re-implementation. Inject the engine-computed `totals` map (keyed by total id, same engine as the rpt-studio runtime) into the render context; without it the template fails loudly on the missing variable — totals never silently blank.\n",
    "- **Expressions** (`bindings[].expr`, docs/FORMAT.md §Expressions): a script binding compiles to `{{ expressions[\"nodeId\"] }}` — an engine call, never the source formula. Inject the engine-computed `expressions` map (keyed by node id, the runtime's expression engine) into the render context; exported templates never carry a shortened formula.\n",
    "- **Formatted fields** (`fields[].format`, docs/FORMAT.md §Formatting): a bound field with a declared display format compiles to `{{ formats[\"nodeId\"] }}` — an engine call, never an in-template re-implementation. Inject the engine-formatted `formats` map (keyed by node id, the runtime's formatter applies the same closed token grammar) into the render context.\n",
    "- **Visibility guards** (`visibilities[]`, docs/FORMAT.md §Visibility): a guarded node compiles to `{% unless visibilities[\"nodeId\"] %} ... {% endunless %}` — the engine-computed `visibilities` map keyed by node id (the runtime's expression engine evaluates the guard script; truthy hides the node, so the template renders where it is falsy). Inject the map into the render context; a guard the import could not lower compiles to the honest comment and the node stays hidden.\n",
    "- **Barcodes** (`barcode` nodes, docs/FORMAT.md §Barcode): a bound barcode compiles to `{{ barcodes[\"nodeId\"] }}` (inside the positioned wrapper box for positioned reports) — an engine call, never an in-template encoder. Inject the `barcodes` map with the SVG markup the rpt-studio runtime's barcode encoder produces for the node's bound value and symbology (`barcodeSvg` on the runtime facade); Liquid outputs it unescaped, the SVG lands verbatim. A barcode without a binding compiles to the honest comment and renders empty.\n",
    "- **Crosstabs** (`crosstab` nodes, docs/FORMAT.md §Crosstab): a crosstab compiles to `{{ crosstabs[\"nodeId\"] }}` (inside the positioned wrapper box for positioned reports) — an engine call, never an in-template aggregation. Inject the `crosstabs` map with the table markup the rpt-studio runtime's crosstab walk produces for the node's def against the data (`crosstabHtmlByNode` on the runtime facade); Liquid outputs it unescaped, the table lands verbatim.\n",
    "- **Group bands** (`repeat.groups[]`, docs/FORMAT.md §Groups): a group header/footer band compiles inside the loop, wrapped in `{% if groupStarts[\"groupId\"] %} ... {% endif %}` (header — this row opens the group) or `{% if groupEnds[\"groupId\"] %} ... {% endif %}` (footer — this row closes it). Inject the `groupStarts`/`groupEnds` maps per row with the engine-computed booleans, applying the same rules as the rpt-studio runtime paginator (rows ordered by the group keys, `sortDir` per key, consecutive-row key change opens/closes the group). Without them the groups never render — inject the maps, never the key expression.\n",
    "- **Row filters** (`repeats[].filter`, docs/FORMAT.md §Filters): a filtered repeat compiles to `{% if filters[\"repeatId\"] %} ... {% endif %}` around the row content inside the loop — the engine-computed `filters` map keyed by repeat id (the runtime's expression engine evaluates the repeat's record-selection script for the current row; truthy keeps it). Inject the map per row; never the source formula.\n",
    "- A conditional without a `conditions` entry (or with an unsupported operator) renders its children once behind a placeholder comment — the runtime never invents data, never blanks silently.\n"
);

pub fn export(document: &ExportDocument) -> Vec<ExportedFile> {
    vec![
        ExportedFile {
            path: "report.liquid".to_string(),
            content: render_template(document),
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
