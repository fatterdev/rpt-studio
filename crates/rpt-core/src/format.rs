//! The shared display formatter (D018 / PR4, docs/FORMAT.md §Formatting).
//!
//! One implementation of the closed token grammar's rendering: the runtime
//! (HTML + PDF), the expression engine (`format_value`, the `ToText`/`CStr`
//! lowering target) and every exporter's engine call all execute these
//! functions. A value of a different kind than the format renders raw —
//! formatting never invents data it cannot interpret.

use crate::{FieldFormat, FormatKind};
use serde_json::Value;

/// Date pattern elements, longest match first. `dddd`/`ddd` are the full and
/// abbreviated English weekday names (PR4); `yyyy`/`yy` the year, `MMMM`/`MMM`
/// the month name, `HH`/`hh` the 24/12-hour clock, `a` the AM/PM marker.
pub const DATE_ELEMENTS: [&str; 17] = [
    "yyyy", "yy", "MMMM", "MMM", "MM", "M", "dddd", "ddd", "dd", "d", "HH", "hh", "mm", "m", "ss",
    "s", "a",
];

const WEEKDAYS_FULL: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

const WEEKDAYS_ABBR: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

const MONTHS_FULL: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const MONTHS_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The display string of a raw value (no format): strings verbatim, numbers
/// with JS `String(number)` semantics, non-scalars as deterministic JSON.
pub fn value_to_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_num(n),
        // Non-scalar data is serialized verbatim (deterministic JSON), never
        // `"[object Object]"` - the value is serialized verbatim.
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// JS `String(number)` semantics: integral floats print without a decimal part.
fn js_num(n: &serde_json::Number) -> String {
    if let Some(v) = n.as_f64() {
        return js_f64(v);
    }
    n.to_string()
}

fn js_f64(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    format!("{v}")
}

/// The display string of a value with the field's optional declared format:
/// formatted when the field declares one, raw otherwise.
pub fn format_or_raw(format: Option<&FieldFormat>, value: &Value) -> String {
    match format {
        Some(format) => apply_format(format, value),
        None => value_to_string(value),
    }
}

/// Format a bound value with the field's declared display format.
pub fn apply_format(format: &FieldFormat, value: &Value) -> String {
    match format.kind {
        FormatKind::Number => format_number(
            &format.pattern,
            value,
            format.suppress_if_zero,
            format.reverse_sign,
        ),
        FormatKind::Date => format_date(&format.pattern, value),
        FormatKind::Boolean => format_boolean(&format.pattern, value),
    }
}

/// The format class a bare pattern selects (the `ToText`/`CStr` formula
/// lowering has no IR kind to read): a boolean token, else a date pattern,
/// else a number pattern. `None` = outside the closed grammar.
pub fn infer_format_kind(pattern: &str) -> Option<FormatKind> {
    if crate::check_format_pattern(FormatKind::Boolean, pattern).is_ok() {
        Some(FormatKind::Boolean)
    } else if crate::check_format_pattern(FormatKind::Date, pattern).is_ok() {
        Some(FormatKind::Date)
    } else if crate::check_format_pattern(FormatKind::Number, pattern).is_ok() {
        Some(FormatKind::Number)
    } else {
        None
    }
}

/// `format_value(value, pattern)` — the expression engine's formatting call
/// (the `ToText`/`CStr` lowering target). The kind comes from the pattern
/// ([`infer_format_kind`]); the value dispatches by its own type: a date
/// string formats as a date, a number as a number, a boolean as a boolean.
/// Anything else (including an invalid pattern) renders raw.
pub fn format_value(value: &Value, pattern: &str) -> Option<String> {
    let kind = infer_format_kind(pattern)?;
    Some(match kind {
        FormatKind::Number => format_number(pattern, value, false, false),
        FormatKind::Date => format_date(pattern, value),
        FormatKind::Boolean => format_boolean(pattern, value),
    })
}

/// Splits a number pattern into its positive section and optional negative
/// section at the first `;` outside single-quoted literals (PR4). The negative
/// section renders the magnitude; a `(…)` negative section is bracketed.
pub(crate) fn split_number_sections(pattern: &str) -> (String, Option<String>) {
    let mut in_quote = false;
    for (index, ch) in pattern.char_indices() {
        match ch {
            '\'' => in_quote = !in_quote,
            ';' if !in_quote => {
                return (
                    pattern[..index].to_string(),
                    Some(pattern[index + 1..].to_string()),
                );
            }
            _ => {}
        }
    }
    (pattern.to_string(), None)
}

