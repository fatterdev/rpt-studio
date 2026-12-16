//! CSV (RFC 4180) → [`DataModel`].
//!
//! The first record is the header; every later record is one row. Quoted
//! fields may contain the delimiter, `""` (a literal quote) and line breaks.
//! Column kinds are inferred per column from the non-empty cells (a cell that
//! is empty means the value may be absent → nullable); conflicting kinds are
//! the explicit `mixed`, and a column with no evidence is `mixed` nullable.
//!
//! The root is an array named `data` whose item is the object `row`
//! (`docs/formats/data-model.md` §CSV).

use std::collections::HashSet;

use rpt_core::v2::{DataModel, MODEL_VERSION, ModelKind};

use crate::error::{ModelError, ModelResult};
use crate::model::{array, ensure_name, leaf, object};
use crate::scalar::{infer_kind, merge_kinds};

/// Parses one delimited table (`delimiter` is `,` for CSV and `\t` for TSV).
pub fn parse(text: &str, delimiter: char) -> ModelResult<DataModel> {
    let mut records = read_records(text, delimiter)?.into_iter();
    let header = records
        .next()
        .ok_or_else(|| ModelError::new("csv.header", "/", "the file has no header row"))?;

    let mut seen = HashSet::new();
    let mut columns = Vec::new();
    for (index, cell) in header.fields.iter().enumerate() {
        let name = cell.trim();
        let path = format!("/header/{}", index + 1);
        if name.is_empty() {
            return Err(ModelError::new(
                "csv.header",
                &path,
                "a header cell is empty",
            ));
        }
        ensure_name(name, "csv.headerName", &path)?;
        if !seen.insert(name.to_string()) {
            return Err(ModelError::new(
                "csv.duplicateHeader",
                &path,
                format!("duplicate header {name:?}"),
            ));
        }
        columns.push(name.to_string());
    }

    let mut rows = Vec::new();
    for record in records {
        if record.fields.len() != columns.len() {
            return Err(ModelError::new(
                "csv.rowWidth",
                format!("/line/{}", record.line),
                format!(
                    "the row has {} fields; the header has {}",
                    record.fields.len(),
                    columns.len()
                ),
            ));
        }
        rows.push(record);
    }

    let mut children = Vec::new();
    for (index, name) in columns.iter().enumerate() {
        let mut kinds = Vec::new();
        let mut nullable = false;
        for row in &rows {
            let cell = row.fields[index].trim();
            if cell.is_empty() {
                nullable = true;
                continue;
            }
            let kind = infer_kind(cell);
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        let kind = merge_kinds(&kinds).unwrap_or(ModelKind::Mixed);
        if kinds.is_empty() {
            nullable = true;
        }
        children.push(leaf(
            name,
            kind,
            None,
            None,
            nullable,
            Some(format!("/columns/{}", index + 1)),
        ));
    }

    let item = object("row", children, None, None, Some("/columns".to_string()));
    Ok(DataModel {
        version: MODEL_VERSION,
        root: array("data", item, None, None, Some("/".to_string())),
    })
}

struct Record {
    fields: Vec<String>,
    /// The 1-based line the record starts on (for error paths).
    line: usize,
}

fn read_records(text: &str, delimiter: char) -> ModelResult<Vec<Record>> {
    let chars: Vec<char> = text.chars().collect();
    let mut records = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut after_quote = false;
    let mut line = 1usize;
    let mut record_line = 1usize;
    let mut started = false;
    let mut index = 0usize;

    while index < chars.len() {
        let current = chars[index];
        if in_quotes {
            if current == '"' {
                if chars.get(index + 1) == Some(&'"') {
                    field.push('"');
                    index += 2;
                    continue;
                }
                in_quotes = false;
                after_quote = true;
                index += 1;
                continue;
            }
            if current == '\n' {
                line += 1;
            }
            field.push(current);
            index += 1;
            continue;
        }
        if after_quote {
            match current {
                value if value == delimiter => {
                    fields.push(std::mem::take(&mut field));
                    after_quote = false;
                    started = true;
                    index += 1;
                }
                '\r' | '\n' => {
                    fields.push(std::mem::take(&mut field));
                    records.push(Record {
                        fields: std::mem::take(&mut fields),
                        line: record_line,
                    });
                    after_quote = false;
                    index += 1;
                    if current == '\r' && chars.get(index) == Some(&'\n') {
                        index += 1;
                    }
                    line += 1;
                    record_line = line;
                    started = false;
                }
                other => {
                    return Err(ModelError::new(
                        "csv.quote",
                        format!("/line/{line}"),
                        format!("unexpected {other:?} after a closing quote"),
                    ));
                }
            }
            continue;
        }
        match current {
            '"' if field.is_empty() => {
                in_quotes = true;
                started = true;
                index += 1;
            }
            '"' => {
                return Err(ModelError::new(
                    "csv.quote",
                    format!("/line/{line}"),
                    "a quote inside an unquoted field; quote the whole field and double the quote",
                ));
            }
            value if value == delimiter => {
                fields.push(std::mem::take(&mut field));
                started = true;
                index += 1;
            }
            '\r' | '\n' => {
                fields.push(std::mem::take(&mut field));
                records.push(Record {
                    fields: std::mem::take(&mut fields),
                    line: record_line,
                });
                index += 1;
                if current == '\r' && chars.get(index) == Some(&'\n') {
                    index += 1;
                }
                line += 1;
                record_line = line;
                started = false;
            }
            other => {
                field.push(other);
                started = true;
                index += 1;
            }
        }
    }

    if in_quotes {
        return Err(ModelError::new(
            "csv.quote",
            format!("/line/{line}"),
            "the input ends inside a quoted field",
        ));
    }
    if after_quote || started || !fields.is_empty() || !field.is_empty() {
        fields.push(field);
        records.push(Record {
            fields,
            line: record_line,
        });
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpt_core::v2::ModelNode;

    fn child<'a>(node: &'a ModelNode, name: &str) -> &'a ModelNode {
        node.children
            .as_ref()
            .expect("object children")
            .iter()
            .find(|child| child.name == name)
            .unwrap_or_else(|| panic!("missing child {name}"))
    }

    #[test]
    fn header_rows_and_types_are_inferred() {
        let model = parse(
            "id,created,paid,customer,amount,note\n\
             1001,2026-01-31,true,Ada,9.50,\"First, priority\"\n\
             1002,2026-02-01,false,Grace,4.00,\n",
            ',',
        )
        .expect("table parses");
        assert_eq!(model.root.name, "data");
        assert_eq!(model.root.kind, ModelKind::Array);
        let row = model.root.item.as_deref().expect("row");
        assert_eq!(row.name, "row");
        assert_eq!(child(row, "id").kind, ModelKind::Number);
        assert_eq!(child(row, "created").kind, ModelKind::Date);
        assert_eq!(child(row, "paid").kind, ModelKind::Boolean);
        assert_eq!(child(row, "customer").kind, ModelKind::String);
        assert_eq!(child(row, "amount").kind, ModelKind::Number);
        assert_eq!(child(row, "note").kind, ModelKind::String);
        assert_eq!(child(row, "note").nullable, Some(true));
        assert_eq!(child(row, "id").nullable, None);
    }

    #[test]
    fn rfc4180_quoting_handles_quotes_and_newlines() {
        let model = parse(
            "name,comment\n\
             \"Ada\",\"a \"\"quoted\"\" value\"\n\
             Grace,\"line one\nline two\"\n",
            ',',
        )
        .expect("table parses");
        let row = model.root.item.as_deref().expect("row");
        assert_eq!(child(row, "comment").kind, ModelKind::String);
    }

    #[test]
    fn tab_delimited_tables_use_the_declared_delimiter() {
        let model = parse("a\tb\n1\t2\n", '\t').expect("table parses");
        let row = model.root.item.as_deref().expect("row");
        assert_eq!(child(row, "a").kind, ModelKind::Number);
        assert_eq!(child(row, "b").kind, ModelKind::Number);
    }

    #[test]
    fn width_and_header_errors_carry_line_paths() {
        let width = parse("a,b\n1,2,3\n", ',').expect_err("width");
        assert_eq!(width.code, "csv.rowWidth");
        assert_eq!(width.path, "/line/2");

        let duplicate = parse("a,a\n1,2\n", ',').expect_err("duplicate");
        assert_eq!(duplicate.code, "csv.duplicateHeader");
        assert_eq!(duplicate.path, "/header/2");

        let name = parse("order id,total\n1,2\n", ',').expect_err("invalid header");
        assert_eq!(name.code, "csv.headerName");

        let quote = parse("a\n\"open\n", ',').expect_err("unterminated quote");
        assert_eq!(quote.code, "csv.quote");
    }

    #[test]
    fn mixed_columns_are_explicit() {
        let model = parse("x\n1\ntwo\n", ',').expect("table parses");
        let row = model.root.item.as_deref().expect("row");
        assert_eq!(child(row, "x").kind, ModelKind::Mixed);
    }

    #[test]
    fn empty_columns_have_no_evidence() {
        let model = parse("x,y\n,1\n,2\n", ',').expect("table parses");
        let row = model.root.item.as_deref().expect("row");
        assert_eq!(child(row, "x").kind, ModelKind::Mixed);
        assert_eq!(child(row, "x").nullable, Some(true));
        assert_eq!(child(row, "y").kind, ModelKind::Number);
    }
}
