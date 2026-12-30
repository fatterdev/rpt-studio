//! Data access for the client runtime: path resolution (loop-alias-first),
//! JS-style truthiness and condition comparison. Shared contract with the
//! exporters lives in [docs/FORMAT.md](../../docs/FORMAT.md) ("Evaluation semantics").

use serde_json::Value;

/// One open `repeat` iteration: the loop alias bound to the current row. The
/// alias is owned (it comes from the template document), the row borrows the data.
pub type Scope<'a> = (String, &'a Value);

/// Resolve a dotted path against the innermost loop alias first, then the data
/// root. `item.qty` inside a repeat with alias `item` reads the row; an unmatched
/// first segment falls through to the root (so globals stay visible inside loops).
pub fn resolve_path<'a>(path: &str, scopes: &[Scope<'a>], root: &'a Value) -> Option<&'a Value> {
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return None;
    }
    for (alias, row) in scopes.iter().rev() {
        if *alias == segments[0] {
            if let Some(resolved) = walk_segments(row, &segments[1..]) {
                return Some(resolved);
            }
            // The alias matched but the remainder does not exist in the row: the
            // path belongs to the loop scope, do not fall through to the root.
            return None;
        }
    }
    walk_segments(root, &segments)
}

/// One path step: object keys match exactly; arrays index numerically when the
/// segment is a number, otherwise select element 0 and apply the segment as an
/// object key (D022: Crystal page-header fields read the first row of a
/// collection).
fn step<'a>(value: &'a Value, segment: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(segment),
        Value::Array(list) => {
            if let Ok(index) = segment.parse::<usize>() {
                list.get(index)
            } else {
                match list.first()? {
                    Value::Object(map) => map.get(segment),
                    _ => None,
                }
            }
        }
        _ => None,
    }
}

/// Walk a dotted path against a value (the shared walker for data-root,
/// row-scoped and group-key paths in this crate).
pub(crate) fn walk_segments<'a>(value: &'a Value, segments: &[&str]) -> Option<&'a Value> {
    let mut current = value;
    for segment in segments {
        current = step(current, segment)?;
    }
    Some(current)
}

/// The rows of a repeat row source: a top-level `data[collection_path]`
/// lookup (dotted paths walk the data root with the D022 root-array rule).
/// Only arrays qualify; a missing key is no row source.
pub(crate) fn collection_rows<'a>(data: &'a Value, collection_path: &str) -> Option<&'a [Value]> {
    let segments: Vec<&str> = collection_path
        .split('.')
        .filter(|s| !s.is_empty())
        .collect();
    if segments.is_empty() {
        return None;
    }
    match walk_segments(data, &segments)? {
        Value::Array(rows) => Some(rows.as_slice()),
        _ => None,
    }
}

