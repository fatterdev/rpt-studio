//! Calendar module (docs/EXPRESSIONS.md §2.1): chrono-backed native functions
//! for the Calendar aliases of every source family (Crystal "Date and Time" /
//! "Date Ranges", VB `DateAdd`/`DateDiff`/`CDate`, Jasper date functions, .NET
//! date functions of FRX/MRT/REPX). Dates are custom types on the engine with
//! registered comparisons and `to_string`.

use chrono::{Datelike, Months, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use rhai::Dynamic;
use rust_decimal::Decimal;

pub type Date = NaiveDate;
pub type DateTime = NaiveDateTime;

/// Parse an ISO date or date-time text (`2024-01-15`, `2024-01-15T10:30:00`,
/// `2024-01-15 10:30:00`); a time-only text is rejected (engine error).
pub fn parse_datetime(text: &str) -> Result<(Option<NaiveDate>, Option<NaiveDateTime>), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("empty date text".to_string());
    }
    let (day, time) = match text.find(['T', ' ']) {
        Some(index) => (&text[..index], Some(text[index + 1..].trim())),
        None => (text, None),
    };
    let date = NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map_err(|_| format!("unparseable date {text:?} (expected ISO YYYY-MM-DD)"))?;
    match time {
        None => Ok((Some(date), None)),
        Some(time) => {
            let parsed = NaiveTime::parse_from_str(time, "%H:%M:%S")
                .or_else(|_| NaiveTime::parse_from_str(time, "%H:%M"))
                .map_err(|_| format!("unparseable time in {text:?}"))?;
            Ok((None, Some(NaiveDateTime::new(date, parsed))))
        }
    }
}

fn as_datetime(value: &Dynamic) -> Result<NaiveDateTime, String> {
    if let Some(datetime) = value.clone().try_cast::<NaiveDateTime>() {
        return Ok(datetime);
    }
    if let Some(date) = value.clone().try_cast::<NaiveDate>() {
        return Ok(NaiveDateTime::new(date, NaiveTime::MIN));
    }
    if let Some(text) = value.clone().try_cast::<String>() {
        match parse_datetime(&text) {
            Ok((Some(date), None)) => return Ok(NaiveDateTime::new(date, NaiveTime::MIN)),
            Ok((_, Some(dt))) => return Ok(dt),
            Ok((None, None)) | Err(_) => {}
        }
    }
    Err("expected a date or date-time".to_string())
}

fn as_date(value: &Dynamic) -> Result<NaiveDate, String> {
    if let Some(date) = value.clone().try_cast::<NaiveDate>() {
        return Ok(date);
    }
    as_datetime(value).map(|dt| dt.date())
}

