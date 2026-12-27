//! Date cells and date axes: Origin's day numbers shown and typed as dates (`docs/worksheet.md`,
//! "Dates"). A value is the day number with the time of day as its fraction; the day origin is
//! the plot crate's ([`exodus_plot::civil_date`]: day 2451544 is 2000-01-01). Pure.

use exodus_model::{Project, Window, WindowId};
use std::collections::HashSet;

/// The worksheet columns that hold dates, by book id, sheet and column name: those the file
/// stores as dates ([`exodus_opj::write::date_columns`]), and those a graph plots as X on an
/// axis it labels with dates (`24531040__10_haikui.opju` Book2 and Book3 A, whose blobs hold
/// plain numbers; the file's column format is not decoded).
pub fn columns(bytes: &[u8], project: &Project) -> HashSet<(WindowId, String, String)> {
    columns_of(exodus_opj::write::date_columns(bytes), project)
}

/// [`columns`] with the file's own date columns already read.
pub fn columns_of(
    stored: Vec<exodus_model::ColumnRef>,
    project: &Project,
) -> HashSet<(WindowId, String, String)> {
    let mut out: HashSet<(WindowId, String, String)> = stored
        .into_iter()
        .map(|c| (c.book_id, c.sheet, c.column))
        .collect();
    for w in project.root.all_windows() {
        let Window::Graph(g) = w else { continue };
        for l in g.layers.iter().filter(|l| is_date_axis(&l.x)) {
            for x in l.plots.iter().filter_map(|p| p.x.as_ref()) {
                let id = if x.book_id.is_none() {
                    project
                        .root
                        .all_windows()
                        .into_iter()
                        .find_map(|w| match w {
                            Window::Workbook(b) if b.name == x.book => Some(b.id),
                            _ => None,
                        })
                } else {
                    Some(x.book_id)
                };
                if let Some(id) = id {
                    out.insert((id, x.sheet.clone(), x.column.clone()));
                }
            }
        }
    }
    out
}

/// Whether `axis` labels its ticks with dates.
pub fn is_date_axis(axis: &exodus_model::Axis) -> bool {
    matches!(
        axis.format.notation,
        exodus_model::Notation::DateYearMonthDay | exodus_model::Notation::DateMonthDay
    )
}

/// The day number of `y`/`m`/`d`, the inverse of [`exodus_plot::civil_date`]: days since
/// 1970-01-01 (Howard Hinnant's `days_from_civil`) moved to Origin's origin.
fn day_number(y: i64, m: u32, d: u32) -> Option<f64> {
    if !(1..=12).contains(&m) || d == 0 || d > 31 {
        return None;
    }
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let day = (era * 146_097 + doe - 719_468 + 2_440_587) as f64;
    // 2023/2/30 is no date: the day must come back as written.
    (exodus_plot::civil_date(day) == Some((y, m, d))).then_some(day)
}

/// A day number as Origin writes it in a date column: `2023/9/1`, with `13:05` or `13:05:30`
/// when the day has a time (seconds only when they are not zero). `None` outside the years 1
/// to 9999 or for a value that is no number.
pub fn format(v: f64) -> Option<String> {
    format_with(v, false)
}

/// Whether `v` has a time of day other than midnight (as [`format`] would show it).
pub fn has_time(v: f64) -> bool {
    exodus_plot::civil_date(v).is_some() && day_secs(v) != 0
}

fn day_secs(v: f64) -> u32 {
    let day = (v + 1e-6).floor();
    ((v - day) * 86_400.0).round().clamp(0.0, 86_399.0) as u32
}

/// [`format`], with `00:00` shown for a whole day when `time` is set: a column where any row
/// has a time shows it on every row.
pub fn format_with(v: f64, time: bool) -> Option<String> {
    let (y, m, d) = exodus_plot::civil_date(v)?;
    let secs = day_secs(v);
    // Four digits always (`0999/12/31`): what is shown can be typed back, and a typed year is
    // never two digits that might mean another century.
    let date = format!("{y:04}/{m}/{d}");
    Some(match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, 0) if !time => date,
        (h, mi, 0) => format!("{date} {h:02}:{mi:02}"),
        (h, mi, s) => format!("{date} {h:02}:{mi:02}:{s:02}"),
    })
}

