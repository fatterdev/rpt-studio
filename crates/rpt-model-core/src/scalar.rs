//! Scalar inference for textual sources (JSON sample, XML sample, CSV).
//!
//! These formats carry no type system, so the parser infers the narrowest
//! closed kind the evidence supports. The rules are deliberately strict and
//! documented (`docs/formats/data-model.md` §Scalar inference): a token that
//! would not round-trip (leading zeros, thousands separators) stays a string.

use rpt_core::v2::ModelKind;

/// `true`/`false`, case-insensitive; `1`/`0` are numbers, not booleans.
pub(crate) fn is_boolean(text: &str) -> bool {
    text.eq_ignore_ascii_case("true") || text.eq_ignore_ascii_case("false")
}

/// A canonical decimal number: optional `-`, no leading zeros, optional
/// fraction and exponent.
pub(crate) fn is_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    if bytes.first() == Some(&b'-') {
        index += 1;
    }
    let integer_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    let integer_digits = index - integer_start;
    if integer_digits == 0 {
        return false;
    }
    if integer_digits > 1 && bytes[integer_start] == b'0' {
        return false;
    }
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        let fraction_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == fraction_start {
            return false;
        }
    }
    if index < bytes.len() && (bytes[index] == b'e' || bytes[index] == b'E') {
        index += 1;
        if index < bytes.len() && (bytes[index] == b'+' || bytes[index] == b'-') {
            index += 1;
        }
        let exponent_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == exponent_start {
            return false;
        }
    }
    index == bytes.len()
}

/// A strict ISO-8601 calendar date (`YYYY-MM-DD`, years 1–9999).
pub(crate) fn is_iso_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
    {
        return false;
    }
    let year = text[0..4].parse::<u32>().expect("four digits");
    let month = text[5..7].parse::<u32>().expect("two digits");
    let day = text[8..10].parse::<u32>().expect("two digits");
    if year == 0 || !(1..=12).contains(&month) {
        return false;
    }
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => unreachable!("month is 1..=12"),
    };
    (1..=days).contains(&day)
}

/// The narrowest leaf kind for one textual token.
pub(crate) fn infer_kind(text: &str) -> ModelKind {
    if is_boolean(text) {
        ModelKind::Boolean
    } else if is_number(text) {
        ModelKind::Number
    } else if is_iso_date(text) {
        ModelKind::Date
    } else {
        ModelKind::String
    }
}

/// Merges the kinds observed in one column/sibling group: identical kinds
/// stay, `date` folds into `string` (dates are strings), anything else is
/// the explicit `mixed`.
pub(crate) fn merge_kinds(kinds: &[ModelKind]) -> Option<ModelKind> {
    match kinds {
        [] => None,
        [one] => Some(*one),
        _ => {
            if kinds
                .iter()
                .all(|kind| matches!(kind, ModelKind::Date | ModelKind::String))
                && kinds.contains(&ModelKind::String)
            {
                Some(ModelKind::String)
            } else {
                Some(ModelKind::Mixed)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_canonical_only() {
        for value in ["0", "-1", "42", "9.50", "-0.5", "1e3", "2.5E-2"] {
            assert!(is_number(value), "{value} is a number");
        }
        for value in ["", "-", "007", "+1", ".5", "1.", "1,000", "1e", "--1", " 1"] {
            assert!(!is_number(value), "{value} is not a number");
        }
    }

    #[test]
    fn dates_are_real_calendar_days() {
        assert!(is_iso_date("2026-01-31"));
        assert!(is_iso_date("2024-02-29"));
        assert!(!is_iso_date("2026-02-29"));
        assert!(!is_iso_date("2026-13-01"));
        assert!(!is_iso_date("2026-1-1"));
        assert!(!is_iso_date("0000-01-01"));
        assert!(!is_iso_date("2026-01-31T00:00:00"));
    }

    #[test]
    fn kinds_prefer_the_narrowest_reading() {
        assert_eq!(infer_kind("true"), ModelKind::Boolean);
        assert_eq!(infer_kind("TRUE"), ModelKind::Boolean);
        assert_eq!(infer_kind("12"), ModelKind::Number);
        assert_eq!(infer_kind("2026-01-31"), ModelKind::Date);
        assert_eq!(infer_kind("A-1"), ModelKind::String);
        assert_eq!(infer_kind("1"), ModelKind::Number);
    }

    #[test]
    fn column_merges_fold_dates_into_strings() {
        assert_eq!(merge_kinds(&[]), None);
        assert_eq!(merge_kinds(&[ModelKind::Number]), Some(ModelKind::Number));
        assert_eq!(
            merge_kinds(&[ModelKind::Date, ModelKind::String]),
            Some(ModelKind::String)
        );
        assert_eq!(
            merge_kinds(&[ModelKind::Number, ModelKind::String]),
            Some(ModelKind::Mixed)
        );
    }
}