/// JS truthiness (`undefined`/`null`/`0`/`NaN`/`""` are falsy; arrays and
/// objects are truthy) so conditions evaluate the same way in every consumer.
pub fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0 && !v.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// `equals`/`notEquals` against the condition's scalar literal. Numbers compare
/// numerically (`10 == 10.0`), strings and booleans exactly, mixed types never
/// match. A field missing from the data is `null`: `equals` fails, `notEquals`
/// holds (JS semantics — no data is invented either way).
pub fn compare(field: Option<&Value>, expected: &Value) -> bool {
    match (field, expected) {
        (Some(Value::Number(a)), Value::Number(b)) => {
            a.as_f64().unwrap_or(f64::NAN) == b.as_f64().unwrap_or(f64::NAN)
        }
        (None | Some(Value::Null), _) | (_, Value::Null) => false,
        (Some(a), b) => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resolve_path_requires_exact_keys() {
        let data = json!({
            "Customer": { "Name": "Ada" },
            "items": [{ "SKU": "A-1" }]
        });
        assert_eq!(
            resolve_path("Customer.Name", &[], &data).and_then(Value::as_str),
            Some("Ada")
        );
        assert_eq!(resolve_path("customer.name", &[], &data), None);
        assert_eq!(resolve_path("CUSTOMER.NAME", &[], &data), None);
        let row = json!({ "SKU": "A-1" });
        assert_eq!(
            resolve_path("item.SKU", &[("item".to_string(), &row)], &data).and_then(Value::as_str),
            Some("A-1")
        );
        assert_eq!(
            resolve_path("item.sku", &[("item".to_string(), &row)], &data),
            None
        );

        let variants = json!({ "Name": "lower", "NAME": "upper" });
        assert_eq!(resolve_path("name", &[], &variants), None);
        assert_eq!(
            resolve_path("Name", &[], &variants).and_then(Value::as_str),
            Some("lower")
        );
        assert_eq!(
            resolve_path("NAME", &[], &variants).and_then(Value::as_str),
            Some("upper")
        );
    }

    #[test]
    fn resolve_path_reads_first_row_for_non_numeric_array_segment() {
        let data = json!({
            "sp_NoloVeicolo_Dettaglio": [
                { "targa": "AB123" },
                { "targa": "CD456" }
            ],
            "items": [{ "sku": "A-1" }, { "sku": "B-2" }],
            "empty": []
        });
        assert_eq!(
            resolve_path("sp_NoloVeicolo_Dettaglio.targa", &[], &data).and_then(Value::as_str),
            Some("AB123")
        );
        assert_eq!(
            resolve_path("SP_NOLOVEICOLO_DETTAGLIO.TARGA", &[], &data),
            None
        );
        // Numeric segments still index arrays.
        assert_eq!(
            resolve_path("items.1.sku", &[], &data).and_then(Value::as_str),
            Some("B-2")
        );
        assert_eq!(resolve_path("items.5.sku", &[], &data), None);
        // Empty arrays and missing keys stay missing.
        assert_eq!(resolve_path("empty.targa", &[], &data), None);
        assert_eq!(resolve_path("items.targa", &[], &data), None);
        // Row-scoped walks are unaffected (the row is already an object).
        let row = json!({ "targa": "ROW1" });
        assert_eq!(
            resolve_path("detail.targa", &[("detail".to_string(), &row)], &data)
                .and_then(Value::as_str),
            Some("ROW1")
        );
    }

    #[test]
    fn resolve_path_matches_scope_aliases_exactly() {
        let root = json!({ "item": { "sku": "root" }, "itemrow": { "sku": "root-row" } });
        let row = json!({ "sku": "ROW" });
        let scopes = [("ItemRow".to_string(), &row)];
        assert_eq!(
            resolve_path("ItemRow.sku", &scopes, &root).and_then(Value::as_str),
            Some("ROW")
        );
        // The alias matched but the remainder is absent: no root fallthrough.
        assert_eq!(resolve_path("ItemRow.missing", &scopes, &root), None);
        // Case-mismatched alias head falls through to the root (no alias match).
        assert_eq!(
            resolve_path("itemrow.sku", &scopes, &root).and_then(Value::as_str),
            Some("root-row")
        );
        // Unmatched heads still fall through to the root.
        assert_eq!(
            resolve_path("item.sku", &scopes, &root).and_then(Value::as_str),
            Some("root")
        );

        // Exact heads pick their own scope; a case-mismatched head falls
        // through to the root and resolves nothing.
        let row_a = json!({ "sku": "A" });
        let row_b = json!({ "sku": "B" });
        let scoped = [("line".to_string(), &row_a), ("LINE".to_string(), &row_b)];
        assert_eq!(resolve_path("Line.sku", &scoped, &root), None);
        assert_eq!(
            resolve_path("line.sku", &scoped, &root).and_then(Value::as_str),
            Some("A")
        );
        assert_eq!(
            resolve_path("LINE.sku", &scoped, &root).and_then(Value::as_str),
            Some("B")
        );
    }

    #[test]
    fn collection_rows_aligns_dotted_paths_and_requires_an_array() {
        let data = json!({
            "invoice": { "lines": [{ "qty": 1 }, { "qty": 2 }] },
            "rows": [{ "lines": [{ "qty": 3 }] }],
            "notArray": { "lines": "nope" }
        });
        assert_eq!(
            collection_rows(&data, "invoice.lines").map(|rows| rows.len()),
            Some(2)
        );
        assert!(collection_rows(&data, "INVOICE.LINES").is_none());
        // A dotted path through a root array resolves the first row (D022)
        // before the final array is treated as the collection.
        assert_eq!(
            collection_rows(&data, "rows.lines").map(|rows| rows.len()),
            Some(1)
        );
        assert!(collection_rows(&data, "notArray.lines").is_none());
        assert!(collection_rows(&data, "invoice").is_none());
        assert!(collection_rows(&data, "missing.lines").is_none());
    }
}
