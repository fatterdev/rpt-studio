//! The live semantic view (rpts-v2 §13): the AI-facing projection of a v2
//! document.
//!
//! The view is **never stored**: the MCP server computes it on demand from the
//! canonical document and serves it at `reports://{id}/semantic-view`. It is a
//! projection, never a second source of truth: the definition resource carries
//! the full document, the view carries the outline the agent reasons about.
//!
//! Contract highlights:
//! - the outline starts at the document's top-level nodes (the document root
//!   section is the container; a non-section root is the single entry);
//! - `depth` limits the outline recursion (`0` = entries without children);
//!   group bands are always depth-limited summaries;
//! - `hideWhen` is `"none" | "hidden" | "guard"` and never leaks the guard
//!   script (the definition resource has it);
//! - an image source is `"path"` (+ the relative path) or `"embedded"` — the
//!   view never carries base64 bytes;
//! - `dataSources[].model` is a depth-limited shape summary (the full model
//!   stays in the definition resource);
//! - the ledger counters come from `losses[]`/`decisions[]`.

use serde_json::{Map, Value, json};

use crate::v2::{DataModel, ModelNode, Node, ProjectIr};
use crate::{Expr, NodeKind, PageSize};
/// The semantic view of `ir` (rpts-v2 §13). `report_id` and `form` come from
/// the reportset resolver; `depth` is the outline recursion limit.
pub fn semantic_view(ir: &ProjectIr, report_id: &str, form: &str, depth: u32) -> Value {
    json!({
        "id": report_id,
        "form": form,
        "schemaVersion": ir.schema_version,
        "layout": ir.layout,
        "meta": meta_value(ir),
        "page": page_value(ir),
        "outline": outline_value(ir, depth),
        "totals": totals_value(ir),
        "dataSources": data_sources_value(ir, depth),
        "ledger": ledger_value(ir),
    })
}

fn meta_value(ir: &ProjectIr) -> Value {
    let mut meta = Map::new();
    meta.insert("name".to_string(), json!(ir.meta.name));
    if let Some(description) = &ir.meta.description {
        meta.insert("description".to_string(), json!(description));
    }
    if let Some(version) = &ir.meta.version {
        meta.insert("version".to_string(), json!(version));
    }
    if let Some(author) = &ir.meta.author {
        meta.insert("author".to_string(), json!(author));
    }
    if let Some(importer) = &ir.meta.importer {
        meta.insert("importer".to_string(), json!(importer));
    }
    Value::Object(meta)
}

fn page_value(ir: &ProjectIr) -> Value {
    let page = &ir.page_setup;
    let size = match &page.size {
        PageSize::Preset(preset) => serde_json::to_value(preset).unwrap_or(Value::Null),
        PageSize::Custom(custom) => json!({
            "width": custom.width.as_f64(),
            "height": custom.height.as_f64(),
        }),
    };
    let margins = json!({
        "top": page.margins.top.as_f64(),
        "right": page.margins.right.as_f64(),
        "bottom": page.margins.bottom.as_f64(),
        "left": page.margins.left.as_f64(),
    });
    let mut value = Map::new();
    value.insert("size".to_string(), size);
    value.insert("margins".to_string(), margins);
    value.insert("columns".to_string(), json!(page.columns.unwrap_or(1)));
    if let Some(grid) = &page.grid {
        value.insert("grid".to_string(), json!({ "columns": grid.columns }));
    }
    Value::Object(value)
}

fn outline_value(ir: &ProjectIr, depth: u32) -> Value {
    // The document root section is the container of the report: the outline
    // lists its top-level nodes. A non-section root (invalid for containers,
    // legal for a leaf root) is the single entry.
    let entries: Vec<Value> = match (ir.document.kind, &ir.document.children) {
        (NodeKind::Section, Some(children)) => children
            .iter()
            .map(|node| node_summary(node, depth))
            .collect(),
        _ => vec![node_summary(&ir.document, depth)],
    };
    Value::Array(entries)
}

