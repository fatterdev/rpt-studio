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
            if let Some(resolved) = walk(row, &segments[1..]) {
                return Some(resolved);
            }
            // The alias matched but the remainder does not exist in the row: the
            // path belongs to the loop scope, do not fall through to the root.
            return None;
        }
    }
    walk(root, &segments)
}

fn walk<'a>(value: &'a Value, segments: &[&str]) -> Option<&'a Value> {
    let mut current = value;
    for segment in segments {
        current = match current {
            Value::Object(map) => map.get(*segment)?,
            Value::Array(list) => {
                let index: usize = segment.parse().ok()?;
                list.get(index)?
            }
            _ => return None,
        };
    }
    Some(current)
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