/// A span of `days` as a short duration: `2 h 15 min`, `3 d 4 h`, `45 s`, `0.5 s` below a
/// second. `None` for a value that is no number.
pub fn duration(days: f64) -> Option<String> {
    if !days.is_finite() {
        return None;
    }
    let secs = days.abs() * 86_400.0;
    let sign = if days < 0.0 { "-" } else { "" };
    if secs < 1.0 {
        return Some(format!("{sign}{:.2} s", secs));
    }
    let t = secs.round() as u64;
    let (d, h, m, s) = (t / 86_400, t / 3600 % 24, t / 60 % 60, t % 60);
    let parts = [(d, "d"), (h, "h"), (m, "min"), (s, "s")];
    let shown: Vec<String> = parts
        .iter()
        .skip_while(|(n, _)| *n == 0)
        .filter(|(n, _)| *n != 0)
        .take(2)
        .map(|(n, u)| format!("{n} {u}"))
        .collect();
    Some(format!("{sign}{}", shown.join(" ")))
}

/// `2023/9/1 12:30` as `9/1 12:30` (Origin's month/day form): the grid shows a column whose
/// dates all fall in one year so, which leaves room for the time of day.
pub fn without_year(d: &str) -> &str {
    d.split_once('/').map_or(d, |(_, rest)| rest)
}

/// A date typed Origin's way, `yyyy/m/d` with an optional `hh:mm` or `hh:mm:ss` after a space,
/// as its day number. `None` for anything else, so a number typed into a date column stays a
/// number.
pub fn parse(s: &str) -> Option<f64> {
    let s = s.trim();
    let (date, time) = match s.split_once(' ') {
        Some((d, t)) => (d, Some(t.trim())),
        None => (s, None),
    };
    let mut parts = date.split('/');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 {
        return None;
    }
    let num = |t: &str| -> Option<u32> {
        (!t.is_empty() && t.len() <= 2 && t.bytes().all(|b| b.is_ascii_digit()))
            .then(|| t.parse().ok())
            .flatten()
    };
    let y: i64 = y
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| y.parse().ok())
        .flatten()?;
    let day = day_number(y, num(m)?, num(d)?)?;
    let Some(t) = time else {
        return Some(day);
    };
    let mut hms = t.split(':');
    let h = num(hms.next()?)?;
    let mi = num(hms.next()?)?;
    let sec = match hms.next() {
        Some(x) => num(x)?,
        None => 0,
    };
    if hms.next().is_some() || h > 23 || mi > 59 || sec > 59 {
        return None;
    }
    Some(day + f64::from(h * 3600 + mi * 60 + sec) / 86_400.0)
}

/// Why `s`, typed or pasted into a date column, is no date, when it was plainly meant as one
/// (digits with a date's or a time's separators): `"2023/2/30" is no date: February 2023 has
/// 28 days`. `None` for a date, and for text or a number, which the cell decides about as
/// anywhere else.
pub fn not_a_date(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty()
        || parse(s).is_some()
        || !s
            .bytes()
            .all(|b| b.is_ascii_digit() || b"/-:. ".contains(&b))
        || !s.bytes().any(|b| b == b'/' || b == b':')
            && !s
                .as_bytes()
                .windows(2)
                .any(|w| w[0].is_ascii_digit() && w[1] == b'-')
    {
        return None;
    }
    let why =
        date_problem(s).unwrap_or_else(|| "a date is typed as 2023/9/1 or 2023/9/1 12:30".into());
    Some(format!("\"{s}\" is no date: {why}"))
}