/// One outline entry. `depth` is the number of child levels below this entry.
fn node_summary(node: &Node, depth: u32) -> Value {
    let mut map = Map::new();
    map.insert("id".to_string(), json!(node.id.as_str()));
    map.insert(
        "kind".to_string(),
        serde_json::to_value(node.kind).unwrap_or(Value::Null),
    );
    if let Some(label) = &node.label {
        map.insert("label".to_string(), json!(label));
    }
    if let Some(role) = &node.role {
        map.insert("role".to_string(), json!(role.as_str()));
    }
    if let Some(frame) = &node.frame {
        map.insert(
            "frame".to_string(),
            json!({
                "x": frame.x.as_f64(),
                "y": frame.y.as_f64(),
                "width": frame.width.as_f64(),
                "height": frame.height.as_f64(),
            }),
        );
    }
    if let Some(grid_ref) = &node.grid_ref {
        map.insert(
            "gridRef".to_string(),
            json!({ "col": grid_ref.col, "span": grid_ref.span }),
        );
    }
    if let Some(data) = &node.data {
        let mut value = Map::new();
        if let Some(field_path) = &data.field_path {
            value.insert("fieldPath".to_string(), json!(field_path));
        } else if let Some(expr) = &data.expr {
            value.insert("expr".to_string(), expr_value(expr));
        }
        map.insert("data".to_string(), Value::Object(value));
    }
    if let Some(total_id) = &node.total_id {
        map.insert("totalId".to_string(), json!(total_id));
    }
    map.insert("hideWhen".to_string(), json!(hide_when_summary(node)));
    if let Some(repeat) = &node.repeat {
        let groups: Vec<Value> = repeat
            .groups
            .iter()
            .map(|group| {
                let mut value = Map::new();
                value.insert("id".to_string(), json!(group.id));
                value.insert("keyPath".to_string(), json!(group.key_path));
                value.insert("sortDir".to_string(), json!(group.sort_dir.as_str()));
                value.insert("repeatHeader".to_string(), json!(group.repeat_header));
                // Bands are depth-limited summaries: ids/roles/frames, never a
                // full recursion explosion.
                if let Some(header) = &group.header {
                    value.insert("header".to_string(), node_summary(header, 0));
                }
                if let Some(footer) = &group.footer {
                    value.insert("footer".to_string(), node_summary(footer, 0));
                }
                Value::Object(value)
            })
            .collect();
        let mut value = Map::new();
        value.insert("collectionPath".to_string(), json!(repeat.collection_path));
        value.insert("alias".to_string(), json!(repeat.alias));
        value.insert("groups".to_string(), Value::Array(groups));
        if let Some(filter) = &repeat.filter {
            value.insert("filter".to_string(), expr_value(filter));
        }
        map.insert("repeat".to_string(), Value::Object(value));
    }
    if let Some(condition) = &node.condition {
        let mut value = Map::new();
        value.insert("fieldPath".to_string(), json!(condition.field_path));
        value.insert("operator".to_string(), json!(condition.operator.as_str()));
        if let Some(condition_value) = &condition.value {
            value.insert("value".to_string(), condition_value.clone());
        }
        map.insert("condition".to_string(), Value::Object(value));
    }
    if let Some(image) = &node.image {
        let source = image.source.as_deref().unwrap_or("");
        let embedded = source.starts_with("data:");
        let mut value = Map::new();
        value.insert(
            "source".to_string(),
            json!(if image.path.is_some() {
                "data"
            } else if embedded {
                "embedded"
            } else {
                "path"
            }),
        );
        if let Some(path) = &image.path {
            value.insert("dataPath".to_string(), json!(path));
        } else if !embedded {
            value.insert("path".to_string(), json!(source));
        }
        value.insert("fit".to_string(), json!(image.fit().as_str()));
        map.insert("image".to_string(), Value::Object(value));
    }
    if let Some(table) = &node.table {
        let rows: Vec<Value> = table
            .rows
            .iter()
            .map(|row| {
                let cells: Vec<Value> = row
                    .cells
                    .iter()
                    .map(|cell| {
                        let mut value = Map::new();
                        value.insert("colSpan".to_string(), json!(cell.col_span.unwrap_or(1)));
                        value.insert("rowSpan".to_string(), json!(cell.row_span.unwrap_or(1)));
                        if depth > 0 {
                            let children: Vec<Value> = cell
                                .children
                                .iter()
                                .map(|child| node_summary(child, depth - 1))
                                .collect();
                            value.insert("children".to_string(), Value::Array(children));
                        } else if !cell.children.is_empty() {
                            value.insert("childrenTruncated".to_string(), json!(true));
                        }
                        Value::Object(value)
                    })
                    .collect();
                json!({ "cells": cells })
            })
            .collect();
        map.insert(
            "table".to_string(),
            json!({
                "columns": table.columns.iter().map(|column| column.as_f64()).collect::<Vec<_>>(),
                "rows": rows,
            }),
        );
    }
    let has_children = node
        .children
        .as_ref()
        .is_some_and(|children| !children.is_empty());
    let has_cell_children = node.table.as_ref().is_some_and(|table| {
        table
            .rows
            .iter()
            .any(|row| row.cells.iter().any(|cell| !cell.children.is_empty()))
    });
    if depth > 0 {
        if let Some(children) = &node.children {
            let children: Vec<Value> = children
                .iter()
                .map(|child| node_summary(child, depth - 1))
                .collect();
            map.insert("children".to_string(), Value::Array(children));
        }
    } else if has_children || has_cell_children {
        map.insert("childrenTruncated".to_string(), json!(true));
    }
    Value::Object(map)
}

