//! Neutral dataset descriptor (JSON) → [`DataModel`].
//!
//! The descriptor is the smallest useful model for hosts that already hold a
//! typed DataSet/ORM: a root name and a list of flat tables with typed
//! columns. Its normative shape is in `docs/formats/data-model.md`
//! §Dataset descriptor:
//!
//! ```json
//! {
//!   "version": 1,
//!   "name": "data",
//!   "label": "Orders",
//!   "tables": [
//!     {
//!       "name": "orders",
//!       "label": "Orders",
//!       "columns": [
//!         { "name": "id", "type": "number", "nullable": false }
//!       ]
//!     }
//!   ]
//! }
//! ```
//!
//! The model is always the root object `name` (default `data`) with one array
//! per table; the array item is the object `row` with one leaf per column.
//! Tables are flat: a column type is one of the five leaf kinds.

use std::collections::HashSet;

use rpt_core::v2::{DataModel, MODEL_VERSION, ModelKind};
use serde_json::{Map, Value};

use crate::error::{ModelError, ModelResult};
use crate::model::{array, ensure_name, escape_pointer, leaf, object, text};

const ROOT_KEYS: [&str; 5] = ["version", "name", "label", "description", "tables"];
const TABLE_KEYS: [&str; 4] = ["name", "label", "description", "columns"];
const COLUMN_KEYS: [&str; 5] = ["name", "type", "label", "description", "nullable"];

/// Parses one dataset descriptor into a model.
pub fn parse(text: &str) -> ModelResult<DataModel> {
    let value: Value = serde_json::from_str(text)
        .map_err(|err| ModelError::new("json.syntax", "", format!("{err}")))?;
    let root = value.as_object().ok_or_else(|| {
        ModelError::new(
            "dataset.root",
            "",
            "the descriptor root must be a JSON object",
        )
    })?;
    reject_unknown(root, &ROOT_KEYS, "")?;

    if let Some(version) = root.get("version") {
        let version = version.as_u64().ok_or_else(|| {
            ModelError::new(
                "dataset.version",
                "/version",
                "version must be the number 1",
            )
        })?;
        if version != 1 {
            return Err(ModelError::new(
                "dataset.version",
                "/version",
                format!("unsupported descriptor version {version}; this reader speaks version 1"),
            ));
        }
    }

    let name = match root.get("name") {
        Some(value) => name_field(value, "dataset.name", "/name")?,
        None => "data".to_string(),
    };
    let label = text_field(root, "label", "")?;
    let description = text_field(root, "description", "")?;

    let tables = root
        .get("tables")
        .and_then(Value::as_array)
        .filter(|tables| !tables.is_empty())
        .ok_or_else(|| {
            ModelError::new(
                "dataset.tables",
                "/tables",
                "tables must be a non-empty array",
            )
        })?;

    let mut table_nodes = Vec::new();
    let mut table_names = HashSet::new();
    for (table_index, table) in tables.iter().enumerate() {
        let table_path = format!("/tables/{table_index}");
        let table = table.as_object().ok_or_else(|| {
            ModelError::new(
                "dataset.table",
                &table_path,
                "a table must be a JSON object",
            )
        })?;
        reject_unknown(table, &TABLE_KEYS, &table_path)?;
        let table_name = match table.get("name") {
            Some(value) => name_field(value, "dataset.tableName", &format!("{table_path}/name"))?,
            None => {
                return Err(ModelError::new(
                    "dataset.tableName",
                    format!("{table_path}/name"),
                    "a table needs a name",
                ));
            }
        };
        if !table_names.insert(table_name.clone()) {
            return Err(ModelError::new(
                "dataset.duplicateTable",
                format!("{table_path}/name"),
                format!("duplicate table {table_name:?}"),
            ));
        }
        let table_label = text_field(table, "label", &table_path)?;
        let table_description = text_field(table, "description", &table_path)?;

        let columns = table
            .get("columns")
            .and_then(Value::as_array)
            .filter(|columns| !columns.is_empty())
            .ok_or_else(|| {
                ModelError::new(
                    "dataset.columns",
                    format!("{table_path}/columns"),
                    "columns must be a non-empty array",
                )
            })?;
        let mut column_nodes = Vec::new();
        let mut column_names = HashSet::new();
        for (column_index, column) in columns.iter().enumerate() {
            let column_path = format!("{table_path}/columns/{column_index}");
            let column = column.as_object().ok_or_else(|| {
                ModelError::new(
                    "dataset.column",
                    &column_path,
                    "a column must be a JSON object",
                )
            })?;
            reject_unknown(column, &COLUMN_KEYS, &column_path)?;
            let column_name = match column.get("name") {
                Some(value) => {
                    name_field(value, "dataset.columnName", &format!("{column_path}/name"))?
                }
                None => {
                    return Err(ModelError::new(
                        "dataset.columnName",
                        format!("{column_path}/name"),
                        "a column needs a name",
                    ));
                }
            };
            if !column_names.insert(column_name.clone()) {
                return Err(ModelError::new(
                    "dataset.duplicateColumn",
                    format!("{column_path}/name"),
                    format!("duplicate column {column_name:?} in table {table_name:?}"),
                ));
            }
            let kind = match column.get("type").and_then(Value::as_str) {
                Some("string") => ModelKind::String,
                Some("number") => ModelKind::Number,
                Some("date") => ModelKind::Date,
                Some("boolean") => ModelKind::Boolean,
                Some("mixed") => ModelKind::Mixed,
                Some(other) => {
                    return Err(ModelError::new(
                        "dataset.columnType",
                        format!("{column_path}/type"),
                        format!(
                            "unknown column type {other:?}; \
                             expected string|number|date|boolean|mixed"
                        ),
                    ));
                }
                None => {
                    return Err(ModelError::new(
                        "dataset.columnType",
                        format!("{column_path}/type"),
                        "a column needs a type",
                    ));
                }
            };
            let nullable = match column.get("nullable") {
                Some(Value::Bool(nullable)) => *nullable,
                Some(_) => {
                    return Err(ModelError::new(
                        "dataset.nullable",
                        format!("{column_path}/nullable"),
                        "nullable must be a boolean",
                    ));
                }
                None => false,
            };
            column_nodes.push(leaf(
                &column_name,
                kind,
                text_field(column, "label", &column_path)?,
                text_field(column, "description", &column_path)?,
                nullable,
                Some(column_path),
            ));
        }

        let item = object(
            "row",
            column_nodes,
            None,
            None,
            Some(format!("{table_path}/columns")),
        );
        table_nodes.push(array(
            &table_name,
            item,
            table_label,
            table_description,
            Some(table_path),
        ));
    }

    Ok(DataModel {
        version: MODEL_VERSION,
        root: object(
            &name,
            table_nodes,
            label,
            description,
            Some("/".to_string()),
        ),
    })
}

