//! Tick placement and tick labels.
//!
//! Tick values are computed as exact decimals (`k * n / 10^d` with integer `k` and `n`), never
//! by repeated addition, so 0.1 + 0.2 style noise cannot reach a label.

use crate::error::PlotError;
use ordinate_model::Scale;
use ordinate_scene::{Color, FontFamily, Shift, TextRun};

const MINUS: char = '\u{2212}';
const MAX_TICKS: f64 = 2000.0;

/// A tick label: `text`, optionally followed by a superscript `exponent` (`1×10` + `3`).
#[derive(Clone, Debug, PartialEq)]
pub struct TickLabel {
    pub text: String,
    pub exponent: Option<String>,
}

impl TickLabel {
    fn plain(text: String) -> Self {
        TickLabel {
            text,
            exponent: None,
        }
    }

    /// The label as `TextRun`s (the exponent as a superscript run).
    pub fn to_runs(&self, size: f64, color: Color) -> Vec<TextRun> {
        let run = |text: &str, shift| TextRun {
            text: text.to_string(),
            family: FontFamily::Sans,
            size,
            bold: false,
            italic: false,
            underline: false,
            shift,
            color,
        };
        let mut runs = vec![run(&self.text, Shift::None)];
        if let Some(e) = &self.exponent {
            runs.push(run(e, Shift::Super));
        }
        runs
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tick {
    pub value: f64,
    pub label: TickLabel,
}

/// Ticks of one axis segment, ascending by value.
#[derive(Clone, Debug, PartialEq)]
pub struct TickSet {
    pub majors: Vec<Tick>,
    pub minors: Vec<f64>,
}

/// Ticks for the range `from..to` (either order). `target` is the wanted number of major ticks;
/// `major_step` overrides the automatic step on linear axes; `minor_count` is the number of
/// minor ticks between two majors (log axes with base 10 always use 2..9 when it is above 0).
pub fn ticks(
    scale: Scale,
    from: f64,
    to: f64,
    major_step: Option<f64>,
    minor_count: u32,
    target: usize,
) -> Result<TickSet, PlotError> {
    if !from.is_finite() || !to.is_finite() {
        return Err(PlotError::InvalidRange { from, to });
    }
    if from == to {
        return Err(PlotError::EmptyRange { value: from });
    }
    if minor_count > 100 {
        return Err(PlotError::InvalidMinorCount(minor_count));
    }
    let (lo, hi) = if from < to { (from, to) } else { (to, from) };
    let target = target.max(2);
    match scale {
        Scale::Linear => linear(lo, hi, major_step, minor_count, target),
        Scale::Reciprocal => {
            if lo <= 0.0 && hi >= 0.0 {
                return Err(PlotError::ScaleDomain { scale, from, to });
            }
            linear(lo, hi, major_step, minor_count, target)
        }
        Scale::Log10 | Scale::Ln | Scale::Log2 => {
            if lo <= 0.0 {
                return Err(PlotError::ScaleDomain { scale, from, to });
            }
            let base = if scale == Scale::Log2 { 2 } else { 10 };
            log(lo, hi, base, major_step, minor_count, target)
        }
        Scale::Probability => Err(PlotError::UnsupportedScale(scale)),
    }
}

/// Exact `10^e` (parsed, so correctly rounded).
pub fn pow10(e: i32) -> f64 {
    format!("1e{e}").parse().unwrap_or(f64::NAN)
}

/// Rounds to 11 significant digits, which removes accumulated float noise.
fn round_sig(v: f64) -> f64 {
    format!("{v:.10e}").parse().unwrap_or(v)
}

#[derive(Clone, Copy)]
struct Grid {
    n: f64,
    p: f64,
    exact: bool,
}

impl Grid {
    fn step(&self) -> f64 {
        self.n / self.p
    }

    fn value(&self, k: f64) -> f64 {
        if self.exact {
            k * self.n / self.p
        } else {
            round_sig(k * self.n)
        }
    }

    /// The point `j / parts` of the way from tick `k` to tick `k + 1`.
    fn between(&self, k: f64, j: f64, parts: f64) -> f64 {
        if self.exact {
            (k * parts + j) * self.n / parts / self.p
        } else {
            round_sig((k + j / parts) * self.n)
        }
    }

    /// 1, 2 or 5 times a power of ten near `raw`.
    fn nice(raw: f64) -> Grid {
        let mut e = raw.log10().floor() as i32;
        let mut f = raw / pow10(e);
        if f >= 10.0 {
            f /= 10.0;
            e += 1;
        } else if f < 1.0 {
            f *= 10.0;
            e -= 1;
        }
        let m = if f < 1.5 {
            1.0
        } else if f < 3.0 {
            2.0
        } else if f < 7.0 {
            5.0
        } else {
            10.0
        };
        Grid {
            n: m * pow10(e.max(0)),
            p: pow10((-e).max(0)),
            exact: true,
        }
    }

    /// The decimal grid of a manual step such as 0.25, or an inexact grid when there is none.
    fn from_step(s: f64) -> Grid {
        for d in 0..=15 {
            let p = pow10(d);
            let n = (s * p).round();
            if n >= 1.0 && (n / p - s).abs() <= s * 1e-12 {
                return Grid { n, p, exact: true };
            }
        }
        Grid {
            n: s,
            p: 1.0,
            exact: false,
        }
    }
}

fn linear(
    lo: f64,
    hi: f64,
    step: Option<f64>,
    minors: u32,
    target: usize,
) -> Result<TickSet, PlotError> {
    let grid = match step {
        Some(s) if s.is_finite() && s > 0.0 => Grid::from_step(s),
        Some(s) => return Err(PlotError::InvalidStep(s)),
        None => Grid::nice((hi - lo) / target as f64),
    };
    let st = grid.step();
    let count = (hi - lo) / st;
    if count > MAX_TICKS {
        return Err(PlotError::TooManyTicks { count });
    }
    let k0 = (lo / st - 1e-9).ceil();
    let k1 = (hi / st + 1e-9).floor();
    if k0.abs() > 1e15 || k1.abs() > 1e15 {
        return Err(PlotError::TickPrecision { from: lo, to: hi });
    }
    let tol = (hi - lo) * 1e-9;
    let inside = |v: f64| v >= lo - tol && v <= hi + tol;
    let mut values = Vec::new();
    let mut k = k0;
    while k <= k1 {
        let v = grid.value(k);
        if inside(v) {
            values.push(v);
        }
        k += 1.0;
    }
    let mut minor = Vec::new();
    if minors > 0 {
        let parts = f64::from(minors) + 1.0;
        let mut k = k0 - 1.0;
        while k <= k1 {
            for j in 1..=minors {
                let v = grid.between(k, f64::from(j), parts);
                if inside(v) {
                    minor.push(v);
                }
            }
            k += 1.0;
        }
    }
    Ok(TickSet {
        majors: with_labels(&values),
        minors: minor,
    })
}

fn log(
    lo: f64,
    hi: f64,
    base: u32,
    step: Option<f64>,
    minors: u32,
    target: usize,
) -> Result<TickSet, PlotError> {
    let lb = if base == 2 { f64::log2 } else { f64::log10 };
    let (ulo, uhi) = (lb(lo), lb(hi));
    let kmin = (ulo - 1e-9).ceil() as i32;
    let kmax = (uhi + 1e-9).floor() as i32;
    let decades = i64::from(kmax) - i64::from(kmin) + 1;
    if decades < 2 {
        if base == 10 {
            // Less than a decade: label multiples of the power of ten. Nine labels (1..9) fit
            // only on a long axis; 1, 2 and 5 on a shorter one, a lone 1 on the shortest. The
            // list that fits `target` is tried first and denser ones follow while fewer than two
            // labels fall into the range (16144462 Fig-7 (i), 1.6e7 to 8e7: 8 stacked labels).
            const DENSITY: [&[u32]; 3] = [&[1, 2, 3, 4, 5, 6, 7, 8, 9], &[1, 2, 5], &[1]];
            let first = if target >= 7 {
                0
            } else if target >= 3 {
                1
            } else {
                2
            };
            for mults in DENSITY[..=first].iter().rev() {
                let mut values = Vec::new();
                for k in (ulo.floor() as i32)..=(uhi.ceil() as i32) {
                    for m in *mults {
                        let v: f64 = format!("{m}e{k}").parse().unwrap_or(f64::NAN);
                        if v >= lo && v <= hi {
                            values.push(v);
                        }
                    }
                }
                if values.len() >= 2 {
                    return Ok(TickSet {
                        majors: with_labels(&values),
                        minors: Vec::new(),
                    });
                }
            }
        }
        return linear(lo, hi, step, minors, target);
    }
    let every = if decades <= 8 {
        1
    } else {
        Grid::nice((decades as f64 / target as f64).max(1.0)).n as i32
    };
    let mut exps = Vec::new();
    let mut k = (f64::from(kmin) / f64::from(every)).ceil() as i32 * every;
    while k <= kmax {
        exps.push(k);
        k += every;
    }
    let value = |k: i32| {
        if base == 10 { pow10(k) } else { 2f64.powi(k) }
    };
    let plain_range = if base == 10 { -3..=3 } else { -3..=16 };
    let plain = exps.iter().all(|k| plain_range.contains(k));
    let majors = exps
        .iter()
        .map(|&k| {
            let v = value(k);
            let label = if plain {
                TickLabel::plain(format!("{v}"))
            } else {
                TickLabel {
                    text: base.to_string(),
                    exponent: Some(k.to_string().replace('-', &MINUS.to_string())),
                }
            };
            Tick { value: v, label }
        })
        .collect();
    let mut minor = Vec::new();
    if minors > 0 && every == 1 {
        for k in (kmin - 1)..=kmax {
            let lower = value(k);
            let candidates: Vec<f64> = if base == 10 {
                (2..=9).map(|m| f64::from(m) * lower).collect()
            } else {
                let upper = value(k + 1);
                (1..=minors)
                    .map(|j| lower + f64::from(j) * (upper - lower) / (f64::from(minors) + 1.0))
                    .collect()
            };
            minor.extend(candidates.into_iter().filter(|&v| v >= lo && v <= hi));
        }
    }
    Ok(TickSet {
        majors,
        minors: minor,
    })
}

fn with_labels(values: &[f64]) -> Vec<Tick> {
    let labels = auto_labels(values);
    values
        .iter()
        .zip(labels)
        .map(|(&value, label)| Tick { value, label })
        .collect()
}

/// Writes the labels as `format` says: its notation, fixed decimals and decimal separator.
/// `Auto` keeps the labels [`ticks`] made, except for fixed decimals, which apply to labels
/// without an exponent. On a log axis (`log`) `Decimal` writes every value as a decimal
/// (`0.1 1 10 100 1000 10000`, as Origin labels the log axes of
/// `19055200__All_Other_Data_All_Other_Figures_.opju` Graph6) and `Scientific` writes a power
/// of ten as `10` with its exponent.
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

/// The major step of a date axis that has none stored, in days: the smallest calendar unit
/// (seconds, minutes, hours, days, weeks, then 1, 2 or 5 times a power of ten days) that gives
/// `span` days at most `target` steps, so an hour spans minutes and a year spans months.
pub fn date_step(span: f64, target: usize) -> f64 {
    const S: f64 = 1.0 / 86_400.0;
    const LADDER: [f64; 21] = [
        S,
        2.0 * S,
        5.0 * S,
        10.0 * S,
        15.0 * S,
        30.0 * S,
        60.0 * S,
        120.0 * S,
        300.0 * S,
        600.0 * S,
        900.0 * S,
        1800.0 * S,
        3600.0 * S,
        7200.0 * S,
        10_800.0 * S,
        21_600.0 * S,
        43_200.0 * S,
        1.0,
        2.0,
        7.0,
        14.0,
    ];
    let n = target.max(1) as f64;
    if !span.is_finite() || span <= 0.0 {
        return 1.0;
    }
    if let Some(&st) = LADDER.iter().find(|&&st| span / st <= n) {
        return st;
    }
    let mut p = 10.0;
    loop {
        for m in [1.0, 2.0, 5.0] {
            if span / (m * p) <= n || !(m * p).is_finite() {
                return m * p;
            }
        }
        p *= 10.0;
    }
}

pub fn format_labels(
    ticks: &mut [Tick],
    scale_by: f64,
    format: &ordinate_model::NumberFormat,
    log: bool,
) {
    use ordinate_model::Notation;
    let values: Vec<f64> = ticks
        .iter()
        .map(|t| round_sig(t.value / scale_by))
        .collect();
    let fixed = format.decimals.map(|d| usize::from(d.min(15)));
    // Halves round away from zero, as Origin rounds them: 0.5 with no decimals is "1"
    // (15110945__XRD Graph44: -0.5, 0, 0.5 at no decimals read -1, 0, 1); Rust's formatting
    // rounds them to even.
    let decimal = |v: f64, d: usize| {
        let k = pow10(i32::try_from(d).unwrap_or(15));
        let r = (v * k).round() / k;
        let v = if r.is_finite() && (v * k).abs() < 1e15 {
            r
        } else {
            v
        };
        let mut s = format!("{v:.d$}");
        if s.starts_with('-') && s.chars().all(|c| matches!(c, '-' | '0' | '.')) {
            s.remove(0);
        }
        s
    };
    match format.notation {
        Notation::DateYearMonthDay | Notation::DateMonthDay => {
            // Ticks between midnights (a step under a day) carry the time of day; only the
            // first and those at midnight carry the date too, so the labels stay short. Read
            // from the tick values themselves: rounded, day numbers this large are seconds off.
            let raw: Vec<f64> = ticks.iter().map(|t| t.value / scale_by).collect();
            let secs = |v: f64| {
                ((v - (v + 1e-6).floor()) * 86_400.0)
                    .round()
                    .clamp(0.0, 86_399.0) as u32
            };
            let timed = raw.iter().any(|&v| secs(v) != 0);
            for (i, (t, v)) in ticks.iter_mut().zip(&raw).enumerate() {
                t.label.exponent = None;
                let date = match civil_date(*v) {
                    Some((y, m, d)) if format.notation == Notation::DateYearMonthDay => {
                        format!("{y}/{m}/{d}")
                    }
                    Some((_, m, d)) => format!("{m}/{d}"),
                    None => String::new(),
                };
                let s = secs(*v);
                let time = if s % 60 == 0 {
                    format!("{:02}:{:02}", s / 3600, s / 60 % 60)
                } else {
                    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
                };
                t.label.text = if !timed || date.is_empty() {
                    date
                } else if i == 0 || s == 0 {
                    format!("{date} {time}")
                } else {
                    time
                };
            }
        }
        Notation::Auto => {
            if let Some(d) = fixed {
                for (t, v) in ticks.iter_mut().zip(&values) {
                    if t.label.exponent.is_none() {
                        t.label.text = fix_minus(&decimal(*v, d));
                    }
                }
            }
        }
        Notation::Decimal | Notation::DecimalThousands => {
            let all_decimal = log || ticks.iter().all(|t| t.label.exponent.is_none());
            if all_decimal || fixed.is_some() {
                let d = fixed.unwrap_or_else(|| {
                    values
                        .iter()
                        .map(|&v| decimals(v))
                        .max()
                        .unwrap_or(0)
                        .min(15)
                });
                for (t, v) in ticks.iter_mut().zip(&values) {
                    // A label that cannot be written as a decimal keeps its scientific form.
                    if t.label.exponent.is_some() && !log && fixed.is_none() {
                        continue;
                    }
                    // A log axis writes each decade with its own decimals: 0.1 1 10; past
                    // them, from 1e6 and below 1e-3, as `1E-16` (see [`log_e_label`]).
                    if log
                        && fixed.is_none()
                        && let Some(text) = log_e_label(*v)
                    {
                        t.label = TickLabel::plain(text);
                        continue;
                    }
                    let d = if log && fixed.is_none() {
                        decimals(*v)
                    } else {
                        d
                    };
                    t.label = TickLabel::plain(fix_minus(&decimal(*v, d)));
                }
            }
            if format.notation == Notation::DecimalThousands {
                for t in ticks.iter_mut() {
                    if t.label.exponent.is_none() {
                        t.label.text = thousands(&t.label.text);
                    }
                }
            }
        }
        Notation::Scientific => {
            let parts: Vec<(f64, i32)> = values.iter().map(|&v| split_exp(v, 1)).collect();
            let d = fixed.unwrap_or_else(|| {
                parts
                    .iter()
                    .map(|(m, _)| decimals(round_sig(*m)))
                    .max()
                    .unwrap_or(0)
                    .clamp(1, 15)
            });
            for ((t, v), (m, e)) in ticks.iter_mut().zip(&values).zip(parts) {
                t.label = if *v == 0.0 {
                    TickLabel::plain(decimal(0.0, d))
                } else if log && round_sig(m).abs() == 1.0 && fixed.is_none() {
                    let sign = if m < 0.0 { "\u{2212}" } else { "" };
                    TickLabel {
                        text: format!("{sign}10"),
                        exponent: Some(fix_minus(&e.to_string())),
                    }
                } else {
                    TickLabel {
                        text: format!("{}×10", fix_minus(&decimal(m, d))),
                        exponent: Some(fix_minus(&e.to_string())),
                    }
                };
            }
        }
        Notation::ScientificE => {
            let parts: Vec<(f64, i32)> = values.iter().map(|&v| split_exp(v, 1)).collect();
            let d = fixed.unwrap_or_else(|| {
                parts
                    .iter()
                    .map(|(m, _)| decimals(round_sig(*m)))
                    .max()
                    .unwrap_or(0)
                    .min(15)
            });
            for ((t, v), (m, e)) in ticks.iter_mut().zip(&values).zip(parts) {
                let text = if *v == 0.0 {
                    decimal(0.0, d)
                } else {
                    let sign = if e < 0 { '-' } else { '+' };
                    format!("{}E{sign}{}", decimal(m, d), e.unsigned_abs())
                };
                t.label = TickLabel::plain(fix_minus(&text));
            }
        }
        Notation::Engineering => {
            let parts: Vec<(f64, i32)> = values.iter().map(|&v| split_exp(v, 3)).collect();
            let d = fixed.unwrap_or_else(|| {
                parts
                    .iter()
                    .map(|(m, _)| decimals(round_sig(*m)))
                    .max()
                    .unwrap_or(0)
                    .clamp(1, 15)
            });
            for ((t, v), (m, e)) in ticks.iter_mut().zip(&values).zip(parts) {
                let text = match si_prefix(e) {
                    Some(p) if *v != 0.0 => format!("{}{p}", decimal(m, d)),
                    Some(_) => decimal(0.0, d),
                    // Beyond the prefixes: as a decimal.
                    None => decimal(*v, d),
                };
                t.label = TickLabel::plain(fix_minus(&text));
            }
        }
    }
    if format.decimal_comma {
        for t in ticks.iter_mut() {
            // Thousands get a point where the decimals get a comma.
            t.label.text = t
                .label
                .text
                .chars()
                .map(|c| match c {
                    '.' => ',',
                    ',' => '.',
                    c => c,
                })
                .collect();
        }
    }
}

/// `v` as a mantissa and an exponent that is a multiple of `step` (1 for scientific, 3 for
/// engineering notation): `1500, 3` is `1.5, 3`. Zero and non-finite values are `v, 0`.
fn split_exp(v: f64, step: i32) -> (f64, i32) {
    if v == 0.0 || !v.is_finite() {
        return (v, 0);
    }
    let e = round_sig(v.abs()).log10().floor() as i32;
    let e = e.div_euclid(step) * step;
    (round_sig(v / pow10(e)), e)
}

/// The SI prefix for a power of ten that is a multiple of 3, from 10⁻²⁴ to 10²⁴.
fn si_prefix(e: i32) -> Option<&'static str> {
    const P: [&str; 17] = [
        "y", "z", "a", "f", "p", "n", "\u{b5}", "m", "", "k", "M", "G", "T", "P", "E", "Z", "Y",
    ];
    if e % 3 != 0 {
        return None;
    }
    usize::try_from(e / 3 + 8)
        .ok()
        .and_then(|i| P.get(i))
        .copied()
}

/// A decimal with a comma between each group of three digits before the point.
fn thousands(s: &str) -> String {
    let (sign, rest) = match s.strip_prefix(MINUS) {
        Some(r) => (MINUS.to_string(), r),
        None => (String::new(), s),
    };
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    if !int.chars().all(|c| c.is_ascii_digit()) {
        return s.to_string();
    }
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    match frac {
        Some(f) => format!("{sign}{out}.{f}"),
        None => format!("{sign}{out}"),
    }
}

fn decimals(v: f64) -> usize {
    let s = format!("{v}");
    s.split_once('.').map_or(0, |(_, frac)| frac.len())
}

/// A decimal log axis label Origin writes with an `E`: values from 1e6 and nonzero values
/// below 1e-3, as `1E-16` or `2E10` (mantissa to 6 significant digits, no `+`). Proof:
/// `19550276__Figures_v19.opju` Graph10 `1E-18` to `1E-10`, `18760052__thesis.opju` Graph8
/// `1E10`, `19114867__PL.opju` Graph112 `1E-4` and `1E-5` under `0.001`, `19454968__MonteC_6`
/// `1E-5`, `1E-4`, `0.001`, `0.01`; `19470708__Figures 1-6` Graph1 writes `100000`. `None` for
/// a value written as a decimal.
fn log_e_label(v: f64) -> Option<String> {
    let a = v.abs();
    if a == 0.0 || !a.is_finite() || (1e-3..1e6).contains(&a) {
        return None;
    }
    let mut e = a.log10().floor() as i32;
    let mut m = round_sig(v / pow10(e));
    if m.abs() >= 10.0 {
        m /= 10.0;
        e += 1;
    }
    let m = format!("{}", (m * 1e5).round() / 1e5);
    Some(fix_minus(&format!("{m}E{e}")))
}

fn fix_minus(s: &str) -> String {
    s.replace('-', &MINUS.to_string())
}

/// Labels for a set of tick values: one fixed number of decimals for the whole set (`0.0 0.5
/// 1.0`), scientific (`1.5×10⁻⁹`, mantissa and exponent) when any value is 1e6 or more or
/// any nonzero value is below 1e-5. Zero is `0`, never `-0`. Origin writes small steps as
/// decimals: `-0.00005 0 0.00005 ... 0.00065` on the y axis of
/// `15275780__23_11_21_Exp_3_CO_Ead_400mV.opju` jCOvsE.
pub fn auto_labels(values: &[f64]) -> Vec<TickLabel> {
    let vals: Vec<f64> = values.iter().map(|&v| round_sig(v)).collect();
    let amax = vals.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    let amin = vals
        .iter()
        .filter(|v| **v != 0.0)
        .fold(f64::INFINITY, |m, v| m.min(v.abs()));
    if amax >= 1e6 || amin < 1e-5 {
        return vals
            .iter()
            .map(|&v| {
                if v == 0.0 {
                    return TickLabel::plain("0".to_string());
                }
                let s = format!("{v:e}");
                let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
                TickLabel {
                    text: format!("{}×10", fix_minus(mant)),
                    exponent: Some(fix_minus(exp)),
                }
            })
            .collect();
    }
    let d = vals.iter().map(|&v| decimals(v)).max().unwrap_or(0).min(9);
    vals.iter()
        .map(|&v| {
            let mut s = format!("{v:.d$}");
            if s.starts_with('-') && s.chars().all(|c| matches!(c, '-' | '0' | '.')) {
                s.remove(0);
            }
            TickLabel::plain(fix_minus(&s))
        })
        .collect()
}

#[cfg(test)]
mod date_tests {
    use super::*;