/// What is wrong with `s` as `yyyy/m/d [hh:mm[:ss]]`, in a few words with the right form.
fn date_problem(s: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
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
    let (date, time) = match s.split_once(' ') {
        Some((d, t)) => (d, Some(t.trim())),
        None => (s, None),
    };
    if date.contains('-') {
        return Some("dates take slashes, year first: 2023/9/1".into());
    }
    if date.contains(':') {
        return Some("a time needs its date in front: 2023/9/1 12:30".into());
    }
    let parts: Vec<&str> = date.split('/').collect();
    let whole = |t: &str| -> Option<u64> {
        (!t.is_empty() && t.len() <= 6 && t.bytes().all(|b| b.is_ascii_digit()))
            .then(|| t.parse().ok())
            .flatten()
    };
    let [y, m, d] = parts[..] else {
        return Some(if parts.len() == 2 {
            "a date needs its year in front: 2023/9/1".into()
        } else {
            "a date has a year, a month and a day: 2023/9/1".into()
        });
    };
    let (y_text, y, m, d) = (y, whole(y)?, whole(m)?, whole(d)?);
    if !(1..=9999).contains(&y) {
        return Some("years go from 1 to 9999".into());
    }
    if y_text.len() != 4 {
        return Some(format!(
            "the year takes four digits, as shown: {y:04}/{m}/{d}"
        ));
    }
    if !(1..=12).contains(&m) {
        return Some(format!("there is no month {m}; months go from 1 to 12"));
    }
    let y = y as i64;
    let m = m as u32;
    let days = (28..=31)
        .rev()
        .find(|&n| day_number(y, m, n).is_some())
        .unwrap_or(28);
    if d == 0 || d > u64::from(days) {
        return Some(format!("{} {y} has {days} days", MONTHS[m as usize - 1]));
    }
    let t = time?;
    if t.contains('.') {
        return Some("seconds are typed whole: 2023/9/1 12:30:05".into());
    }
    let hms: Vec<&str> = t.split(':').collect();
    if !(2..=3).contains(&hms.len()) {
        return Some("a time is typed as 12:30 or 12:30:05".into());
    }
    let hms: Vec<u64> = hms.iter().map(|x| whole(x)).collect::<Option<_>>()?;
    if hms[0] > 23 {
        return Some(format!(
            "hours go from 0 to 23 ({y:04}/{m}/{d} 24:00 is 00:00 of the next day)"
        ));
    }
    if hms[1] > 59 {
        return Some("minutes go from 0 to 59".into());
    }
    if hms.get(2).is_some_and(|&s| s > 59) {
        return Some("seconds go from 0 to 59".into());
    }
    None
}

