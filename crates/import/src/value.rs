//! Numbers and dates as a person writes them in a file: a decimal point or comma, thousands
//! groups, ISO and German dates. No locale: the caller says which decimal separator the file
//! uses.

use crate::Decimal;

/// Tokens that stand for "no value" in a column of numbers.
pub fn is_missing_token(t: &str) -> bool {
    let t = t.trim();
    t.is_empty()
        || ["nan", "na", "n/a", "#n/a", "--", "-", "null", "none"]
            .iter()
            .any(|m| t.eq_ignore_ascii_case(m))
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `1.234.567` or `1,234,567`: a group of one to three digits, then groups of exactly three.
fn grouped(int: &str, sep: char) -> bool {
    let mut parts = int.split(sep);
    let Some(first) = parts.next() else {
        return false;
    };
    if !(1..=3).contains(&first.len()) || !all_digits(first) {
        return false;
    }
    let mut n = 0;
    for p in parts {
        if p.len() != 3 || !all_digits(p) {
            return false;
        }
        n += 1;
    }
    n > 0
}

/// A number in the file's decimal form. `None` for anything else: words, `inf`, `nan`, a second
/// separator, a value that is not finite.
pub fn parse_number(token: &str, decimal: Decimal) -> Option<f64> {
    let t = token.trim();
    let (sign, body) = match t.as_bytes().first()? {
        b'-' => ("-", &t[1..]),
        b'+' => ("", &t[1..]),
        _ => ("", t),
    };
    let first = *body.as_bytes().first()?;
    if !(first.is_ascii_digit() || first == b'.' || first == b',') {
        return None;
    }
    // Split off an exponent: digits, then e or E, an optional sign and digits.
    let (mant, exp) = match body.find(['e', 'E']) {
        Some(i) => {
            let e = &body[i + 1..];
            let digits = e.strip_prefix(['+', '-']).unwrap_or(e);
            if !all_digits(digits) {
                return None;
            }
            (&body[..i], &body[i..])
        }
        None => (body, ""),
    };
    let (dec_char, group_char) = match decimal {
        Decimal::Point => ('.', ','),
        Decimal::Comma => (',', '.'),
    };
    let (int, frac) = match mant.split_once(dec_char) {
        Some((i, f)) => (i, Some(f)),
        None => (mant, None),
    };
    let int_clean: String = if int.contains(group_char) {
        if !grouped(int, group_char) {
            return None;
        }
        int.chars().filter(|&c| c != group_char).collect()
    } else {
        int.to_string()
    };
    if !(int_clean.is_empty() || all_digits(&int_clean)) {
        return None;
    }
    let frac = match frac {
        Some(f) if f.is_empty() && int_clean.is_empty() => return None,
        Some(f) if !f.is_empty() && !all_digits(f) => return None,
        Some(f) => f,
        None => "",
    };
    if int_clean.is_empty() && frac.is_empty() {
        return None;
    }
    let text = format!(
        "{sign}{}{}{frac}{exp}",
        if int_clean.is_empty() {
            "0"
        } else {
            &int_clean
        },
        if frac.is_empty() { "" } else { "." },
    );
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Whether a token is written with a comma as its decimal separator (`3,14`, `-0,5e-3`), as
/// opposed to a thousands group (`1,234,567`).
pub fn looks_comma_decimal(t: &str) -> bool {
    let t = t.trim();
    let t = t.strip_prefix(['+', '-']).unwrap_or(t);
    let mant = t.split(['e', 'E']).next().unwrap_or(t);
    match mant.split_once(',') {
        Some((i, f)) => {
            !f.contains(',')
                && !f.is_empty()
                && all_digits(f)
                && (i.is_empty() || all_digits(i))
                && !i.contains('.')
        }
        None => false,
    }
}

/// Whether a token is written with a point as its decimal separator.
pub fn looks_point_decimal(t: &str) -> bool {
    let t = t.trim();
    let t = t.strip_prefix(['+', '-']).unwrap_or(t);
    let mant = t.split(['e', 'E']).next().unwrap_or(t);
    match mant.split_once('.') {
        Some((i, f)) => {
            !f.contains('.')
                && !f.is_empty()
                && all_digits(f)
                && (i.is_empty() || all_digits(i))
                && !i.contains(',')
        }
        None => false,
    }
}

// -- dates ----------------------------------------------------------------------------------

/// How the day and the month stand in a date written `a/b/yyyy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateOrder {
    DayFirst,
    MonthFirst,
}

/// A date as read, before it is known which of the first two numbers is the day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DateTok {
    pub y: i64,
    /// First and second number of a date written day or month first; `[month, day]` for a year
    /// first date.
    pub a: u32,
    pub b: u32,
    pub year_first: bool,
    /// Seconds into the day.
    pub secs: f64,
    /// The order the token itself settles, if it does.
    pub forced: Option<DateOrder>,
}