fn hide_when_summary(node: &Node) -> &'static str {
    match &node.hide_when {
        None => "none",
        Some(None) => "hidden",
        Some(Some(_)) => "guard",
    }
}

fn expr_value(expr: &Expr) -> Value {
    json!({ "lang": expr.lang, "source": expr.source })
}

fn totals_value(ir: &ProjectIr) -> Value {
    Value::Array(
        ir.totals
            .iter()
            .map(|total| {
                let mut value = Map::new();
                value.insert("id".to_string(), json!(total.id));
                value.insert("kind".to_string(), json!(total.kind.as_str()));
                value.insert("fieldPath".to_string(), json!(total.field_path));
                value.insert("scope".to_string(), json!(total.scope.as_str()));
                if let Some(reset_on) = &total.reset_on {
                    value.insert("resetOn".to_string(), json!(reset_on));
                }
                Value::Object(value)
            })
            .collect(),
    )
}

fn data_sources_value(ir: &ProjectIr, depth: u32) -> Value {
    Value::Array(
        ir.data_sources
            .iter()
            .map(|source| {
                let mut value = Map::new();
                value.insert("id".to_string(), json!(source.id));
                value.insert("kind".to_string(), json!(source.kind));
                if let Some(description) = &source.description {
                    value.insert("description".to_string(), json!(description));
                }
                if let Some(query) = &source.query {
                    value.insert("query".to_string(), json!(query));
                }
                // The neutral model (D019, §9.1): the declared shape, bounded
                // by the view depth like the outline. It carries no values and
                // no connection state.
                if let Some(model) = &source.model {
                    value.insert("model".to_string(), model_value(model, depth));
                }
                if let Some(model_ref) = &source.model_ref {
                    value.insert("modelRef".to_string(), json!(model_ref));
                }
                Value::Object(value)
            })
            .collect(),
    )
}

/// The `dataSources[].model` summary of the view: `version` plus the root
/// node, depth-limited like the outline (`childrenTruncated`/`itemTruncated`
/// when the cut hides a level). The full model stays in the definition.
fn model_value(model: &DataModel, depth: u32) -> Value {
    json!({
        "version": model.version,
        "root": model_node_value(&model.root, depth),
    })
}