/// `text` (tab-separated, as pasted) with every cell of a date column (`dated`, by the block's
/// column) that holds a date replaced by its day number, as typing it would store. `Err` names
/// the first cell (`row`, `column` of the block) meant as a date that is none, with why.
pub fn paste_text(text: &str, dated: &[bool]) -> Result<String, (usize, usize, String)> {
    let mut out = String::with_capacity(text.len());
    for (r, line) in text.split('\n').enumerate() {
        if r > 0 {
            out.push('\n');
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        for (c, cell) in line.split('\t').enumerate() {
            if c > 0 {
                out.push('\t');
            }
            if !dated.get(c).copied().unwrap_or(false) {
                out.push_str(cell);
            } else if let Some(v) = parse(cell) {
                out.push_str(&v.to_string());
            } else if let Some(why) = not_a_date(cell) {
                return Err((r, c, why));
            } else {
                out.push_str(cell);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_numbers_read_and_write_as_origin_dates() {
        // The plot crate's anchors: 2451544 is 2000-01-01, 2460152 is 2023-07-27.
        assert_eq!(parse("2000/1/1"), Some(2_451_544.0));
        assert_eq!(parse("2023/7/27"), Some(2_460_152.0));
        assert_eq!(format(2_460_152.0).as_deref(), Some("2023/7/27"));
        // QA3 B1: haikui Book3 A row 1, shown as "2460187" before.
        assert_eq!(format(2_460_187.0).as_deref(), Some("2023/8/31"));
        // Time of day: the fraction, minutes and, when not zero, seconds.
        let noon = parse("2023/9/1 12:30").unwrap();
        assert_eq!(noon, parse("2023/9/1").unwrap() + 0.5 + 30.0 / 1440.0);
        assert_eq!(format(noon).as_deref(), Some("2023/9/1 12:30"));
        let t = parse("2023/9/1 01:02:03").unwrap();
        assert_eq!(format(t).as_deref(), Some("2023/9/1 01:02:03"));
        assert_eq!(
            format_with(2_460_187.0, true).as_deref(),
            Some("2023/8/31 00:00")
        );
        assert_eq!(
            format_with(2_460_187.0, false).as_deref(),
            Some("2023/8/31")
        );
        assert!(!has_time(2_460_187.0));
        assert!(has_time(2_460_187.0 + 1.0 / 1440.0));
        assert_eq!(without_year("2023/9/1 01:02:03"), "9/1 01:02:03");
        // Every day of four years round-trips, leap days included.
        let start = parse("2023/1/1").unwrap();
        for k in 0..1461 {
            let v = start + f64::from(k);
            assert_eq!(parse(&format(v).unwrap()), Some(v), "{v}");
        }
    }

    #[test]
    fn what_was_meant_as_a_date_says_why_it_is_none() {
        let why = |s: &str| not_a_date(s).unwrap_or_default();
        assert!(why("2023/2/30").contains("February 2023 has 28 days"));
        assert!(why("2024/2/30").contains("February 2024 has 29 days"));
        assert!(why("2023/13/1").contains("no month 13"));
        assert!(why("2023/9/1 24:00").contains("hours go from 0 to 23"));
        assert!(why("2023/9/1 12:60").contains("minutes"));
        assert!(why("2023/9/1 12:00:00.5").contains("seconds are typed whole"));
        assert!(why("9/1").contains("needs its year"));
        assert!(why("2023-09-01").contains("slashes"));
        assert!(why("10000/1/1").contains("1 to 9999"));
        assert!(why("23/9/1").contains("0023/9/1"));
        for s in ["2023/9/1", "1.5", "-2", "1e-3", "peak", "", "--"] {
            assert_eq!(not_a_date(s), None, "{s}");
        }
    }

    #[test]
    fn years_below_1000_show_as_typed_back() {
        let v = parse("0999/12/31").unwrap();
        assert_eq!(format(v).as_deref(), Some("0999/12/31"));
        assert_eq!(parse(&format(v).unwrap()), Some(v));
        let v1 = parse("0001/1/1").unwrap();
        assert_eq!(parse(&format(v1).unwrap()), Some(v1));
    }

    #[test]
    fn pasted_dates_become_day_numbers() {
        let t = paste_text("2024/1/5\tx\r\n2024/1/6 07:30\t2024/1/6\n", &[true, false]).unwrap();
        assert_eq!(t, "2460314\tx\n2460315.3125\t2024/1/6\n");
        assert_eq!(paste_text("1\n2023/2/30\n", &[true]).unwrap_err().0, 1);
    }

    #[test]
    fn spans_read_as_short_durations() {
        assert_eq!(duration(2.25 / 24.0).as_deref(), Some("2 h 15 min"));
        assert_eq!(duration(3.0 + 4.0 / 24.0).as_deref(), Some("3 d 4 h"));
        assert_eq!(duration(45.0 / 86_400.0).as_deref(), Some("45 s"));
        assert_eq!(duration(0.5 / 86_400.0).as_deref(), Some("0.50 s"));
        assert_eq!(duration(-1.0 / 24.0).as_deref(), Some("-1 h"));
        assert_eq!(duration(f64::NAN), None);
    }

    #[test]
    fn what_is_no_date_is_not_read_as_one() {
        for s in [
            "2023/2/30",
            "2023/13/1",
            "23/9/1",
            "2023-09-01",
            "2023/9",
            "2023/9/1/2",
            "2023/9/1 24:00",
            "2023/9/1 12",
            "2023/9/1 12:60",
            "1.5",
            "peak",
            "",
        ] {
            assert_eq!(parse(s), None, "{s}");
        }
        assert_eq!(parse("2024/2/29"), Some(parse("2024/3/1").unwrap() - 1.0));
        assert_eq!(format(f64::NAN), None);
        assert_eq!(format(1.0), None);
    }
}