fn reject_unknown(map: &Map<String, Value>, allowed: &[&str], path: &str) -> ModelResult<()> {
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(ModelError::new(
                "dataset.unknownKey",
                format!("{path}/{}", escape_pointer(key)),
                format!("unknown descriptor key {key:?}"),
            ));
        }
    }
    Ok(())
}

fn name_field(value: &Value, code: &'static str, path: &str) -> ModelResult<String> {
    let name = value
        .as_str()
        .ok_or_else(|| ModelError::new(code, path, "the name must be a string"))?;
    ensure_name(name, code, path)?;
    Ok(name.to_string())
}

fn text_field(map: &Map<String, Value>, key: &str, path: &str) -> ModelResult<Option<String>> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(text(Some(value))),
        Some(_) => Err(ModelError::new(
            "dataset.invalid",
            format!("{path}/{}", escape_pointer(key)),
            format!("{key} must be a string"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpt_core::v2::ModelNode;

    const DESCRIPTOR: &str = r#"{
        "version": 1,
        "name": "data",
        "label": "Orders",
        "tables": [
            {
                "name": "orders",
                "columns": [
                    { "name": "id", "type": "number" },
                    { "name": "created", "type": "date", "nullable": true }
                ]
            },
            {
                "name": "lines",
                "columns": [
                    { "name": "orderId", "type": "number" },
                    { "name": "sku", "type": "string" }
                ]
            }
        ]
    }"#;

    fn child<'a>(node: &'a ModelNode, name: &str) -> &'a ModelNode {
        node.children
            .as_ref()
            .expect("object children")
            .iter()
            .find(|child| child.name == name)
            .unwrap_or_else(|| panic!("missing child {name}"))
    }

    #[test]
    fn tables_become_arrays_of_rows() {
        let model = parse(DESCRIPTOR).expect("descriptor parses");
        assert_eq!(model.root.name, "data");
        assert_eq!(model.root.label.as_deref(), Some("Orders"));
        let orders = child(&model.root, "orders");
        assert_eq!(orders.kind, ModelKind::Array);
        let row = orders.item.as_deref().expect("row");
        assert_eq!(row.name, "row");
        assert_eq!(child(row, "id").kind, ModelKind::Number);
        assert_eq!(child(row, "id").nullable, None);
        assert_eq!(child(row, "created").nullable, Some(true));
        assert_eq!(child(&model.root, "lines").kind, ModelKind::Array);
    }

    #[test]
    fn unknown_keys_and_bad_types_fail_with_paths() {
        let unknown = parse(r#"{ "tables": [], "extra": 1 }"#).expect_err("unknown key");
        assert_eq!(unknown.code, "dataset.unknownKey");
        assert_eq!(unknown.path, "/extra");

        let kind = parse(
            r#"{ "tables": [{ "name": "t", "columns": [{ "name": "c", "type": "object" }] }] }"#,
        )
        .expect_err("object column");
        assert_eq!(kind.code, "dataset.columnType");
        assert_eq!(kind.path, "/tables/0/columns/0/type");

        let duplicate = parse(
            r#"{ "tables": [{ "name": "t", "columns": [
                { "name": "c", "type": "string" },
                { "name": "c", "type": "number" }
            ] }] }"#,
        )
        .expect_err("duplicate column");
        assert_eq!(duplicate.code, "dataset.duplicateColumn");
        assert_eq!(duplicate.path, "/tables/0/columns/1/name");
    }

    #[test]
    fn empty_tables_and_version_mismatch_fail() {
        let empty = parse(r#"{ "tables": [] }"#).expect_err("no tables");
        assert_eq!(empty.code, "dataset.tables");

        let version = parse(r#"{ "version": 2, "tables": [{ "name": "t", "columns": [{ "name": "c", "type": "string" }] }] }"#)
            .expect_err("version");
        assert_eq!(version.code, "dataset.version");
    }
}