fn group(s: &str, max_len: usize) -> Option<u32> {
    (all_digits(s) && s.len() <= max_len).then(|| s.parse().ok())?
}

fn time_of_day(t: &str) -> Option<f64> {
    let t = t.strip_suffix('Z').unwrap_or(t);
    let mut it = t.split(':');
    let h = group(it.next()?, 2)?;
    let m = group(it.next()?, 2)?;
    let s = match it.next() {
        Some(s) => {
            let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
            let w = group(whole, 2)?;
            let f = if frac.is_empty() {
                0.0
            } else if all_digits(frac) && frac.len() <= 9 {
                format!("0.{frac}").parse::<f64>().ok()?
            } else {
                return None;
            };
            f64::from(w) + f
        }
        None => 0.0,
    };
    if it.next().is_some() || h > 23 || m > 59 || s >= 60.0 {
        return None;
    }
    Some(f64::from(h) * 3600.0 + f64::from(m) * 60.0 + s)
}

/// Reads `2024-03-09`, `2024/3/9`, `09.03.2024`, `3/9/2024`, each with an optional
/// `hh:mm[:ss[.fff]]` after a space or `T`. Years have four digits.
pub fn parse_date_token(token: &str) -> Option<DateTok> {
    let t = token.trim();
    if t.len() > 40 {
        return None;
    }
    let (date, time) = match t.find([' ', 'T']) {
        Some(i) => (&t[..i], Some(t[i + 1..].trim())),
        None => (t, None),
    };
    let secs = match time {
        Some(tm) => time_of_day(tm)?,
        None => 0.0,
    };
    let sep = date.chars().find(|c| matches!(c, '-' | '.' | '/'))?;
    let parts: Vec<&str> = date.split(sep).collect();
    if parts.len() != 3 {
        return None;
    }
    if parts[0].len() == 4 {
        let y = i64::from(group(parts[0], 4)?);
        return Some(DateTok {
            y,
            a: group(parts[1], 2)?,
            b: group(parts[2], 2)?,
            year_first: true,
            secs,
            forced: None,
        });
    }
    let y = i64::from(group(parts[2], 4).filter(|_| parts[2].len() == 4)?);
    let (a, b) = (group(parts[0], 2)?, group(parts[1], 2)?);
    let forced = if sep == '.' || a > 12 {
        Some(DateOrder::DayFirst)
    } else if b > 12 {
        Some(DateOrder::MonthFirst)
    } else {
        None
    };
    Some(DateTok {
        y,
        a,
        b,
        year_first: false,
        secs,
        forced,
    })
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// Origin's day number of a date (day 2451544 is 2000-01-01) with the time of day as the
/// fraction. `None` for a day that does not exist or a year outside 1 to 9999.
pub fn day_number(y: i64, m: u32, d: u32, secs: f64) -> Option<f64> {
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
        return None;
    }
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let day = (era * 146_097 + doe - 719_468 + 2_440_587) as f64;
    Some(day + secs / 86_400.0)
}

