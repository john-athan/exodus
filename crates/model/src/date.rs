//! Origin's day numbers as calendar dates.

/// Origin's day number as a date (year, month, day): day 2451544 is 2000-01-01, and the day
/// runs from the whole number to the next (`24531040__09_doksuri.opju` Graph1 starts its axis
/// at 2460152 and labels it "2023/7/27"; `23487298__FA_AA_FIRST_SECOND.opju` TRHsummer at
/// 2460096, "6/1"). `None` for a value outside the years 1 to 9999.
pub fn civil_date(v: f64) -> Option<(i64, u32, u32)> {
    // a tick a hair below midnight is that midnight's day
    let day = (v + 1e-6).floor();
    if !day.is_finite() || !(1_721_425.0..=5_373_483.0).contains(&day) {
        return None;
    }
    // days since 1970-01-01, then Howard Hinnant's civil_from_days
    let z = day as i64 - 2_440_587 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    Some((y, m, d))
}
