//! Ring-2 native functions of the conversion / pattern / financial /
//! inspection categories (docs/EXPRESSIONS.md §2.4). Numeric results ride on
//! `Decimal`; absent values are `UNIT`, never invented.

use rhai::Dynamic;
use rust_decimal::{Decimal, MathematicalOps};

use crate::dates::dec_pow;

pub(crate) fn register(engine: &mut rhai::Engine) {
    // ── Type conversion (Crystal "Type Conversion", SSRS Conversion) ──────
    engine.register_fn("c_str", |value: Dynamic| -> String { c_str_text(&value) });
    engine.register_fn("c_str", |value: Dynamic, pattern: &str| -> String {
        format_dynamic(&value, pattern)
    });
    engine.register_fn("to_text", |value: Dynamic| -> String { c_str_text(&value) });
    // `format_value(value, pattern)` is the PR4 lowering target of
    // `ToText`/`CStr` with a pattern: the shared `rpt_core::format` formatter
    // dispatches the value by its type (date string → date, number → number,
    // boolean → boolean). An invalid pattern renders the raw value.
    engine.register_fn("format_value", |value: Dynamic, pattern: &str| -> String {
        format_dynamic(&value, pattern)
    });
    engine.register_fn("c_bool", |value: Dynamic| -> bool { truthy_of(&value) });
    engine.register_fn("to_number", parse_number_dynamic);
    engine.register_fn("c_num", parse_number_dynamic);
    engine.register_fn("c_int", |value: Dynamic| -> Dynamic {
        dec_of(&value)
            .map(|d| dec_dyn(Some(d.trunc())))
            .unwrap_or(Dynamic::UNIT)
    });
    engine.register_fn("c_dbl", parse_number_dynamic);
    engine.register_fn("c_cur", parse_number_dynamic);
    engine.register_fn("val", |text: &str| -> Dynamic { parse_number_text(text) });
    engine.register_fn("numeric_text", |text: &str| -> bool {
        !text.trim().is_empty() && Decimal::from_str_exact(text.trim()).is_ok()
    });
    engine.register_fn("chr", |code: i64| -> String {
        char::from_u32(code.clamp(0, 0x10FFFF) as u32)
            .map(String::from)
            .unwrap_or_default()
    });
    engine.register_fn("asc", |text: &str| -> i64 {
        text.chars().next().map(|c| c as i64).unwrap_or(0)
    });

    // ── Text (SSRS Text beyond ring 1) ─────────────────────────────────────
    engine.register_fn("str_reverse", |text: &str| -> String {
        text.chars().rev().collect()
    });
    engine.register_fn("instr_rev", |haystack: &str, needle: &str| -> i64 {
        if needle.is_empty() {
            return 0;
        }
        haystack.rfind(needle).map(|i| i as i64 + 1).unwrap_or(0)
    });
    engine.register_fn("join_arr", |list: rhai::Array, separator: &str| -> String {
        list.iter()
            .map(c_str_text)
            .collect::<Vec<_>>()
            .join(separator)
    });
    engine.register_fn("space", |count: i64| -> String {
        // Native allocations are not charged against the operation budget:
        // clamp at the sandbox string ceiling (crate::MAX_STRING_SIZE).
        " ".repeat(count.clamp(0, crate::MAX_STRING_SIZE as i64) as usize)
    });
    engine.register_fn("str_comp", |a: &str, b: &str| -> i64 {
        match a.cmp(b) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    });

    // ── Inspection (SSRS Inspection) ───────────────────────────────────────
    engine.register_fn("is_nil", |value: Dynamic| -> bool { value.is_unit() });
    engine.register_fn("is_array", |value: Dynamic| -> bool {
        value.clone().try_cast::<rhai::Array>().is_some()
    });

    // ── Pattern operator (Crystal "Pattern", criteria Like) ───────────────
    engine.register_fn("like_match", |text: &str, pattern: &str| -> bool {
        like_match(text, pattern)
    });

    // ── Financial (Crystal "Financial", SSRS Financial) ───────────────────
    engine.register_fn(
        "fv",
        |rate: Dynamic, nper: i64, pmt: Dynamic, pv: Dynamic, due: bool| -> Dynamic {
            fv(&rate, nper, &pmt, &pv, due)
        },
    );
    engine.register_fn(
        "fv",
        |rate: Dynamic, nper: i64, pmt: Dynamic, pv: Dynamic| -> Dynamic {
            fv(&rate, nper, &pmt, &pv, false)
        },
    );
    engine.register_fn("fv", |rate: Dynamic, nper: i64, pmt: Dynamic| -> Dynamic {
        fv(&rate, nper, &pmt, &Dynamic::UNIT, false)
    });
    engine.register_fn(
        "pv",
        |rate: Dynamic, nper: i64, pmt: Dynamic, fv: Dynamic, due: bool| -> Dynamic {
            pv(&rate, nper, &pmt, &fv, due)
        },
    );
    engine.register_fn(
        "pv",
        |rate: Dynamic, nper: i64, pmt: Dynamic, fv: Dynamic| -> Dynamic {
            pv(&rate, nper, &pmt, &fv, false)
        },
    );
    engine.register_fn("pv", |rate: Dynamic, nper: i64, pmt: Dynamic| -> Dynamic {
        pv(&rate, nper, &pmt, &Dynamic::UNIT, false)
    });
    engine.register_fn(
        "pmt",
        |rate: Dynamic, nper: i64, principal: Dynamic, fv: Dynamic, due: bool| -> Dynamic {
            pmt(&rate, nper, &principal, &fv, due)
        },
    );
    engine.register_fn(
        "pmt",
        |rate: Dynamic, nper: i64, principal: Dynamic, fv: Dynamic| -> Dynamic {
            pmt(&rate, nper, &principal, &fv, false)
        },
    );
    engine.register_fn(
        "pmt",
        |rate: Dynamic, nper: i64, principal: Dynamic| -> Dynamic {
            pmt(&rate, nper, &principal, &Dynamic::UNIT, false)
        },
    );
    engine.register_fn(
        "n_per",
        |rate: Dynamic, pmt: Dynamic, principal: Dynamic, fv: Dynamic, due: bool| -> Dynamic {
            n_per(&rate, &pmt, &principal, &fv, due)
        },
    );
    engine.register_fn(
        "n_per",
        |rate: Dynamic, pmt: Dynamic, principal: Dynamic| -> Dynamic {
            n_per(&rate, &pmt, &principal, &Dynamic::UNIT, false)
        },
    );
    engine.register_fn(
        "sln",
        |cost: Dynamic, salvage: Dynamic, life: i64| -> Dynamic { sln(&cost, &salvage, life) },
    );
    engine.register_fn(
        "syd",
        |cost: Dynamic, salvage: Dynamic, life: i64, period: i64| -> Dynamic {
            syd(&cost, &salvage, life, period)
        },
    );
    engine.register_fn(
        "ddb",
        |cost: Dynamic, salvage: Dynamic, life: i64, period: i64| -> Dynamic {
            ddb(&cost, &salvage, life, period)
        },
    );
    engine.register_fn("npv", |rate: Dynamic, values: rhai::Array| -> Dynamic {
        npv(&rate, &values)
    });
}