/// The day number of `t`, reading `a/b/yyyy` in `order`.
pub fn resolve_date(t: &DateTok, order: DateOrder) -> Option<f64> {
    let (m, d) = if t.year_first {
        (t.a, t.b)
    } else {
        match order {
            DateOrder::DayFirst => (t.b, t.a),
            DateOrder::MonthFirst => (t.a, t.b),
        }
    };
    day_number(t.y, m, d, t.secs)
}

/// `2023/9/1` or `2023/9/1 13:05` or `... 13:05:30` for a day number: how the grid shows a date
/// cell. `None` outside the years 1 to 9999.
pub fn format_day(v: f64) -> Option<String> {
    let day = (v + 1e-6).floor();
    if !day.is_finite() || !(1_721_425.0..=5_373_483.0).contains(&day) {
        return None;
    }
    let z = day as i64 - 2_440_587 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    let secs = ((v - day) * 86_400.0).round().clamp(0.0, 86_399.0) as u32;
    let date = format!("{y:04}/{m}/{d}");
    Some(match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, 0) => date,
        (h, mi, 0) => format!("{date} {h:02}:{mi:02}"),
        (h, mi, s) => format!("{date} {h:02}:{mi:02}:{s:02}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_both_decimal_forms() {
        assert_eq!(parse_number("2.75", Decimal::Point), Some(2.75));
        assert_eq!(parse_number("2,75", Decimal::Comma), Some(2.75));
        assert_eq!(parse_number("-0,5e-3", Decimal::Comma), Some(-0.0005));
        assert_eq!(
            parse_number("1.234.567,5", Decimal::Comma),
            Some(1_234_567.5)
        );
        assert_eq!(
            parse_number("1,234,567.5", Decimal::Point),
            Some(1_234_567.5)
        );
        assert_eq!(parse_number("1.234", Decimal::Comma), Some(1234.0));
        assert_eq!(parse_number(".5", Decimal::Point), Some(0.5));
        assert_eq!(parse_number("+7", Decimal::Point), Some(7.0));
    }

    #[test]
    fn words_and_odd_forms_are_not_numbers() {
        for t in [
            "", "abc", "inf", "nan", "1.2.3", "1,5", "1e", "--", "0x10", "1e999", ".",
        ] {
            assert_eq!(parse_number(t, Decimal::Point), None, "{t}");
        }
        assert_eq!(parse_number("1.5", Decimal::Comma), None);
    }

    #[test]
    fn dates_in_iso_german_and_us_form() {
        let iso = parse_date_token("2024-03-09 13:05:30").unwrap();
        let v = resolve_date(&iso, DateOrder::DayFirst).unwrap();
        assert_eq!(format_day(v).as_deref(), Some("2024/3/9 13:05:30"));
        let de = parse_date_token("09.03.2024").unwrap();
        assert_eq!(de.forced, Some(DateOrder::DayFirst));
        assert_eq!(resolve_date(&de, DateOrder::DayFirst), Some(v.floor()));
        let us = parse_date_token("3/9/2024").unwrap();
        assert_eq!(us.forced, None);
        assert_eq!(resolve_date(&us, DateOrder::MonthFirst), Some(v.floor()));
        assert_eq!(
            parse_date_token("13/9/2024").unwrap().forced,
            Some(DateOrder::DayFirst)
        );
        assert_eq!(
            parse_date_token("9/13/2024").unwrap().forced,
            Some(DateOrder::MonthFirst)
        );
        assert_eq!(day_number(2000, 1, 1, 0.0), Some(2_451_544.0));
        assert_eq!(day_number(2023, 2, 30, 0.0), None);
        assert_eq!(parse_date_token("12:30"), None);
        assert_eq!(parse_date_token("1.5.7"), None);
    }
}
