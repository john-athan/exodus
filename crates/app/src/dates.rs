//! Date cells and date axes: Origin's day numbers shown and typed as dates (`docs/worksheet.md`,
//! "Dates"). A value is the day number with the time of day as its fraction; the day origin is
//! the plot crate's ([`ordinate_plot::civil_date`]: day 2451544 is 2000-01-01). Pure.

use ordinate_model::{Project, Window, WindowId};
use std::collections::HashSet;

/// The worksheet columns that hold dates, by book id, sheet and column name: those the file
/// stores as dates ([`ordinate_opj::write::date_columns`]), and those a graph plots as X on an
/// axis it labels with dates (`24531040__10_haikui.opju` Book2 and Book3 A, whose blobs hold
/// plain numbers; the file's column format is not decoded).
pub fn columns(bytes: &[u8], project: &Project) -> HashSet<(WindowId, String, String)> {
    let mut out: HashSet<(WindowId, String, String)> = ordinate_opj::write::date_columns(bytes)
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
pub fn is_date_axis(axis: &ordinate_model::Axis) -> bool {
    matches!(
        axis.format.notation,
        ordinate_model::Notation::DateYearMonthDay | ordinate_model::Notation::DateMonthDay
    )
}

/// The day number of `y`/`m`/`d`, the inverse of [`ordinate_plot::civil_date`]: days since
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
    (ordinate_plot::civil_date(day) == Some((y, m, d))).then_some(day)
}

/// A day number as Origin writes it in a date column: `2023/9/1`, with `13:05` or `13:05:30`
/// when the day has a time (seconds only when they are not zero). `None` outside the years 1
/// to 9999 or for a value that is no number.
pub fn format(v: f64) -> Option<String> {
    let (y, m, d) = ordinate_plot::civil_date(v)?;
    let day = (v + 1e-6).floor();
    let secs = ((v - day) * 86_400.0).round().clamp(0.0, 86_399.0) as u32;
    let date = format!("{y}/{m}/{d}");
    Some(match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, 0) => date,
        (h, mi, 0) => format!("{date} {h:02}:{mi:02}"),
        (h, mi, s) => format!("{date} {h:02}:{mi:02}:{s:02}"),
    })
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
        assert_eq!(without_year("2023/9/1 01:02:03"), "9/1 01:02:03");
        // Every day of four years round-trips, leap days included.
        let start = parse("2023/1/1").unwrap();
        for k in 0..1461 {
            let v = start + f64::from(k);
            assert_eq!(parse(&format(v).unwrap()), Some(v), "{v}");
        }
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