/// Number pattern: optional `'literal'` prefix/suffix, grouping via `,`,
/// decimals = the count of `0` after `.`, optional `%`, optional
/// `;negative-section`. The value formats from the number's literal text
/// (serde_json arbitrary precision keeps it — no binary64 hop), rounded half-up
/// by string arithmetic. `suppress_if_zero` renders the empty string for a zero
/// magnitude; `reverse_sign` flips the displayed sign. Non-Number values render
/// raw.
fn format_number(
    pattern: &str,
    value: &Value,
    suppress_if_zero: bool,
    reverse_sign: bool,
) -> String {
    let Value::Number(n) = value else {
        return value_to_string(value);
    };
    let literal = n.to_string();
    if literal.contains(['e', 'E']) {
        // Scientific literals are outside the simple decimal grammar: raw.
        return value_to_string(value);
    }
    let (positive, negative) = split_number_sections(pattern);
    let Some((neg, int, frac)) = split_decimal_literal(&literal) else {
        return value_to_string(value);
    };
    let raw_nonzero = int.chars().any(|c| c != '0') || frac.chars().any(|c| c != '0');
    let negative_value = (neg ^ reverse_sign) && raw_nonzero;
    let Some((positive_body, positive_nonzero)) = render_number_section(&positive, &int, &frac)
    else {
        return value_to_string(value);
    };
    if !positive_nonzero {
        // The rounded magnitude is zero: the sign never survives (the source
        // convention the formatter has always had), and zero suppression wins.
        return if suppress_if_zero {
            String::new()
        } else {
            positive_body
        };
    }
    if !negative_value {
        return positive_body;
    }
    let Some(section) = negative.as_deref() else {
        return format!("-{positive_body}");
    };
    let (bracketed, inner) = bracketed_section(section);
    let Some((body, nonzero)) = render_number_section(inner, &int, &frac) else {
        return value_to_string(value);
    };
    if !nonzero {
        // A value that rounds to zero loses the negative presentation.
        return if suppress_if_zero {
            String::new()
        } else {
            positive_body
        };
    }
    if bracketed { format!("({body})") } else { body }
}

/// A negative section `(…)` wraps the rendered magnitude in ASCII parentheses.
fn bracketed_section(section: &str) -> (bool, &str) {
    if section.starts_with('(') && section.ends_with(')') && section.len() >= 2 {
        (true, &section[1..section.len() - 1])
    } else {
        (false, section)
    }
}

/// Renders one number section against the magnitude digits. Returns the body
/// (prefix + digits + suffix) and whether the rounded magnitude is non-zero.
fn render_number_section(section: &str, int: &str, frac: &str) -> Option<(String, bool)> {
    let (prefix, core, suffix) = number_pattern_parts(section);
    if core.is_empty() || core.contains('\'') {
        return None;
    }
    let (core, percent) = match core.strip_suffix('%') {
        Some(c) => (c, true),
        None => (core, false),
    };
    let (_int_part, decimals, decimal_sep, grouping_sep) = crate::split_number_core(core)?;
    let groups = grouping_sep.is_some();
    let dec_count = decimals.len();
    let mut int = int.to_string();
    let mut frac = frac.to_string();
    // `%` multiplies by 100: shift the decimal point two digits right.
    if percent {
        for _ in 0..2 {
            let next = if frac.is_empty() { '0' } else { frac.remove(0) };
            int.push(next);
        }
    }
    // Round half-up to the pattern's decimal count on the digit string.
    let kept_len = dec_count.min(frac.len());
    let mut combined: Vec<u8> = int.as_bytes().to_vec();
    combined.extend_from_slice(&frac.as_bytes()[..kept_len]);
    combined.resize(combined.len() + (dec_count - kept_len), b'0');
    let round_digit = if frac.len() > dec_count {
        frac.as_bytes()[dec_count]
    } else {
        b'0'
    };
    if round_digit >= b'5' {
        increment_digits(&mut combined);
    }
    let nonzero = combined.iter().any(|&b| b != b'0');
    // Split back: the last `dec_count` digits are decimals.
    let split = combined.len().saturating_sub(dec_count);
    let raw_int = String::from_utf8_lossy(&combined[..split]).to_string();
    let trimmed = raw_int.trim_start_matches('0');
    let int_digits = if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    };
    let frac_digits = String::from_utf8_lossy(&combined[split..]).to_string();
    let grouped = if groups {
        group_thousands(&int_digits, grouping_sep.unwrap_or(','))
    } else {
        int_digits
    };
    let body = if dec_count > 0 {
        format!("{grouped}{decimal_sep}{frac_digits}")
    } else {
        grouped
    };
    // The consumed `%` token stays in the output after the number.
    let body = if percent { format!("{body}%") } else { body };
    Some((format!("{prefix}{body}{suffix}"), nonzero))
}

