//! A representative JSON document → [`DataModel`].
//!
//! Objects become `object` nodes, arrays become `array` nodes whose item is the
//! merged shape of the rows, and leaves are inferred from the JSON tokens
//! (`null` is absence, not a kind). Keys missing from some rows become
//! nullable; conflicting kinds become the explicit `mixed`; an empty array has
//! no evidence and yields a `mixed` item (documented, never an error).
//!
//! The root must be an object or an array and is named `data`.

use rpt_core::v2::{DataModel, MODEL_MAX_DEPTH, MODEL_VERSION, ModelKind, ModelNode};
use serde_json::Value;

use crate::error::{ModelError, ModelResult, depth_error};
use crate::merge::{Shape, merge_shapes};
use crate::model::{array, ensure_name, escape_pointer, leaf, object, source_path};
use crate::scalar::infer_kind;

/// Parses one JSON payload into a model named `data`.
pub fn parse(text: &str) -> ModelResult<DataModel> {
    let value: Value = serde_json::from_str(text)
        .map_err(|err| ModelError::new("json.syntax", "", format!("{err}")))?;
    let root = match &value {
        Value::Object(map) => infer_object(map, "data", "", 1)?,
        Value::Array(items) => {
            let item = infer_rows(items.iter().collect(), "item", "", 2)?;
            array("data", item, None, None, None)
        }
        _ => {
            return Err(ModelError::new(
                "jsonSample.root",
                "",
                "the sample root must be an object or an array",
            ));
        }
    };
    Ok(DataModel {
        version: MODEL_VERSION,
        root,
    })
}

fn infer_object(
    map: &serde_json::Map<String, Value>,
    name: &str,
    pointer: &str,
    depth: usize,
) -> ModelResult<ModelNode> {
    if depth > MODEL_MAX_DEPTH {
        return Err(depth_error(pointer));
    }
    if map.is_empty() {
        return Err(ModelError::new(
            "jsonSample.emptyObject",
            pointer,
            "an empty object has no shape to infer",
        ));
    }
    let mut children = Vec::new();
    for (key, value) in map {
        let child_pointer = format!("{pointer}/{}", escape_pointer(key));
        ensure_name(key, "jsonSample.name", &child_pointer)?;
        let shape = infer_shape(value, &child_pointer, depth + 1)?;
        children.push(merge_shapes(key, vec![shape]));
    }
    Ok(object(name, children, None, None, source_path(pointer)))
}

fn infer_rows(
    values: Vec<&Value>,
    name: &str,
    pointer: &str,
    depth: usize,
) -> ModelResult<ModelNode> {
    if values.is_empty() {
        // No evidence: the explicit `mixed` item is documented (§JSON sample).
        return Ok(leaf(
            name,
            ModelKind::Mixed,
            None,
            None,
            true,
            source_path(pointer),
        ));
    }
    let shapes = values
        .into_iter()
        .map(|value| infer_shape(value, pointer, depth))
        .collect::<ModelResult<Vec<Shape>>>()?;
    Ok(merge_shapes(name, shapes))
}

fn infer_shape(value: &Value, pointer: &str, depth: usize) -> ModelResult<Shape> {
    if depth > MODEL_MAX_DEPTH {
        return Err(depth_error(pointer));
    }
    Ok(match value {
        Value::Null => Shape::Unknown,
        Value::Bool(_) => Shape::Node(leaf(
            "value",
            ModelKind::Boolean,
            None,
            None,
            false,
            source_path(pointer),
        )),
        Value::Number(_) => Shape::Node(leaf(
            "value",
            ModelKind::Number,
            None,
            None,
            false,
            source_path(pointer),
        )),
        Value::String(value) => Shape::Node(leaf(
            "value",
            infer_kind(value),
            None,
            None,
            false,
            source_path(pointer),
        )),
        Value::Array(items) if items.is_empty() => Shape::EmptyArray,
        Value::Array(items) => {
            let item = infer_rows(items.iter().collect(), "item", pointer, depth + 1)?;
            Shape::Node(array("item", item, None, None, source_path(pointer)))
        }
        Value::Object(map) => Shape::Node(infer_object(map, "value", pointer, depth)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child<'a>(node: &'a ModelNode, name: &str) -> &'a ModelNode {
        node.children
            .as_ref()
            .expect("object children")
            .iter()
            .find(|child| child.name == name)
            .unwrap_or_else(|| panic!("missing child {name}"))
    }

    #[test]
    fn object_and_nested_array_are_inferred() {
        let model = parse(
            r#"{
                "id": 1001,
                "created": "2026-01-31",
                "paid": true,
                "customer": { "name": "Ada" },
                "lines": [
                    { "sku": "A-1", "qty": 2 },
                    { "sku": "B-2", "qty": 1 }
                ]
            }"#,
        )
        .expect("sample parses");
        assert_eq!(model.root.name, "data");
        assert_eq!(child(&model.root, "id").kind, ModelKind::Number);
        assert_eq!(child(&model.root, "created").kind, ModelKind::Date);
        assert_eq!(child(&model.root, "paid").kind, ModelKind::Boolean);
        let lines = child(&model.root, "lines");
        assert_eq!(lines.kind, ModelKind::Array);
        let item = lines.item.as_deref().expect("array item");
        assert_eq!(item.kind, ModelKind::Object);
        assert_eq!(child(item, "sku").kind, ModelKind::String);
        assert_eq!(child(item, "qty").kind, ModelKind::Number);
    }

    #[test]
    fn root_arrays_merge_rows_and_missing_keys() {
        let model = parse(
            r#"[
                { "id": 1, "note": "a" },
                { "id": 2 }
            ]"#,
        )
        .expect("sample parses");
        assert_eq!(model.root.name, "data");
        assert_eq!(model.root.kind, ModelKind::Array);
        let item = model.root.item.as_deref().expect("item");
        assert_eq!(child(item, "id").nullable, None);
        assert_eq!(child(item, "note").nullable, Some(true));
    }

    #[test]
    fn conflicting_kinds_and_empty_arrays_are_explicit() {
        let model = parse(r#"[{ "x": 1 }, { "x": "one" }]"#).expect("sample parses");
        let item = model.root.item.as_deref().expect("item");
        assert_eq!(child(item, "x").kind, ModelKind::Mixed);

        let empty = parse(r#"{ "lines": [] }"#).expect("sample parses");
        let lines = child(&empty.root, "lines");
        assert_eq!(lines.kind, ModelKind::Array);
        assert_eq!(lines.item.as_deref().expect("item").kind, ModelKind::Mixed);
    }

    #[test]
    fn root_scalars_and_invalid_names_fail() {
        let scalar = parse("42").expect_err("root scalar");
        assert_eq!(scalar.code, "jsonSample.root");

        let name = parse(r#"{ "order.id": 1 }"#).expect_err("dot in name");
        assert_eq!(name.code, "jsonSample.name");
        assert_eq!(name.path, "/order.id");

        let empty = parse("{}").expect_err("empty object");
        assert_eq!(empty.code, "jsonSample.emptyObject");
    }
}
