//! Source display-format translation into the closed WP6 token grammar
//! (docs/FORMAT.md §Formatting).
//!
//! A source pattern either maps **exactly** to a canonical token of
//! `rpt_core::check_format_pattern` or it does not translate: the caller then
//! emits the honest `Open` ledger row (`loss.format.patterns`) and no format
//! is attached — the raw value stays visible. No approximation, ever.

use rpt_core::{FieldFormat, FormatKind, check_format_pattern};

/// Translates a numeric format string from any source dialect (.NET standard
/// `N`/`F`/`P` specifiers, .NET custom `#,##0.00` cores, Java
/// `DecimalFormat`/BIRT cores). `None` = unknown token.
pub fn translate_number(raw: &str) -> Option<FieldFormat> {
    let s = raw.trim();
    if s.is_empty() || s.contains(';') || s.contains('E') || s.contains('e') {
        return None;
    }
    // .NET standard numeric specifiers (only when the tail is a precision or
    // empty); everything else falls through to the custom core.
    let mut chars = s.chars();
    let first = chars.next();
    let rest: String = chars.collect();
    let precision = rest.parse::<usize>().ok();
    let standard = match (first, rest.as_str()) {
        (Some('N' | 'n'), r) if r.is_empty() || precision.is_some() => Some(format!(
            "#,##0.{decimals}",
            decimals = "0".repeat(precision.unwrap_or(2))
        )),
        (Some('F' | 'f'), r) if r.is_empty() || precision.is_some() => Some(format!(
            "0{decimals}",
            decimals = match precision.unwrap_or(2) {
                0 => String::new(),
                n => format!(".{}", "0".repeat(n)),
            }
        )),
        (Some('P' | 'p'), r) if r.is_empty() || precision.is_some() => {
            match precision.unwrap_or(2) {
                0 => Some("#,##0%".to_string()),
                n => Some(format!("#,##0.{}%", "0".repeat(n))),
            }
        }
        // Currency/locale-dependent specifiers never translate.
        (Some('C' | 'c' | 'D' | 'd' | 'G' | 'g'), _) => None,
        _ => None,
    };
    let pattern = match standard {
        Some(pattern) => pattern,
        // Not a standard specifier: the custom core (also the Java/BIRT shape).
        None => return checked(FormatKind::Number, s.to_string()),
    };
    checked(FormatKind::Number, pattern)
}

/// Translates a date/time format string (Java `SimpleDateFormat`, .NET custom
/// date letters share the accepted subset). `None` = unknown token.
pub fn translate_date(raw: &str) -> Option<FieldFormat> {
    checked(FormatKind::Date, raw.trim().to_string())
}

/// .NET entry point: the single-letter standard date/time specifiers
/// (`d`/`D`/`t`/`T`/`f`/`F`/`g`/`G`) resolve from the host locale, so they
/// never translate (the caller keeps the honest `Open` row); custom cores and
/// letter-based patterns do.
pub fn translate_dotnet(raw: &str) -> Option<FieldFormat> {
    let s = raw.trim();
    if s.len() == 1
        && matches!(
            s,
            "d" | "D"
                | "t"
                | "T"
                | "f"
                | "F"
                | "g"
                | "G"
                | "m"
                | "M"
                | "y"
                | "Y"
                | "r"
                | "R"
                | "s"
                | "u"
                | "o"
                | "O"
        )
    {
        return None;
    }
    translate(raw)
}

/// Classifies and translates a source pattern without a declared kind: a pure
/// date-letter grammar reads as a date, anything else attempts the numeric
/// grammar.
pub fn translate(raw: &str) -> Option<FieldFormat> {
    if let Some(format) = translate_date(raw) {
        return Some(format);
    }
    translate_number(raw)
}

fn checked(kind: FormatKind, pattern: String) -> Option<FieldFormat> {
    check_format_pattern(kind, &pattern)
        .ok()
        .map(|_| FieldFormat { kind, pattern })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_translate() {
        println!("#,##0.00 => {:?}", translate("#,##0.00"));
        println!("N2 => {:?}", translate_number("N2"));
        println!("F0 => {:?}", translate_number("F0"));
    }

    #[test]
    fn dotnet_standard_specifiers_translate() {
        assert_eq!(translate_number("N2").unwrap().pattern, "#,##0.00");
        assert_eq!(translate_number("F0").unwrap().pattern, "0");
        assert_eq!(translate_number("P0").unwrap().pattern, "#,##0%");
        assert!(translate_number("C2").is_none());
        assert!(translate_number("G").is_none());
    }

    #[test]
    fn custom_cores_and_date_letters_translate() {
        assert_eq!(translate("#,##0.00").unwrap().pattern, "#,##0.00");
        assert!(translate("0.0#").is_none());
        assert_eq!(
            translate("dd/MM/yyyy").unwrap(),
            FieldFormat {
                kind: FormatKind::Date,
                pattern: "dd/MM/yyyy".to_string()
            }
        );
        assert!(translate("yyyy-MM-dd HH:mm").is_some());
        assert!(translate_dotnet("d").is_none());
        assert!(translate_dotnet("N2").is_some());
        assert!(translate_dotnet("MM/dd/yyyy").is_some());
        assert!(translate("tt").is_none());
    }
}