fn model_node_value(node: &ModelNode, depth: u32) -> Value {
    let mut value = Map::new();
    value.insert("name".to_string(), json!(node.name));
    value.insert("kind".to_string(), json!(node.kind.as_str()));
    if let Some(label) = &node.label {
        value.insert("label".to_string(), json!(label));
    }
    if let Some(description) = &node.description {
        value.insert("description".to_string(), json!(description));
    }
    if let Some(nullable) = node.nullable {
        value.insert("nullable".to_string(), json!(nullable));
    }
    if let Some(source_path) = &node.source_path {
        value.insert("sourcePath".to_string(), json!(source_path));
    }
    if let Some(children) = &node.children {
        if depth > 0 {
            value.insert(
                "children".to_string(),
                Value::Array(
                    children
                        .iter()
                        .map(|child| model_node_value(child, depth - 1))
                        .collect(),
                ),
            );
        } else {
            value.insert("childrenTruncated".to_string(), json!(true));
        }
    }
    if let Some(item) = &node.item {
        if depth > 0 {
            value.insert("item".to_string(), model_node_value(item, depth - 1));
        } else {
            value.insert("itemTruncated".to_string(), json!(true));
        }
    }
    Value::Object(value)
}

fn ledger_value(ir: &ProjectIr) -> Value {
    let open = ir
        .losses
        .iter()
        .filter(|loss| loss.status == crate::LossStatus::Open)
        .count();
    let out_of_scope = ir
        .losses
        .iter()
        .filter(|loss| loss.status == crate::LossStatus::OutOfScope)
        .count();
    json!({
        "losses": ir.losses.len(),
        "open": open,
        "outOfScope": out_of_scope,
        "decisions": ir.decisions.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v2::from_json_value;

    const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

    fn fixture() -> ProjectIr {
        let open_id = crate::loss_occurrence_id("loss.chart", "report/chart");
        let scoped_id = crate::loss_occurrence_id("loss.font", "report/font");
        let value = format!(
            r#"{{
            "schemaVersion": "2",
            "layout": "positioned",
            "meta": {{
                "name": "Orders",
                "description": "Sales orders",
                "version": "1.0.0",
                "author": "MCP agent",
                "importer": "crystal"
            }},
            "pageSetup": {{
                "size": "A4",
                "margins": {{ "top": 20, "right": 20, "bottom": 20, "left": 20 }},
                "grid": {{ "columns": 12 }}
            }},
            "dataSources": [
                {{ "id": "crm", "kind": "sql", "query": "SELECT 1", "description": "CRM" }}
            ],
            "fields": [
                {{ "path": "order.customer", "type": "string", "label": "Customer" }}
            ],
            "document": {{
                "id": "root",
                "kind": "section",
                "frame": {{ "x": 0, "y": 0, "width": 170, "height": 257 }},
                "children": [
                    {{
                        "id": "header",
                        "kind": "section",
                        "label": "Page header",
                        "role": "pageHeader",
                        "frame": {{ "x": 0, "y": 0, "width": 170, "height": 10 }},
                        "gridRef": {{ "col": 0, "span": 12 }},
                        "children": [
                            {{
                                "id": "invoice-title",
                                "kind": "text",
                                "label": "Title",
                                "text": "Invoice",
                                "frame": {{ "x": 0, "y": 0, "width": 170, "height": 10 }}
                            }}
                        ]
                    }},
                    {{
                        "id": "guarded",
                        "kind": "text",
                        "text": "x",
                        "hideWhen": {{ "lang": "rhai", "source": "field(\"a\") == 1" }},
                        "frame": {{ "x": 0, "y": 10, "width": 85, "height": 10 }},
                        "gridRef": {{ "col": 0, "span": 6 }}
                    }},
                    {{
                        "id": "unlowered",
                        "kind": "text",
                        "text": "y",
                        "hideWhen": null,
                        "frame": {{ "x": 85, "y": 10, "width": 85, "height": 10 }},
                        "gridRef": {{ "col": 6, "span": 6 }}
                    }},
                    {{
                        "id": "logo",
                        "kind": "image",
                        "label": "Company logo",
                        "image": {{ "source": "assets/logo.png", "fit": "cover" }},
                        "frame": {{ "x": 0, "y": 20, "width": 40, "height": 20 }}
                    }},
                    {{
                        "id": "seal",
                        "kind": "image",
                        "image": {{ "source": "data:image/png;base64,{PNG_BASE64}" }},
                        "frame": {{ "x": 40, "y": 20, "width": 40, "height": 20 }}
                    }},
                    {{
                        "id": "lines",
                        "kind": "repeat",
                        "frame": {{ "x": 0, "y": 40, "width": 170, "height": 100 }},
                        "repeat": {{
                            "collectionPath": "order.lines",
                            "alias": "line",
                            "groups": [
                                {{
                                    "id": "by-region",
                                    "keyPath": "line.region",
                                    "sortDir": "asc",
                                    "repeatHeader": true,
                                    "header": {{
                                        "id": "region-header",
                                        "kind": "section",
                                        "label": "Region",
                                        "frame": {{ "x": 0, "y": 0, "width": 170, "height": 8 }},
                                        "children": [
                                            {{
                                                "id": "region-name",
                                                "kind": "field",
                                                "data": {{ "fieldPath": "line.region" }},
                                                "frame": {{ "x": 0, "y": 0, "width": 170, "height": 8 }}
                                            }}
                                        ]
                                    }}
                                }}
                            ],
                            "filter": {{ "lang": "rhai", "source": "field(\"line.qty\") > 0" }}
                        }},
                        "children": [
                            {{
                                "id": "line-qty",
                                "kind": "field",
                                "label": "Quantity",
                                "data": {{ "fieldPath": "order.lines.qty" }},
                                "frame": {{ "x": 0, "y": 0, "width": 85, "height": 8 }},
                                "gridRef": {{ "col": 0, "span": 6 }}
                            }},
                            {{
                                "id": "line-gross",
                                "kind": "field",
                                "data": {{ "expr": {{ "lang": "rhai", "source": "1 + 1" }} }},
                                "frame": {{ "x": 85, "y": 0, "width": 85, "height": 8 }},
                                "gridRef": {{ "col": 6, "span": 6 }}
                            }}
                        ]
                    }},
                    {{
                        "id": "totals-grid",
                        "kind": "table",
                        "frame": {{ "x": 0, "y": 140, "width": 170, "height": 20 }},
                        "table": {{
                            "columns": [85, 85],
                            "rows": [
                                {{
                                    "cells": [
                                        {{
                                            "children": [
                                                {{
                                                    "id": "cell-label",
                                                    "kind": "text",
                                                    "text": "Total",
                                                    "frame": {{ "x": 0, "y": 0, "width": 40, "height": 5 }}
                                                }}
                                            ]
                                        }},
                                        {{
                                            "colSpan": 1,
                                            "children": [
                                                {{
                                                    "id": "cell-total",
                                                    "kind": "field",
                                                    "totalId": "total-qty",
                                                    "frame": {{ "x": 0, "y": 0, "width": 40, "height": 5 }}
                                                }}
                                            ]
                                        }}
                                    ]
                                }}
                            ]
                        }}
                    }}
                ]
            }},
            "totals": [
                {{ "id": "total-qty", "kind": "sum", "fieldPath": "line.qty", "scope": "report" }}
            ],
            "losses": [
                {{
                    "catalogId": "loss.chart",
                    "status": "open",
                    "sourceRef": "report/chart",
                    "occurrenceId": "{open_id}"
                }},
                {{
                    "catalogId": "loss.font",
                    "status": "outOfScope",
                    "sourceRef": "report/font",
                    "occurrenceId": "{scoped_id}"
                }}
            ],
            "decisions": [
                {{
                    "occurrenceId": "{open_id}",
                    "catalogId": "loss.chart",
                    "sourceRef": "report/chart",
                    "patch": {{ "kind": "chart" }}
                }}
            ]
        }}"#
        );
        let value: Value = serde_json::from_str(&value).expect("fixture is JSON");
        from_json_value(value).expect("fixture validates").ir
    }
    #[test]
    fn semantic_view_has_the_stable_shape() {
        let ir = fixture();
        let view = semantic_view(&ir, "orders", "container", 4);
        assert_eq!(view["id"], "orders");
        assert_eq!(view["form"], "container");
        assert_eq!(view["schemaVersion"], "2");
        assert_eq!(view["layout"], "positioned");
        assert_eq!(view["meta"]["name"], "Orders");
        assert_eq!(view["meta"]["description"], "Sales orders");
        assert_eq!(view["meta"]["version"], "1.0.0");
        assert_eq!(view["meta"]["author"], "MCP agent");
        assert_eq!(view["meta"]["importer"], "crystal");
        assert_eq!(view["page"]["size"], "A4");
        assert_eq!(view["page"]["margins"]["top"], 20.0);
        assert_eq!(view["page"]["columns"], 1);
        assert_eq!(view["page"]["grid"]["columns"], 12);

        let outline = view["outline"].as_array().expect("outline array");
        let header = outline
            .iter()
            .find(|entry| entry["id"] == "header")
            .expect("header entry");
        assert_eq!(header["kind"], "section");
        assert_eq!(header["label"], "Page header");
        assert_eq!(header["role"], "pageHeader");
        assert_eq!(header["frame"]["width"], 170.0);
        assert_eq!(header["gridRef"]["span"], 12);
        assert_eq!(header["hideWhen"], "none");
        let title = &header["children"][0];
        assert_eq!(title["id"], "invoice-title");
        assert_eq!(title["kind"], "text");
        assert_eq!(title["label"], "Title");

        let guarded = outline
            .iter()
            .find(|entry| entry["id"] == "guarded")
            .expect("guarded entry");
        assert_eq!(guarded["hideWhen"], "guard");
        assert!(guarded.get("hideWhenSource").is_none());
        let unlowered = outline
            .iter()
            .find(|entry| entry["id"] == "unlowered")
            .expect("unlowered entry");
        assert_eq!(unlowered["hideWhen"], "hidden");

        let logo = outline
            .iter()
            .find(|entry| entry["id"] == "logo")
            .expect("logo entry");
        assert_eq!(logo["image"]["source"], "path");
        assert_eq!(logo["image"]["path"], "assets/logo.png");
        assert_eq!(logo["image"]["fit"], "cover");
        let seal = outline
            .iter()
            .find(|entry| entry["id"] == "seal")
            .expect("seal entry");
        assert_eq!(seal["image"]["source"], "embedded");
        assert!(seal["image"].get("path").is_none());

        let lines = outline
            .iter()
            .find(|entry| entry["id"] == "lines")
            .expect("lines entry");
        assert_eq!(lines["repeat"]["collectionPath"], "order.lines");
        assert_eq!(lines["repeat"]["alias"], "line");
        assert_eq!(lines["repeat"]["groups"][0]["id"], "by-region");
        assert_eq!(lines["repeat"]["groups"][0]["sortDir"], "asc");
        assert_eq!(
            lines["repeat"]["groups"][0]["header"]["id"],
            "region-header"
        );
        assert_eq!(
            lines["repeat"]["groups"][0]["header"]["childrenTruncated"],
            true
        );
        assert_eq!(lines["repeat"]["filter"]["lang"], "rhai");
        let qty = &lines["children"][0];
        assert_eq!(qty["data"]["fieldPath"], "order.lines.qty");
        let gross = &lines["children"][1];
        assert_eq!(gross["data"]["expr"]["source"], "1 + 1");

        let table = outline
            .iter()
            .find(|entry| entry["id"] == "totals-grid")
            .expect("table entry");
        assert_eq!(table["table"]["columns"][0], 85.0);
        assert_eq!(
            table["table"]["rows"][0]["cells"][0]["children"][0]["id"],
            "cell-label"
        );
        let total = &table["table"]["rows"][0]["cells"][1]["children"][0];
        assert_eq!(total["totalId"], "total-qty");

        assert_eq!(view["totals"][0]["id"], "total-qty");
        assert_eq!(view["totals"][0]["kind"], "sum");
        assert_eq!(view["totals"][0]["scope"], "report");
        assert_eq!(view["dataSources"][0]["id"], "crm");
        assert_eq!(view["dataSources"][0]["kind"], "sql");
        assert_eq!(view["dataSources"][0]["query"], "SELECT 1");
        assert_eq!(view["ledger"]["losses"], 2);
        assert_eq!(view["ledger"]["open"], 1);
        assert_eq!(view["ledger"]["outOfScope"], 1);
        assert_eq!(view["ledger"]["decisions"], 1);
    }

    #[test]
    fn semantic_view_exposes_the_data_model() {
        let mut ir = fixture();
        let model: crate::v2::DataModel = serde_json::from_value(json!({
            "version": 1,
            "root": {
                "name": "crm",
                "kind": "array",
                "item": { "name": "row", "kind": "object", "children": [
                    { "name": "customer", "kind": "object", "children": [
                        { "name": "name", "kind": "string" }
                    ]},
                    { "name": "qty", "kind": "number", "label": "Quantity" }
                ] }
            }
        }))
        .expect("the model parses");
        ir.data_sources[0].model = Some(model);

        let view = semantic_view(&ir, "orders", "file", 4);
        let model = &view["dataSources"][0]["model"];
        assert_eq!(model["version"], 1);
        assert_eq!(model["root"]["name"], "crm");
        assert_eq!(model["root"]["kind"], "array");
        assert_eq!(
            model["root"]["item"]["children"][0]["children"][0]["name"],
            "name"
        );
        assert_eq!(model["root"]["item"]["children"][1]["label"], "Quantity");

        // The model obeys the same depth bound as the outline: at depth 0 the
        // root survives and the array item is marked truncated.
        let shallow = semantic_view(&ir, "orders", "file", 0);
        assert_eq!(
            shallow["dataSources"][0]["model"]["root"]["itemTruncated"],
            true
        );
        assert!(
            shallow["dataSources"][0]["model"]["root"]
                .get("item")
                .is_none()
        );
    }

    #[test]
    fn semantic_view_depth_limits_the_outline() {
        let ir = fixture();
        let shallow = semantic_view(&ir, "orders", "file", 0);
        let lines = shallow["outline"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "lines")
            .unwrap();
        assert!(lines.get("children").is_none());
        assert_eq!(lines["childrenTruncated"], true);
        let table = shallow["outline"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "totals-grid")
            .unwrap();
        assert_eq!(
            table["table"]["rows"][0]["cells"][0]["childrenTruncated"],
            true
        );
        assert!(
            table["table"]["rows"][0]["cells"][0]
                .get("children")
                .is_none()
        );

        let deep = semantic_view(&ir, "orders", "file", 1);
        let lines = deep["outline"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "lines")
            .unwrap();
        assert_eq!(lines["children"][0]["id"], "line-qty");
        assert!(lines["children"][0].get("children").is_none());
    }

    #[test]
    fn semantic_view_never_contains_base64() {
        let ir = fixture();
        let text = serde_json::to_string(&semantic_view(&ir, "orders", "sealed", 8)).unwrap();
        assert!(
            !text.contains(PNG_BASE64),
            "the view leaked the image bytes"
        );
        assert!(!text.contains("data:image"), "the view leaked a data URI");
        assert!(!text.contains("iVBORw0KGgo"), "the view leaked base64");
    }

    #[test]
    fn semantic_view_reports_a_custom_page_and_flow_layout() {
        let mut ir = fixture();
        ir.layout = crate::Layout::Flow;
        ir.page_setup.size = crate::v2::custom_page_size(100.0, 150.0).unwrap();
        ir.page_setup.grid = None;
        ir.page_setup.columns = None;
        // Flow documents carry no frames; the view simply omits them.
        let value = semantic_view(&ir, "flow", "file", 0);
        assert_eq!(value["layout"], "flow");
        assert_eq!(value["page"]["size"]["width"], 100.0);
        assert_eq!(value["page"]["size"]["height"], 150.0);
        assert!(value["page"].get("grid").is_none());
    }
}