pub(crate) fn register(engine: &mut rhai::Engine) {
    engine.register_type_with_name::<NaiveDate>("Date");
    engine.register_type_with_name::<NaiveDateTime>("DateTime");
    engine.register_type_with_name::<NaiveTime>("Time");
    register_comparisons::<NaiveDate>(engine);
    register_comparisons::<NaiveDateTime>(engine);
    engine.register_fn("to_string", |d: NaiveDate| d.to_string());
    engine.register_fn("to_debug", |d: NaiveDate| d.to_string());
    engine.register_fn("to_string", |d: NaiveDateTime| d.to_string());
    engine.register_fn("to_debug", |d: NaiveDateTime| d.to_string());
    engine.register_fn("to_string", |t: NaiveTime| t.to_string());
    engine.register_fn("to_debug", |t: NaiveTime| t.to_string());

    engine.register_fn("date_serial", |y: i64, m: i64, d: i64| -> Dynamic {
        match NaiveDate::from_ymd_opt(y as i32, m as u32, d as u32) {
            Some(date) => Dynamic::from(date),
            None => Dynamic::UNIT,
        }
    });
    engine.register_fn("time_serial", |h: i64, m: i64, s: i64| -> Dynamic {
        match NaiveTime::from_hms_opt(
            h.rem_euclid(24) as u32,
            m.rem_euclid(60) as u32,
            s.rem_euclid(60) as u32,
        ) {
            Some(time) => Dynamic::from(time),
            None => Dynamic::UNIT,
        }
    });
    engine.register_fn(
        "datetime_serial",
        |y: i64, m: i64, d: i64, h: i64, mi: i64, s: i64| -> Dynamic {
            match (
                NaiveDate::from_ymd_opt(y as i32, m as u32, d as u32),
                NaiveTime::from_hms_opt(h as u32, mi as u32, s as u32),
            ) {
                (Some(date), Some(time)) => Dynamic::from(NaiveDateTime::new(date, time)),
                _ => Dynamic::UNIT,
            }
        },
    );
    engine.register_fn("c_date", |text: &str| -> Dynamic {
        match parse_datetime(text) {
            Ok((Some(date), _)) => Dynamic::from(date),
            Ok((_, Some(dt))) => Dynamic::from(dt.date()),
            Ok((None, None)) => Dynamic::UNIT,
            Err(_) => Dynamic::UNIT,
        }
    });
    engine.register_fn("c_datetime", |text: &str| -> Dynamic {
        match parse_datetime(text) {
            Ok((Some(date), None)) => Dynamic::from(NaiveDateTime::new(date, NaiveTime::MIN)),
            Ok((_, Some(dt))) => Dynamic::from(dt),
            Ok((None, None)) => Dynamic::UNIT,
            Err(_) => Dynamic::UNIT,
        }
    });
    engine.register_fn("c_time", |text: &str| -> Dynamic {
        match parse_datetime(text) {
            Ok((_, Some(dt))) => Dynamic::from(dt.time()),
            Ok((Some(_date), None)) => Dynamic::from(NaiveTime::MIN),
            Ok((None, None)) => Dynamic::UNIT,
            Err(_) => Dynamic::UNIT,
        }
    });
    // Wall clock (UTC — chrono has no `clock` feature here, see the workspace
    // Cargo.toml): an unreadable clock yields no value, never an invented
    // epoch. Scripts that call these aliases read the host clock — renders
    // using them are not byte-deterministic by construction (docs/RUNTIME.md).
    engine.register_fn("now", || -> Dynamic {
        utc_now().map(Dynamic::from).unwrap_or(Dynamic::UNIT)
    });
    engine.register_fn("today", || -> Dynamic {
        utc_now()
            .map(|dt| Dynamic::from(dt.date()))
            .unwrap_or(Dynamic::UNIT)
    });
    engine.register_fn("date_now", || -> Dynamic {
        utc_now().map(Dynamic::from).unwrap_or(Dynamic::UNIT)
    });

    for name in ["year", "month", "day"] {
        let picker: fn(NaiveDate) -> i64 = match name {
            "year" => |d| d.year() as i64,
            "month" => |d| d.month() as i64,
            _ => |d| d.day() as i64,
        };
        engine.register_fn(name, picker);
        let picker_dt: fn(NaiveDateTime) -> i64 = match name {
            "year" => |d| d.year() as i64,
            "month" => |d| d.month() as i64,
            _ => |d| d.day() as i64,
        };
        engine.register_fn(name, picker_dt);
    }
    for name in ["hour", "minute", "second"] {
        let picker: fn(NaiveDateTime) -> i64 = match name {
            "hour" => |d| d.hour() as i64,
            "minute" => |d| d.minute() as i64,
            _ => |d| d.second() as i64,
        };
        engine.register_fn(name, picker);
    }
    engine.register_fn("weekday", |d: NaiveDate| -> i64 {
        d.weekday().num_days_from_sunday() as i64 + 1
    });
    engine.register_fn("weekday", |d: NaiveDateTime| -> i64 {
        d.weekday().num_days_from_sunday() as i64 + 1
    });

    engine.register_fn(
        "date_add",
        |interval: &str, n: i64, value: Dynamic| -> Dynamic {
            match date_add(interval, n, &value) {
                Ok(added) => added,
                Err(_) => Dynamic::UNIT,
            }
        },
    );
    engine.register_fn(
        "date_diff",
        |interval: &str, a: Dynamic, b: Dynamic| -> Dynamic {
            match (as_datetime(&a), as_datetime(&b)) {
                (Ok(a), Ok(b)) => Dynamic::from(date_diff(interval, a, b)),
                _ => Dynamic::UNIT,
            }
        },
    );
    engine.register_fn("e_date", |value: Dynamic, months: i64| -> Dynamic {
        match as_date(&value) {
            Ok(date) => match add_months(date, months) {
                Some(shifted) => Dynamic::from(shifted),
                None => Dynamic::UNIT,
            },
            Err(_) => Dynamic::UNIT,
        }
    });
    engine.register_fn("network_days", |a: Dynamic, b: Dynamic| -> Dynamic {
        match (as_date(&a), as_date(&b)) {
            (Ok(a), Ok(b)) => Dynamic::from(network_days(a, b)),
            _ => Dynamic::UNIT,
        }
    });
    engine.register_fn(
        "date_in_range",
        |value: Dynamic, from: Dynamic, to: Dynamic| -> bool {
            match (as_datetime(&value), as_datetime(&from), as_datetime(&to)) {
                (Ok(v), Ok(from), Ok(to)) => v >= from && v <= to,
                _ => false,
            }
        },
    );
}

fn register_comparisons<T: 'static + Clone + PartialOrd>(engine: &mut rhai::Engine) {
    engine.register_fn("==", |a: T, b: T| a == b);
    engine.register_fn("!=", |a: T, b: T| a != b);
    engine.register_fn("<", |a: T, b: T| a < b);
    engine.register_fn(">", |a: T, b: T| a > b);
    engine.register_fn("<=", |a: T, b: T| a <= b);
    engine.register_fn(">=", |a: T, b: T| a >= b);
}

/// Wall-clock now, UTC (`chrono` runs without the `clock` feature: the wasm
/// targets have no local-time zone database — the runtime never pretends a
/// local time it cannot know).
fn utc_now() -> Option<NaiveDateTime> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    chrono::DateTime::from_timestamp(secs, 0).map(|dt| dt.naive_utc())
}