/// (prefix literal, numeric core, suffix literal) of a number pattern — the
/// same quoted-literal grammar `rpt_core::check_format_pattern` accepts.
fn number_pattern_parts(pattern: &str) -> (&str, &str, &str) {
    let (prefix, rest) = match pattern
        .strip_prefix('\'')
        .and_then(|r| r.find('\'').map(|end| (&r[..end], &r[end + 1..])))
    {
        Some((p, r)) => (p, r),
        None => ("", pattern),
    };
    let (core, suffix) = match rest
        .strip_suffix('\'')
        .and_then(|r| r.rfind('\'').map(|start| (&r[..start], &r[start + 1..])))
    {
        Some((c, s)) => (c, s),
        None => (rest, ""),
    };
    (prefix, core, suffix)
}

/// (sign, integer digits, fraction digits) of a JSON number literal.
fn split_decimal_literal(literal: &str) -> Option<(bool, String, String)> {
    let (neg, rest) = match literal.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, literal),
    };
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, f),
        None => (rest, ""),
    };
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    let int = if int.is_empty() {
        "0".to_string()
    } else {
        int.to_string()
    };
    Some((neg, int, frac.to_string()))
}

/// Add one to a digit string in place (half-up rounding carry).
fn increment_digits(digits: &mut Vec<u8>) {
    let mut carry = true;
    for b in digits.iter_mut().rev() {
        if !carry {
            break;
        }
        if *b == b'9' {
            *b = b'0';
        } else {
            *b += 1;
            carry = false;
        }
    }
    if carry {
        digits.insert(0, b'1');
    }
}

/// Thousands separators every three digits of the integer part.
fn group_thousands(int_digits: &str, separator: char) -> String {
    let bytes = int_digits.as_bytes();
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(b as char);
    }
    out
}

