//! Deterministic sample data derived from a [`DataModel`] (D019 §2.4).
//!
//! The rules are fixed so `sample-data.json` and the designer Data view agree
//! byte for byte (`docs/formats/data-model.md` §Sample rules):
//!
//! - every array carries two rows, nested arrays included;
//! - `string` → the node label, else the segment name without the XML sigils;
//! - `number` → the 1-based row index; `date` → `2026-01-31`;
//! - `boolean` → `true` on row 1, `false` on row 2; `mixed` → the string value;
//! - the result is one object keyed by the model root name, so a root array
//!   stays a JSON object.

use rpt_core::v2::{DataModel, ModelKind, ModelNode, ProjectIr};
use serde_json::{Map, Value};

use crate::error::{ModelError, ModelResult};

/// The fixed sample date (a Saturday in ISO-8601 form).
pub const SAMPLE_DATE: &str = "2026-01-31";

/// The deterministic sample object for one model: `{rootName: value}`.
pub fn model_sample_data(model: &DataModel) -> Value {
    let mut root = Map::new();
    root.insert(model.root.name.clone(), node_value(&model.root, 1));
    Value::Object(root)
}

/// The sample as pretty JSON with a trailing newline (the `sample-data.json`
/// file shape).
pub fn model_sample_data_json(model: &DataModel) -> String {
    let value = model_sample_data(model);
    format!(
        "{}\n",
        serde_json::to_string_pretty(&value).expect("sample data is serializable")
    )
}

/// The merged sample for every model a v2 document declares
/// (`dataSources[].model`), keyed by each model root name.
///
/// Several sources are supported as long as their root names differ: the
/// designer binds absolute model paths, so one object carries every root.
pub fn ir_sample_data(ir: &ProjectIr) -> ModelResult<Value> {
    let mut root = Map::new();
    let mut found = false;
    for (index, source) in ir.data_sources.iter().enumerate() {
        let Some(model) = &source.model else {
            continue;
        };
        found = true;
        let value = model_sample_data(model);
        let Value::Object(entries) = value else {
            unreachable!("model_sample_data returns an object")
        };
        for (key, value) in entries {
            if root.contains_key(&key) {
                return Err(ModelError::new(
                    "model.sample-collision",
                    format!("/dataSources/{index}"),
                    format!(
                        "data source {:?} model root {:?} collides with another source; \
                         give the models distinct root names",
                        source.id, key
                    ),
                ));
            }
            root.insert(key, value);
        }
    }
    if !found {
        return Err(ModelError::new(
            "model.sample-no-model",
            "",
            "the document carries no data-source model; write sample-data.json instead",
        ));
    }
    Ok(Value::Object(root))
}

/// [`ir_sample_data`] as pretty JSON with a trailing newline.
pub fn ir_sample_data_json(ir: &ProjectIr) -> ModelResult<String> {
    let value = ir_sample_data(ir)?;
    Ok(format!(
        "{}\n",
        serde_json::to_string_pretty(&value).expect("sample data is serializable")
    ))
}

fn node_value(node: &ModelNode, row: usize) -> Value {
    match node.kind {
        ModelKind::Object => {
            let mut map = Map::new();
            for child in node.children.iter().flatten() {
                map.insert(child.name.clone(), node_value(child, row));
            }
            Value::Object(map)
        }
        ModelKind::Array => {
            let rows: Vec<Value> = [1usize, 2]
                .iter()
                .map(|row| match node.item.as_deref() {
                    Some(item) => node_value(item, *row),
                    None => Value::Null,
                })
                .collect();
            Value::Array(rows)
        }
        ModelKind::String => Value::String(sample_text(node)),
        ModelKind::Number => Value::from(row as u64),
        ModelKind::Date => Value::String(SAMPLE_DATE.to_string()),
        ModelKind::Boolean => Value::Bool(row == 1),
        ModelKind::Mixed => Value::String(sample_text(node)),
    }
}

fn sample_text(node: &ModelNode) -> String {
    if let Some(label) = &node.label {
        let label = label.trim();
        if !label.is_empty() {
            return label.to_string();
        }
    }
    match node.name.as_str() {
        "#text" => "text".to_string(),
        name => {
            let stripped = name.trim_start_matches('@');
            if stripped.is_empty() {
                name.to_string()
            } else {
                stripped.to_string()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpt_core::v2::ModelKind;
    use serde_json::json;

    use crate::model::{array, leaf, object};

    fn order_model() -> DataModel {
        DataModel {
            version: 1,
            root: object(
                "order",
                vec![
                    leaf("id", ModelKind::Number, None, None, false, None),
                    leaf("created", ModelKind::Date, None, None, false, None),
                    leaf("paid", ModelKind::Boolean, None, None, true, None),
                    leaf(
                        "customer",
                        ModelKind::String,
                        Some("Customer name".to_string()),
                        None,
                        false,
                        None,
                    ),
                    array(
                        "lines",
                        object(
                            "line",
                            vec![
                                leaf("sku", ModelKind::String, None, None, false, None),
                                leaf("qty", ModelKind::Number, None, None, false, None),
                            ],
                            None,
                            None,
                            None,
                        ),
                        None,
                        None,
                        None,
                    ),
                ],
                None,
                None,
                None,
            ),
        }
    }

    #[test]
    fn sample_is_root_wrapped_and_row_aware() {
        let value = model_sample_data(&order_model());
        assert_eq!(
            value,
            json!({
                "order": {
                    "id": 1,
                    "created": "2026-01-31",
                    "paid": true,
                    "customer": "Customer name",
                    "lines": [
                        { "sku": "sku", "qty": 1 },
                        { "sku": "sku", "qty": 2 }
                    ]
                }
            })
        );
    }

    #[test]
    fn sample_is_byte_stable() {
        let model = order_model();
        assert_eq!(
            model_sample_data_json(&model),
            model_sample_data_json(&model)
        );
        let text = model_sample_data_json(&model);
        assert!(text.ends_with('\n'));
        assert!(text.contains("\"qty\": 2"));
    }

    #[test]
    fn booleans_flip_on_the_second_row() {
        let model = DataModel {
            version: 1,
            root: array(
                "rows",
                object(
                    "row",
                    vec![
                        leaf("flag", ModelKind::Boolean, None, None, false, None),
                        leaf("mixed", ModelKind::Mixed, None, None, false, None),
                    ],
                    None,
                    None,
                    None,
                ),
                None,
                None,
                None,
            ),
        };
        let value = model_sample_data(&model);
        assert_eq!(value["rows"][0]["flag"], json!(true));
        assert_eq!(value["rows"][1]["flag"], json!(false));
        assert_eq!(value["rows"][0]["mixed"], json!("mixed"));
        assert_eq!(value["rows"].as_array().expect("two rows").len(), 2);
    }
}