    #[test]
    fn date_steps_follow_the_range() {
        // An hour in minutes, a day in hours, a month in weeks, ten years in 1000 days.
        let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
        assert!(close(date_step(1.0 / 24.0, 6), 10.0 / 1440.0));
        assert!(close(date_step(1.0, 6), 6.0 / 24.0));
        assert_eq!(date_step(30.0, 6), 7.0);
        assert_eq!(date_step(3650.0, 6), 1000.0);
        assert_eq!(date_step(f64::NAN, 6), 1.0);
    }

    #[test]
    fn day_numbers_are_dates() {
        assert_eq!(civil_date(2451544.0), Some((2000, 1, 1)));
        assert_eq!(civil_date(2460152.0), Some((2023, 7, 27)));
        assert_eq!(civil_date(2460096.0), Some((2023, 6, 1)));
        assert_eq!(civil_date(2460096.99), Some((2023, 6, 1)));
        assert_eq!(civil_date(2451603.0), Some((2000, 2, 29)));
        // the first and last days, and values no date has
        assert_eq!(civil_date(1721425.0), Some((1, 1, 1)));
        assert_eq!(civil_date(5373483.0), Some((9999, 12, 31)));
        for v in [0.0, -1e300, 1e300, f64::NAN, f64::INFINITY, 5373484.0] {
            assert_eq!(civil_date(v), None, "{v}");
        }
        let mut t = vec![Tick {
            value: 2460103.0,
            label: TickLabel {
                text: String::new(),
                exponent: None,
            },
        }];
        let f = |n| ordinate_model::NumberFormat {
            notation: n,
            ..Default::default()
        };
        format_labels(
            &mut t,
            1.0,
            &f(ordinate_model::Notation::DateMonthDay),
            false,
        );
        assert_eq!(t[0].label.text, "6/8");
        format_labels(
            &mut t,
            1.0,
            &f(ordinate_model::Notation::DateYearMonthDay),
            false,
        );
        assert_eq!(t[0].label.text, "2023/6/8");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn majors(t: &TickSet) -> Vec<f64> {
        t.majors.iter().map(|t| t.value).collect()
    }

    fn labels(t: &TickSet) -> Vec<String> {
        t.majors
            .iter()
            .map(|t| match &t.label.exponent {
                Some(e) => format!("{}^{}", t.label.text, e),
                None => t.label.text.clone(),
            })
            .collect()
    }

    fn lin(from: f64, to: f64) -> TickSet {
        ticks(Scale::Linear, from, to, None, 0, 5).unwrap()
    }

    #[test]
    fn zero_to_one() {
        let t = lin(0.0, 1.0);
        assert_eq!(majors(&t), vec![0.0, 0.2, 0.4, 0.6, 0.8, 1.0]);
        assert_eq!(labels(&t), ["0.0", "0.2", "0.4", "0.6", "0.8", "1.0"]);
    }

    #[test]
    fn zero_to_point_three_has_no_noise() {
        let t = lin(0.0, 0.3);
        assert_eq!(majors(&t), vec![0.0, 0.05, 0.1, 0.15, 0.2, 0.25, 0.3]);
        assert_eq!(
            labels(&t),
            ["0.00", "0.05", "0.10", "0.15", "0.20", "0.25", "0.30"]
        );
    }

    #[test]
    fn manual_step_gives_clean_values() {
        let t = ticks(Scale::Linear, 0.0, 0.5, Some(0.1), 0, 5).unwrap();
        assert_eq!(majors(&t), vec![0.0, 0.1, 0.2, 0.3, 0.4, 0.5]);
        assert_eq!(labels(&t)[3], "0.3");
        let t = ticks(Scale::Linear, 0.0, 1.0, Some(0.25), 0, 5).unwrap();
        assert_eq!(labels(&t), ["0.00", "0.25", "0.50", "0.75", "1.00"]);
    }

    #[test]
    fn noisy_input_is_cleaned() {
        assert_eq!(auto_labels(&[0.1 + 0.2])[0].text, "0.3");
        assert_eq!(auto_labels(&[0.30000000000000004, 0.6])[1].text, "0.6");
    }

    #[test]
    fn tiny_range_is_scientific() {
        let t = lin(1e-9, 3e-9);
        assert_eq!(majors(&t), vec![1e-9, 1.5e-9, 2e-9, 2.5e-9, 3e-9]);
        let l = labels(&t);
        assert_eq!(l[0], "1×10^\u{2212}9");
        assert_eq!(l[1], "1.5×10^\u{2212}9");
        assert_eq!(l[4], "3×10^\u{2212}9");
    }

    #[test]
    fn symmetric_range_has_unsigned_zero() {
        let t = lin(-5.0, 5.0);
        assert_eq!(majors(&t), vec![-4.0, -2.0, 0.0, 2.0, 4.0]);
        assert_eq!(labels(&t), ["\u{2212}4", "\u{2212}2", "0", "2", "4"]);
    }

    #[test]
    fn negative_zero_never_prints() {
        assert_eq!(auto_labels(&[-0.0, 1.0])[0].text, "0");
        let l = auto_labels(&[-0.0, 0.5]);
        assert_eq!(l[0].text, "0.0");
        assert!(
            !l.iter()
                .any(|x| x.text.contains('-') || x.text.contains('\u{2212}'))
        );
    }

    #[test]
    fn large_values_switch_to_scientific() {
        let t = lin(0.0, 3e6);
        let l = labels(&t);
        assert_eq!(l[0], "0");
        assert!(l.iter().any(|s| s.starts_with("1×10^6")));
        assert_eq!(labels(&lin(0.0, 3000.0))[1], "500");
    }

    #[test]
    fn log_decades_and_minors() {
        let t = ticks(Scale::Log10, 1.0, 1e6, None, 8, 5).unwrap();
        assert_eq!(majors(&t), vec![1.0, 10.0, 100.0, 1e3, 1e4, 1e5, 1e6]);
        assert_eq!(labels(&t)[0], "10^0");
        assert_eq!(labels(&t)[6], "10^6");
        assert_eq!(t.minors.len(), 8 * 6);
        assert_eq!(t.minors[0], 2.0);
        assert_eq!(t.minors[7], 9.0);
        assert_eq!(t.minors[8], 20.0);
    }

    #[test]
    fn log_small_range_uses_plain_labels() {
        let t = ticks(Scale::Log10, 1.0, 1e3, None, 0, 5).unwrap();
        assert_eq!(labels(&t), ["1", "10", "100", "1000"]);
        let t = ticks(Scale::Log10, 0.01, 1.0, None, 0, 5).unwrap();
        assert_eq!(labels(&t), ["0.01", "0.1", "1"]);
    }

    #[test]
    fn log_many_decades_are_thinned() {
        let t = ticks(Scale::Log10, 1e-20, 1e20, None, 8, 5).unwrap();
        assert!(t.majors.len() <= 8, "{}", t.majors.len());
        assert!(t.minors.is_empty());
    }

    #[test]
    fn log_within_one_decade() {
        let t = ticks(Scale::Log10, 2.0, 9.0, None, 0, 8).unwrap();
        assert_eq!(majors(&t), vec![2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        // A shorter axis keeps 1, 2 and 5 only.
        let t = ticks(Scale::Log10, 2.0, 9.0, None, 0, 5).unwrap();
        assert_eq!(majors(&t), vec![2.0, 5.0]);
    }

    #[test]
    fn log_rejects_non_positive_range() {
        assert!(matches!(
            ticks(Scale::Log10, 0.0, 10.0, None, 0, 5),
            Err(PlotError::ScaleDomain { .. })
        ));
        assert!(matches!(
            ticks(Scale::Ln, -1.0, 10.0, None, 0, 5),
            Err(PlotError::ScaleDomain { .. })
        ));
    }

    #[test]
    fn log2_gives_powers_of_two() {
        let t = ticks(Scale::Log2, 1.0, 64.0, None, 0, 5).unwrap();
        assert_eq!(labels(&t), ["1", "2", "4", "8", "16", "32", "64"]);
    }

    #[test]
    fn reversed_range_gives_the_same_ticks() {
        assert_eq!(lin(1.0, 0.0), lin(0.0, 1.0));
        assert_eq!(
            ticks(Scale::Log10, 1e6, 1.0, None, 0, 5).unwrap(),
            ticks(Scale::Log10, 1.0, 1e6, None, 0, 5).unwrap()
        );
    }

    #[test]
    fn single_value_range_is_an_error() {
        assert_eq!(
            ticks(Scale::Linear, 2.0, 2.0, None, 0, 5),
            Err(PlotError::EmptyRange { value: 2.0 })
        );
    }

    #[test]
    fn non_finite_bounds_are_errors() {
        for (a, b) in [
            (f64::NAN, 1.0),
            (0.0, f64::INFINITY),
            (f64::NEG_INFINITY, 1.0),
        ] {
            assert!(matches!(
                ticks(Scale::Linear, a, b, None, 0, 5),
                Err(PlotError::InvalidRange { .. })
            ));
        }
    }

    #[test]
    fn bad_steps_are_errors() {
        for s in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(ticks(Scale::Linear, 0.0, 1.0, Some(s), 0, 5).is_err());
        }
        assert!(matches!(
            ticks(Scale::Linear, 0.0, 1.0, Some(1e-9), 0, 5),
            Err(PlotError::TooManyTicks { .. })
        ));
    }

    #[test]
    fn linear_minor_ticks_sit_between_majors() {
        let t = ticks(Scale::Linear, 0.0, 1.0, Some(0.5), 4, 5).unwrap();
        assert_eq!(t.minors.len(), 8);
        assert!((t.minors[0] - 0.1).abs() < 1e-12);
        assert!(!t.minors.iter().any(|m| (m * 2.0).fract() == 0.0));
    }

    #[test]
    fn ranges_not_aligned_to_the_step() {
        let t = lin(0.3, 9.7);
        assert_eq!(majors(&t), vec![2.0, 4.0, 6.0, 8.0]);
    }

    #[test]
    fn decimal_log_labels_past_the_decimal_range_take_an_e() {
        use ordinate_model::Notation as N;
        let m = |s: &str| s.replace('-', "\u{2212}");
        assert_eq!(
            formatted(Scale::Log10, 1e-18, 1e-10, N::Decimal, None),
            ["1E-18", "1E-16", "1E-14", "1E-12", "1E-10"]
                .iter()
                .map(|s| m(s))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            formatted(Scale::Log10, 1e-5, 1.0, N::Decimal, None),
            ["1E-5", "1E-4", "0.001", "0.01", "0.1", "1"]
                .iter()
                .map(|s| m(s))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            formatted(Scale::Log10, 1e3, 1e5, N::Decimal, None),
            ["1000", "10000", "100000"]
        );
        assert_eq!(
            formatted(Scale::Log10, 1e9, 1e11, N::Decimal, None),
            ["1E9", "1E10", "1E11"]
        );
    }

    fn formatted(
        scale: Scale,
        from: f64,
        to: f64,
        notation: ordinate_model::Notation,
        decimals: Option<u8>,
    ) -> Vec<String> {
        let mut t = ticks(scale, from, to, None, 0, 6).unwrap();
        let f = ordinate_model::NumberFormat {
            decimals,
            decimal_comma: false,
            notation,
        };
        format_labels(&mut t.majors, 1.0, &f, scale != Scale::Linear);
        t.majors
            .iter()
            .map(|t| match &t.label.exponent {
                Some(e) => format!("{}^{e}", t.label.text),
                None => t.label.text.clone(),
            })
            .collect()
    }

    #[test]
    fn fixed_decimals_round_halves_away_from_zero() {
        use ordinate_model::Notation as N;
        let mut t = ticks(Scale::Linear, -0.5, 0.5, Some(0.5), 0, 3).unwrap();
        let f = ordinate_model::NumberFormat {
            decimals: Some(0),
            decimal_comma: false,
            notation: N::Decimal,
        };
        format_labels(&mut t.majors, 1.0, &f, false);
        let labels: Vec<&str> = t.majors.iter().map(|t| t.label.text.as_str()).collect();
        assert_eq!(labels, ["\u{2212}1", "0", "1"]);
        assert_eq!(
            formatted(Scale::Linear, 0.0, 0.25, N::Decimal, Some(1))[1],
            "0.1"
        );
    }

    #[test]
    fn scientific_with_e_as_origin_writes_it() {
        use ordinate_model::Notation as N;
        // `24104431__Agg-SSDPRollout_Fig7.opju` Graph3, two fixed decimals.
        assert_eq!(
            formatted(Scale::Linear, 1.0e9, 4.0e9, N::ScientificE, Some(2)),
            [
                "1.00E+9", "1.50E+9", "2.00E+9", "2.50E+9", "3.00E+9", "3.50E+9", "4.00E+9"
            ]
        );
        assert_eq!(
            formatted(Scale::Linear, 0.0, 0.002, N::ScientificE, None),
            [
                "0.0",
                "5.0E\u{2212}4",
                "1.0E\u{2212}3",
                "1.5E\u{2212}3",
                "2.0E\u{2212}3"
            ]
        );
    }

    #[test]
    fn notations_of_origin_tick_labels() {
        use ordinate_model::Notation as N;
        // Decimal on a log axis writes every decade as a decimal, also beyond 1000.
        assert_eq!(
            formatted(Scale::Log10, 0.1, 1e4, N::Decimal, None),
            ["0.1", "1", "10", "100", "1000", "10000"]
        );
        // Auto keeps powers of ten beyond 0.001 to 1000.
        assert_eq!(formatted(Scale::Log10, 0.1, 1e4, N::Auto, None)[5], "10^4");
        assert_eq!(
            formatted(Scale::Log10, 1.0, 1e4, N::Scientific, None),
            ["10^0", "10^1", "10^2", "10^3", "10^4"]
        );
        assert_eq!(
            formatted(Scale::Linear, 0.0, 0.005, N::Scientific, None),
            [
                "0.0",
                "1.0×10^\u{2212}3",
                "2.0×10^\u{2212}3",
                "3.0×10^\u{2212}3",
                "4.0×10^\u{2212}3",
                "5.0×10^\u{2212}3"
            ]
        );
        assert_eq!(
            formatted(Scale::Linear, 0.0, 60000.0, N::Engineering, None),
            ["0.0", "10.0k", "20.0k", "30.0k", "40.0k", "50.0k", "60.0k"]
        );
        assert_eq!(
            formatted(Scale::Linear, -250_000.0, 0.0, N::DecimalThousands, None),
            [
                "\u{2212}250,000",
                "\u{2212}200,000",
                "\u{2212}150,000",
                "\u{2212}100,000",
                "\u{2212}50,000",
                "0"
            ]
        );
        assert_eq!(
            formatted(Scale::Linear, 0.0, 0.002, N::Engineering, Some(2))[1],
            "500.00\u{b5}"
        );
        assert_eq!(thousands("1234567.25"), "1,234,567.25");
        assert_eq!(si_prefix(-6), Some("\u{b5}"));
        assert_eq!(si_prefix(27), None);
        assert_eq!(split_exp(-1500.0, 3), (-1.5, 3));
    }
}