/// Date pattern tokens (the shared [`DATE_ELEMENTS`]) with literal separators
/// (longest match first). Input: ISO `YYYY-MM-DD` or
/// `YYYY-MM-DD(T| )HH:MM(:SS)?`. Unparseable input renders raw.
fn format_date(pattern: &str, value: &Value) -> String {
    let Value::String(s) = value else {
        return value_to_string(value);
    };
    let Some(d) = parse_iso_datetime(s) else {
        return value_to_string(value);
    };
    let mut out = String::new();
    let mut rest = pattern;
    'outer: while !rest.is_empty() {
        for element in DATE_ELEMENTS {
            if rest.starts_with(element) {
                out.push_str(&date_element(element, &d));
                rest = &rest[element.len()..];
                continue 'outer;
            }
        }
        // Separator/literal character: passes through.
        let ch = rest.chars().next().unwrap_or('?');
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

struct DateParts {
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
}

fn date_element(element: &str, d: &DateParts) -> String {
    match element {
        "yyyy" => format!("{:04}", d.year),
        "yy" => format!("{:02}", d.year % 100),
        "MMMM" => MONTHS_FULL[(d.month - 1) as usize].to_string(),
        "MMM" => MONTHS_ABBR[(d.month - 1) as usize].to_string(),
        "MM" => format!("{:02}", d.month),
        "M" => d.month.to_string(),
        "dddd" => WEEKDAYS_FULL[weekday_index(d.year, d.month, d.day)].to_string(),
        "ddd" => WEEKDAYS_ABBR[weekday_index(d.year, d.month, d.day)].to_string(),
        "dd" => format!("{:02}", d.day),
        "d" => d.day.to_string(),
        "HH" => format!("{:02}", d.hour),
        // 12-hour clock with a leading zero: 0 → 12, 13 → 01.
        "hh" => format!("{:02}", hour12(d.hour)),
        "mm" => format!("{:02}", d.minute),
        "m" => d.minute.to_string(),
        "ss" => format!("{:02}", d.second),
        "s" => d.second.to_string(),
        "a" => if d.hour >= 12 { "PM" } else { "AM" }.to_string(),
        _ => String::new(),
    }
}

/// Day-of-week index (0 = Sunday) from a calendar date — Sakamoto's algorithm,
/// no calendar crate dependency. The parser bounds month/day, so the inputs are
/// in range.
fn weekday_index(year: u32, month: u32, day: u32) -> usize {
    const SHIFT: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let month = month.clamp(1, 12);
    let mut year = year;
    if month < 3 {
        year = year.saturating_sub(1);
    }
    ((year + year / 4 - year / 100 + year / 400 + SHIFT[(month - 1) as usize] + day) % 7) as usize
}

/// 12-hour clock value: 0 → 12, 13 → 1 (used by the `hh` element).
fn hour12(hour: u32) -> u32 {
    match hour % 12 {
        0 => 12,
        h => h,
    }
}

/// ISO date/datetime parse: `YYYY-MM-DD` or `YYYY-MM-DD(T| )HH:MM(:SS)?`.
/// Strict component counts and ranges (month 1–12, day 1–31); anything else is
/// unparseable and renders raw.
fn parse_iso_datetime(s: &str) -> Option<DateParts> {
    let s = s.trim();
    let (date, time) = match s.split_once(['T', ' ']) {
        Some((d, t)) => (d, Some(t)),
        // A time-only value (`Time(...)` fields) formats its time parts; the
        // date is the neutral epoch, never rendered by a time-only pattern.
        None if s.contains(':') => ("1970-01-01", Some(s)),
        None => (s, None),
    };
    let mut date_parts = date.split('-');
    let year: u32 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() {
        return None;
    }
    let (hour, minute, second) = match time {
        Some(t) => {
            let mut parts = t.split(':');
            let hour: u32 = parts.next()?.parse().ok()?;
            let minute: u32 = parts.next().unwrap_or("0").parse().ok()?;
            let second: u32 = parts.next().unwrap_or("0").parse().ok()?;
            if parts.next().is_some() {
                return None;
            }
            (hour, minute, second)
        }
        None => (0, 0, 0),
    };
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    Some(DateParts {
        year,
        month,
        day,
        hour,
        minute,
        second,
    })
}

/// Boolean pattern tokens: `trueFalse | yesNo | onOff | oneZero | tF | yN`.
/// Non-Bool values render raw.
fn format_boolean(pattern: &str, value: &Value) -> String {
    let Value::Bool(b) = value else {
        return value_to_string(value);
    };
    let b = *b;
    match pattern {
        "trueFalse" => {
            if b {
                "true"
            } else {
                "false"
            }
        }
        "yesNo" => {
            if b {
                "Yes"
            } else {
                "No"
            }
        }
        "onOff" => {
            if b {
                "On"
            } else {
                "Off"
            }
        }
        "oneZero" => {
            if b {
                "1"
            } else {
                "0"
            }
        }
        "tF" => {
            if b {
                "T"
            } else {
                "F"
            }
        }
        "yN" => {
            if b {
                "Y"
            } else {
                "N"
            }
        }
        _ => return value_to_string(value),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn number_sections_and_flags_render() {
        let format = |pattern: &str, suppress, reverse| FieldFormat {
            kind: FormatKind::Number,
            pattern: pattern.to_string(),
            suppress_if_zero: suppress,
            reverse_sign: reverse,
        };
        assert_eq!(
            apply_format(
                &format("#,##0.00;(#,##0.00)", false, false),
                &json!(-1234.5)
            ),
            "(1,234.50)"
        );
        assert_eq!(
            apply_format(&format("#,##0.00;(#,##0.00)", false, false), &json!(1234.5)),
            "1,234.50"
        );
        assert_eq!(apply_format(&format("0.00", true, false), &json!(0)), "");
        assert_eq!(
            apply_format(&format("0.00", false, true), &json!(12.5)),
            "-12.50"
        );
        assert_eq!(
            apply_format(&format("0.00", false, true), &json!(-12.5)),
            "12.50"
        );
        // Brackets survive the currency prefix inside the section.
        assert_eq!(
            apply_format(
                &format("'$'#,##0.00;('$'#,##0.00)", false, false),
                &json!(-5)
            ),
            "($5.00)"
        );
    }

    #[test]
    fn weekday_tokens_render_english_names() {
        assert_eq!(
            format_value(&json!("2026-03-07"), "dddd").as_deref(),
            Some("Saturday")
        );
        assert_eq!(
            format_value(&json!("2026-03-07"), "ddd dd/MM/yyyy").as_deref(),
            Some("Sat 07/03/2026")
        );
        assert_eq!(
            format_value(&json!("12:34:56"), "HH:mm").as_deref(),
            Some("12:34")
        );
    }

    #[test]
    fn pattern_kind_inference_and_value_dispatch() {
        assert_eq!(infer_format_kind("dd/MM/yyyy"), Some(FormatKind::Date));
        assert_eq!(infer_format_kind("#,##0.00"), Some(FormatKind::Number));
        assert_eq!(infer_format_kind("yesNo"), Some(FormatKind::Boolean));
        assert_eq!(infer_format_kind("not a pattern"), None);
        assert_eq!(
            format_value(&json!(1234.5), "#,##0.00").as_deref(),
            Some("1,234.50")
        );
        assert_eq!(
            format_value(&json!("2026-03-07"), "dd/MM/yyyy").as_deref(),
            Some("07/03/2026")
        );
        assert_eq!(format_value(&json!(true), "yesNo").as_deref(), Some("Yes"));
    }
}