fn dec_of(value: &Dynamic) -> Option<Decimal> {
    if let Ok(decimal) = value.as_decimal() {
        return Some(decimal);
    }
    if let Ok(int) = value.as_int() {
        return Some(Decimal::from(int));
    }
    if let Some(text) = value.clone().try_cast::<String>() {
        return Decimal::from_str_exact(text.trim()).ok();
    }
    None
}

fn dec_dyn(value: Option<Decimal>) -> Dynamic {
    match value.and_then(|d| crate::json_number(&d.to_string())) {
        Some(number) => crate::number_to_dynamic(&number),
        None => Dynamic::UNIT,
    }
}

fn truthy_of(value: &Dynamic) -> bool {
    match value.as_bool() {
        Ok(b) => b,
        Err(_) => match dec_of(value) {
            Some(d) => !d.is_zero(),
            None => match value.clone().try_cast::<String>() {
                Some(text) => !text.is_empty(),
                None => !value.is_unit(),
            },
        },
    }
}

fn c_str_text(value: &Dynamic) -> String {
    match crate::dynamic_to_json(value) {
        serde_json::Value::String(text) => text,
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// `format_value` / patterned `CStr`: the shared formatter over the Dynamic's
/// JSON projection. An invalid pattern renders the raw value — the importer
/// never lowers an invalid literal pattern (it stays an `Open` row instead).
fn format_dynamic(value: &Dynamic, pattern: &str) -> String {
    let json = crate::dynamic_to_json(value);
    rpt_core::format::format_value(&json, pattern)
        .unwrap_or_else(|| rpt_core::format::value_to_string(&json))
}

fn parse_number_text(text: &str) -> Dynamic {
    let cleaned = text.trim();
    if cleaned.is_empty() {
        return Dynamic::UNIT;
    }
    Decimal::from_str_exact(cleaned)
        .ok()
        .map(|d| dec_dyn(Some(d)))
        .unwrap_or(Dynamic::UNIT)
}

fn parse_number_dynamic(value: Dynamic) -> Dynamic {
    if let Some(decimal) = dec_of(&value) {
        return dec_dyn(Some(decimal));
    }
    if let Ok(text) = value.as_immutable_string_ref() {
        return parse_number_text(&text);
    }
    Dynamic::UNIT
}

/// Crystal/VB `Like`: `*` any run, `?` one char, `[...]` one of a set/range.
/// Iterative with star-backtracking: no recursion (a crafted pattern or a long
/// text cannot blow the host stack) and the worst case is O(text × pattern),
/// not the exponential backtracking of the naive recursive form.
pub fn like_match(text: &str, pattern: &str) -> bool {
    let t: Vec<char> = text.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    let (mut ti, mut pi) = (0_usize, 0_usize);
    // The most recent `*`: the pattern index just after it, and the first text
    // index it may cover. Backtracking lets it cover one more character.
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if p.get(pi) == Some(&'*') {
            star = Some((pi + 1, ti));
            pi += 1;
        } else if let Some((true, next)) = match_token(&p, pi, t[ti]) {
            ti += 1;
            pi = next;
        } else if let Some((after_star, covered)) = star {
            ti = covered + 1;
            star = Some((after_star, covered + 1));
            pi = after_star;
        } else {
            return false;
        }
    }
    while p.get(pi) == Some(&'*') {
        pi += 1;
    }
    pi == p.len()
}

/// Match one pattern token (`?`, `[...]`, or a literal) at `pi` against `ch`:
/// `Some((matched, next_pi))`, or `None` when the pattern is exhausted.
fn match_token(p: &[char], pi: usize, ch: char) -> Option<(bool, usize)> {
    match p.get(pi) {
        None => None,
        Some('?') => Some((true, pi + 1)),
        Some('[') => {
            let Some(close) = p[pi + 1..].iter().position(|c| *c == ']') else {
                // An unterminated `[` is a literal.
                return Some((ch == '[', pi + 1));
            };
            let set = &p[pi + 1..pi + 1 + close];
            let hit = set.iter().enumerate().any(|(i, c)| {
                if *c == '-' && i > 0 && i + 1 < set.len() {
                    ch >= set[i - 1] && ch <= set[i + 1]
                } else {
                    ch == *c
                }
            });
            Some((hit, pi + close + 2))
        }
        Some(c) => Some((ch == *c, pi + 1)),
    }
}

// ── Financial formulas (on Decimal; non-integer periods → no value) ────────

fn fv(rate: &Dynamic, nper: i64, pmt: &Dynamic, pv: &Dynamic, due: bool) -> Dynamic {
    let (Some(rate), Some(pmt)) = (dec_of(rate), dec_of(pmt)) else {
        return Dynamic::UNIT;
    };
    let pv = dec_of(pv).unwrap_or(Decimal::ZERO);
    let Some(pow) = dec_pow(Decimal::ONE + rate, nper) else {
        return Dynamic::UNIT;
    };
    let annuity = if rate.is_zero() {
        Decimal::from(nper)
    } else {
        let base = (pow - Decimal::ONE) / rate;
        if due {
            base * (Decimal::ONE + rate)
        } else {
            base
        }
    };
    dec_dyn(Some(-(pmt * annuity + pv * pow)))
}

fn pv(rate: &Dynamic, nper: i64, pmt: &Dynamic, fv: &Dynamic, due: bool) -> Dynamic {
    let (Some(rate), Some(pmt)) = (dec_of(rate), dec_of(pmt)) else {
        return Dynamic::UNIT;
    };
    let fv = dec_of(fv).unwrap_or(Decimal::ZERO);
    let Some(pow) = dec_pow(Decimal::ONE + rate, nper) else {
        return Dynamic::UNIT;
    };
    let annuity = if rate.is_zero() {
        Decimal::from(nper)
    } else {
        let base = (Decimal::ONE - Decimal::ONE / pow) / rate;
        if due {
            base * (Decimal::ONE + rate)
        } else {
            base
        }
    };
    dec_dyn(Some(-(pmt * annuity + fv / pow)))
}

fn pmt(rate: &Dynamic, nper: i64, principal: &Dynamic, fv: &Dynamic, due: bool) -> Dynamic {
    let (Some(rate), Some(principal)) = (dec_of(rate), dec_of(principal)) else {
        return Dynamic::UNIT;
    };
    let fv = dec_of(fv).unwrap_or(Decimal::ZERO);
    if nper == 0 {
        return Dynamic::UNIT;
    }
    if rate.is_zero() {
        return dec_dyn(Some(-(principal + fv) / Decimal::from(nper)));
    }
    let Some(pow) = dec_pow(Decimal::ONE + rate, nper) else {
        return Dynamic::UNIT;
    };
    let factor = if due {
        (Decimal::ONE + rate) * (Decimal::ONE - Decimal::ONE / pow) / rate
    } else {
        (Decimal::ONE - Decimal::ONE / pow) / rate
    };
    dec_dyn(Some(-(principal * pow + fv) / factor))
}

fn n_per(rate: &Dynamic, pmt: &Dynamic, principal: &Dynamic, fv: &Dynamic, due: bool) -> Dynamic {
    let _ = due;
    let (Some(rate), Some(pmt), Some(principal)) = (dec_of(rate), dec_of(pmt), dec_of(principal))
    else {
        return Dynamic::UNIT;
    };
    let fv = dec_of(fv).unwrap_or(Decimal::ZERO);
    if rate.is_zero() {
        if pmt.is_zero() {
            return Dynamic::UNIT;
        }
        return dec_dyn(Some(-(principal + fv) / pmt));
    }
    let target = pmt / rate - fv;
    let base = pmt / rate + principal;
    if base.is_zero() || target.is_zero() {
        return Dynamic::UNIT;
    }
    let ratio = target / base;
    if ratio <= Decimal::ZERO {
        return Dynamic::UNIT;
    }
    let ln_ratio = ratio.ln();
    let ln_base = (Decimal::ONE + rate).ln();
    if ln_base.is_zero() {
        return Dynamic::UNIT;
    }
    dec_dyn(Some((ln_ratio / ln_base).trunc()))
}

fn sln(cost: &Dynamic, salvage: &Dynamic, life: i64) -> Dynamic {
    match (dec_of(cost), dec_of(salvage)) {
        (Some(cost), Some(salvage)) if life > 0 => {
            dec_dyn(Some((cost - salvage) / Decimal::from(life)))
        }
        _ => Dynamic::UNIT,
    }
}

fn syd(cost: &Dynamic, salvage: &Dynamic, life: i64, period: i64) -> Dynamic {
    match (dec_of(cost), dec_of(salvage)) {
        (Some(cost), Some(salvage)) if life > 0 && period > 0 && period <= life => {
            let remaining = Decimal::from(life - period + 1);
            let total = Decimal::from(life * (life + 1) / 2);
            dec_dyn(Some(remaining * (cost - salvage) / total))
        }
        _ => Dynamic::UNIT,
    }
}

fn ddb(cost: &Dynamic, salvage: &Dynamic, life: i64, period: i64) -> Dynamic {
    let (Some(cost), Some(salvage)) = (dec_of(cost), dec_of(salvage)) else {
        return Dynamic::UNIT;
    };
    if life <= 0 || period <= 0 || period > life {
        return Dynamic::UNIT;
    }
    let factor = Decimal::TWO / Decimal::from(life);
    let mut book = cost;
    let mut total = Decimal::ZERO;
    for _ in 0..period {
        let mut charge = book * factor;
        if book - charge < salvage {
            charge = book - salvage;
        }
        if charge < Decimal::ZERO {
            charge = Decimal::ZERO;
        }
        total += charge;
        book -= charge;
    }
    dec_dyn(Some(total))
}

fn npv(rate: &Dynamic, values: &rhai::Array) -> Dynamic {
    let Some(rate) = dec_of(rate) else {
        return Dynamic::UNIT;
    };
    let mut total = Decimal::ZERO;
    for (index, value) in values.iter().enumerate() {
        let Some(value) = dec_of(value) else {
            continue;
        };
        let Some(pow) = dec_pow(Decimal::ONE + rate, index as i64 + 1) else {
            return Dynamic::UNIT;
        };
        total += value / pow;
    }
    dec_dyn(Some(total))
}

#[cfg(test)]
mod tests {
    use crate::fns::like_match;
    use crate::{Cursor, ExprEngine};
    use serde_json::json;

    fn eval(source: &str) -> serde_json::Value {
        let cursor = Cursor::new(&json!({}));
        ExprEngine::new()
            .eval_source(source, &cursor)
            .unwrap_or_else(|e| panic!("eval failed for {source:?}: {e}"))
    }

    #[test]
    fn calendar_aliases_evaluate() {
        assert_eq!(eval("year(c_date(\"2024-01-15\"))"), json!(2024));
        assert_eq!(eval("month(c_date(\"2024-01-15\"))"), json!(1));
        assert_eq!(eval("day(c_date(\"2024-01-15\"))"), json!(15));
        assert_eq!(
            eval("to_string(date_add(\"d\", 10, c_date(\"2024-01-15\")))"),
            json!("2024-01-25")
        );
        assert_eq!(
            eval("date_diff(\"m\", c_date(\"2024-01-01\"), c_date(\"2024-04-01\"))"),
            json!(3)
        );
        assert_eq!(eval("hour(c_datetime(\"2024-01-15 10:30:00\"))"), json!(10));
        assert_eq!(eval("weekday(c_date(\"2024-01-07\"))"), json!(1));
    }

    #[test]
    fn conversion_and_pattern_aliases_evaluate() {
        assert_eq!(eval("c_str(19.99)"), json!("19.99"));
        assert_eq!(eval("c_num(\"12.5\")"), json!(12.5));
        assert_eq!(eval("c_bool(\"\")"), json!(false));
        assert_eq!(eval("c_bool(1)"), json!(true));
        assert_eq!(eval("numeric_text(\"123\")"), json!(true));
        assert_eq!(eval("numeric_text(\"x1\")"), json!(false));
        assert_eq!(eval("asc(\"A\")"), json!(65));
        assert_eq!(eval("chr(66)"), json!("B"));
        assert_eq!(eval("str_reverse(\"abc\")"), json!("cba"));
        assert_eq!(eval("like_match(\"hello\", \"h*\")"), json!(true));
        assert_eq!(eval("like_match(\"hello\", \"h[aeiou]llo\")"), json!(true));
        assert_eq!(eval("like_match(\"hello\", \"h[0-9]llo\")"), json!(false));
    }

    #[test]
    fn like_match_survives_pathological_inputs() {
        // No recursion: long texts and star-heavy patterns cannot blow the
        // stack, and the worst case is O(text × pattern).
        let long = "a".repeat(50_000);
        assert!(like_match(&long, "*a*a*a*"));
        assert!(!like_match(&long, "*b"));
        assert!(like_match("", "*"));
        assert!(!like_match("", "**?*"));
        assert!(like_match("x[", "x["));
        assert!(like_match("axbyc", "a*b?c"));
    }

    #[test]
    fn financial_aliases_evaluate() {
        assert_eq!(eval("sln(1000, 100, 5)"), json!(180));
        assert_eq!(eval("syd(1000, 100, 5, 1)"), json!(300));
        assert_eq!(eval("fv(0, 3, -100)"), json!(300));
        assert_eq!(eval("pmt(0, 12, -1200)"), json!(100));
    }

    #[test]
    fn cursor_field_param_total_previous() {
        let data = json!({
            "Command": { "name": " Ada ", "Amount": 19.99 },
            "?Title": "Invoice",
        });
        let mut engine = ExprEngine::new();
        let cursor = Cursor::new(&data);
        cursor.with_scopes(vec![(
            "Command".to_string(),
            std::rc::Rc::new(json!({ "name": " Ada " })),
        )]);

        let eval_cursor = cursor.clone();
        assert_eq!(
            engine
                .eval_source(
                    "{ let __t = field(\"Command.name\"); __t.trim(); __t }",
                    &eval_cursor
                )
                .unwrap(),
            json!("Ada")
        );
        let eval_cursor = cursor.clone();
        assert_eq!(
            engine
                .eval_source("param(\"Title\")", &eval_cursor)
                .unwrap(),
            json!("Invoice")
        );
        // A missing field resolves to no value, never an invented one.
        let eval_cursor = cursor.clone();
        assert!(
            engine
                .eval_source("field(\"Command.missing\")", &eval_cursor)
                .unwrap()
                .is_null()
        );
    }
}