fn add_months(date: NaiveDate, months: i64) -> Option<NaiveDate> {
    if months >= 0 {
        date.checked_add_months(Months::new(months as u32))
    } else {
        date.checked_sub_months(Months::new(months.unsigned_abs() as u32))
    }
}

fn date_add(interval: &str, n: i64, value: &Dynamic) -> Result<Dynamic, String> {
    let interval = interval.trim().to_ascii_lowercase();
    match interval.as_str() {
        "yyyy" | "q" | "m" => {
            let date = as_date(value)?;
            let months = match interval.as_str() {
                "yyyy" => n,
                "q" => n * 3,
                _ => n,
            };
            match add_months(date, months) {
                Some(shifted) => Ok(Dynamic::from(shifted)),
                None => Err("date out of range".to_string()),
            }
        }
        "d" | "y-day" => {
            let date = as_date(value)?;
            add_days(date, n).map(Dynamic::from)
        }
        "w" | "ww" => {
            let date = as_date(value)?;
            add_days(date, n * 7).map(Dynamic::from)
        }
        "h" | "n" | "s" => {
            let dt = as_datetime(value)?;
            let delta = chrono::Duration::seconds(match interval.as_str() {
                "h" => n * 3600,
                "n" => n * 60,
                _ => n,
            });
            Ok(Dynamic::from(dt + delta))
        }
        other => Err(format!("unknown DateAdd interval {other:?}")),
    }
}

fn add_days(date: NaiveDate, days: i64) -> Result<NaiveDate, String> {
    date.checked_add_signed(chrono::Duration::days(days))
        .ok_or_else(|| "date out of range".to_string())
}

/// Boundary count of `interval` between two date-times (VB/Crystal semantics:
/// the count of interval boundaries crossed, a..b inclusive of the boundary).
fn date_diff(interval: &str, a: NaiveDateTime, b: NaiveDateTime) -> i64 {
    let interval = interval.trim().to_ascii_lowercase();
    match interval.as_str() {
        "yyyy" | "y" => b.year() as i64 - a.year() as i64,
        "q" => {
            let quarter = |d: NaiveDateTime| (d.year() as i64) * 4 + ((d.month() as i64 - 1) / 3);
            quarter(b) - quarter(a)
        }
        "m" => (b.year() as i64 - a.year() as i64) * 12 + (b.month() as i64 - a.month() as i64),
        "w" | "ww" => {
            let week = |d: NaiveDateTime| d.num_days_from_ce() as i64 / 7;
            week(b) - week(a)
        }
        "h" => (b.and_utc().timestamp() - a.and_utc().timestamp()) / 3600,
        "n" => (b.and_utc().timestamp() - a.and_utc().timestamp()) / 60,
        "s" => b.and_utc().timestamp() - a.and_utc().timestamp(),
        // Default: days (the Crystal `d` interval).
        _ => b.num_days_from_ce() as i64 - a.num_days_from_ce() as i64,
    }
}

/// Working days between two dates, both ends inclusive, Sat/Sun excluded.
/// Arithmetic (whole weeks × 5 plus a remainder scan of at most 6 days): no
/// per-day loop, so native evaluation stays bounded regardless of the range.
fn network_days(a: NaiveDate, b: NaiveDate) -> i64 {
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    let days = (end - start).num_days() + 1;
    let (weeks, rem) = (days / 7, days % 7);
    let mut count = weeks * 5;
    let mut weekday = start.weekday().number_from_monday();
    for _ in 0..rem {
        if weekday <= 5 {
            count += 1;
        }
        weekday = weekday % 7 + 1;
    }
    count
}

/// Financial helpers (docs/EXPRESSIONS.md §2.4) shared with `fns.rs`.
pub(crate) fn dec_pow(base: Decimal, exponent: i64) -> Option<Decimal> {
    if exponent < 0 {
        return None;
    }
    let mut result = Decimal::ONE;
    let mut base = base;
    let mut exponent = exponent as u64;
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = result.checked_mul(base)?;
        }
        exponent >>= 1;
        if exponent > 0 {
            base = base.checked_mul(base)?;
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iso_dates_and_datetimes() {
        assert_eq!(
            parse_datetime("2024-01-15").unwrap(),
            (Some(NaiveDate::from_ymd_opt(2024, 1, 15).unwrap()), None)
        );
        let (_, dt) = parse_datetime("2024-01-15 10:30:00").unwrap();
        let dt = dt.unwrap();
        assert_eq!(dt.date(), NaiveDate::from_ymd_opt(2024, 1, 15).unwrap());
        assert_eq!(dt.hour(), 10);
        assert!(parse_datetime("not a date").is_err());
    }

    #[test]
    fn date_diff_counts_boundaries() {
        let a = NaiveDate::from_ymd_opt(2024, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let b = NaiveDate::from_ymd_opt(2024, 4, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        assert_eq!(date_diff("m", a, b), 3);
        assert_eq!(date_diff("q", a, b), 1);
        assert_eq!(date_diff("d", a, b), 91);
    }

    #[test]
    fn network_days_excludes_weekends() {
        let a = NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        let b = NaiveDate::from_ymd_opt(2024, 1, 5).unwrap();
        assert_eq!(network_days(a, b), 5);
    }
}
