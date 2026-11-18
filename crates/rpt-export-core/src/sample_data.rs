//! Deterministic sample data (port of `exporters/core/sampleData.ts`).
//!
//! The data is derived from the declared fields and the loop sources — the
//! neutral [`ExportDocument`] carries both shapes for v1 and v2 documents.

use crate::document::ExportDocument;
use rpt_core::{FieldType, ProjectIr};
use serde_json::{Map, Value};

fn set_path(target: &mut Map<String, Value>, path: &str, value: Value) {
    let parts: Vec<&str> = path.split('.').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return;
    }
    let mut node = target;
    for part in &parts[..parts.len() - 1] {
        let descend = match node.get(*part) {
            Some(Value::Object(existing)) => Some(existing.clone()),
            _ => None,
        };
        match descend {
            Some(existing) => node.insert(part.to_string(), Value::Object(existing)),
            None => node.insert(part.to_string(), Value::Object(Map::new())),
        };
        node = match node.get_mut(*part) {
            Some(Value::Object(map)) => map,
            _ => unreachable!("just inserted an object"),
        };
    }
    node.insert(parts[parts.len() - 1].to_string(), value);
}

fn value_for(field_type: FieldType, label: Option<&str>, iteration: i64) -> Value {
    match field_type {
        FieldType::Number => Value::from(iteration),
        FieldType::Date => Value::from("2026-01-31"),
        FieldType::Boolean => Value::Bool(true),
        FieldType::String => {
            let base = label.unwrap_or("Sample").to_string();
            if iteration > 1 {
                Value::from(format!("{base} {iteration}"))
            } else {
                Value::from(base)
            }
        }
    }
}

// Deterministic sample values so exported templates render immediately. reportName
// mirrors the running-header convention ({{reportName}} = IR meta.name).
pub fn sample_data_for(document: &ExportDocument) -> Map<String, Value> {
    let mut data = Map::new();
    data.insert(
        "reportName".to_string(),
        Value::from(document.meta_name.clone()),
    );
    let repeat_aliases: Vec<&str> = document
        .repeats
        .iter()
        .map(|repeat| repeat.alias.as_str())
        .filter(|alias| !alias.is_empty())
        .collect();

    for field in &document.fields {
        let first = field.path.split('.').next().unwrap_or("");
        if first.is_empty() || repeat_aliases.contains(&first) {
            continue;
        }
        set_path(
            &mut data,
            &field.path,
            value_for(field.kind, field.label.as_deref(), 1),
        );
    }

    for repeat in &document.repeats {
        if repeat.collection_path.is_empty() || repeat.alias.is_empty() {
            continue;
        }
        let prefix = format!("{}.", repeat.alias);
        let rows: Vec<Value> = [1, 2]
            .iter()
            .map(|iteration| {
                let mut row = Map::new();
                for field in &document.fields {
                    if field.path.starts_with(&prefix) {
                        set_path(
                            &mut row,
                            &field.path[prefix.len()..],
                            value_for(field.kind, field.label.as_deref(), *iteration),
                        );
                    }
                }
                Value::Object(row)
            })
            .collect();
        set_path(&mut data, &repeat.collection_path, Value::Array(rows));
    }

    data
}

/// Legacy v0/v1 entry point (the runtime wasm facade derives preview data
/// through it).
pub fn sample_data(ir: &ProjectIr) -> Map<String, Value> {
    sample_data_for(&ExportDocument::from_v1(ir))
}

pub fn sample_data_json_for(document: &ExportDocument) -> String {
    let data = Value::Object(sample_data_for(document));
    format!(
        "{}\n",
        serde_json::to_string_pretty(&data).expect("serializable")
    )
}

/// Legacy v0/v1 entry point.
pub fn sample_data_json(ir: &ProjectIr) -> String {
    sample_data_json_for(&ExportDocument::from_v1(ir))
}
