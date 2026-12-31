//! The levels and colours of a heatmap from its choices and its values.

use exodus_model::{ColorMap, Heat, HeatDraw, Levels, Rgba, Scheme, is_missing};

use super::tables;

/// The most bands a map is given.
pub const MAX_BANDS: usize = 256;

/// The colour at `t` from 0 (low) to 1 (high).
pub fn scheme_color(scheme: Scheme, t: f64) -> Rgba {
    let table: &[u32] = match scheme {
        Scheme::Viridis => &tables::VIRIDIS,
        Scheme::Cividis => &tables::CIVIDIS,
        Scheme::Magma => &tables::MAGMA,
        Scheme::Inferno => &tables::INFERNO,
        Scheme::Grey => &tables::GREY,
        Scheme::BlueRed => &tables::BLUE_RED,
    };
    let at = t.clamp(0.0, 1.0) * (table.len() - 1) as f64;
    let i = (at as usize).min(table.len() - 2);
    let f = at - i as f64;
    let part = |shift: u32| {
        let a = f64::from((table[i] >> shift) & 255);
        let b = f64::from((table[i + 1] >> shift) & 255);
        (a + f * (b - a)).round() as u8
    };
    Rgba(part(16), part(8), part(0), 255)
}

/// The colours of `map`'s own levels taken from `scheme`, evenly by band: what changing the
/// colour map of a heatmap read from a file does. The levels stay.
pub fn recolor(map: &ColorMap, scheme: Scheme) -> ColorMap {
    let n = map.fills.len();
    let color = |t: f64| Some(scheme_color(scheme, t));
    ColorMap {
        levels: map.levels.clone(),
        fills: (0..n)
            .map(|i| map.fills[i].and(color((i as f64 + 0.5) / n as f64)))
            .collect(),
        below: map.below.and(color(0.0)),
        above: map.above.and(color(1.0)),
        lines: None,
    }
}

/// `map` with its colours in the other order.
pub fn reversed(map: &ColorMap) -> ColorMap {
    let mut out = map.clone();
    out.fills.reverse();
    (out.below, out.above) = (map.above, map.below);
    out
}

/// The value at percent `p` of sorted `v`, linear between neighbours (numpy's default).
pub fn percentile(v: &[f64], p: f64) -> f64 {
    let at = (p / 100.0).clamp(0.0, 1.0) * (v.len() - 1) as f64;
    let i = at.floor() as usize;
    let j = (i + 1).min(v.len() - 1);
    v[i] + (at - i as f64) * (v[j] - v[i])
}

/// 1, 2, 2.5 or 5 times a power of ten, the smallest at least `raw`.
fn round_step(raw: f64) -> f64 {
    let p = 10f64.powf(raw.log10().floor());
    let m = raw / p;
    let m = [1.0, 2.0, 2.5, 5.0]
        .into_iter()
        .find(|&s| m <= s * (1.0 + 1e-9))
        .unwrap_or(10.0);
    m * p
}

/// The multiples `k * step` that enclose `lo` to `hi`, with the first `k`.
fn multiples(lo: f64, hi: f64, step: f64) -> Result<(i64, Vec<f64>), String> {
    let first = (lo / step + 1e-9).floor();
    let last = (hi / step - 1e-9).ceil().max(first + 1.0);
    let n = last - first;
    if !(n <= MAX_BANDS as f64 && first.abs() < 1e15) {
        return Err(format!(
            "that step makes more than {MAX_BANDS} bands; take a larger one"
        ));
    }
    let first = first as i64;
    Ok((
        first,
        (0..=n as i64).map(|k| (first + k) as f64 * step).collect(),
    ))
}

fn number_text(v: f64, step: f64) -> String {
    if v != 0.0 && !(1e-4..1e7).contains(&v.abs()) {
        return minus(format!("{v:.2E}"));
    }
    let decimals = (0..=8)
        .find(|&d| {
            let k = 10f64.powi(d);
            ((step * k).round() - step * k).abs() < 1e-6 * step * k
        })
        .unwrap_or(8) as usize;
    let text = format!("{v:.decimals$}");
    match text.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|b| b == b'0' || b == b'.') => rest.to_string(),
        _ => minus(text),
    }
}

/// With the minus sign the axes use.
fn minus(text: String) -> String {
    text.replace('-', "\u{2212}")
}

/// A level as text: four significant digits without trailing zeros. `largest` is the
/// largest level, against which a rounding rest near zero reads as zero.
pub fn level_text(v: f64, largest: f64) -> String {
    if v.abs() <= largest * 1e-9 {
        return "0".to_string();
    }
    if !(1e-4..1e7).contains(&v.abs()) {
        return minus(format!("{v:.2E}"));
    }
    let digits = (3 - v.abs().log10().floor() as i32).clamp(0, 9) as usize;
    let text = format!("{v:.digits$}");
    if text.contains('.') {
        minus(text.trim_end_matches('0').trim_end_matches('.').to_string())
    } else {
        minus(text)
    }
}

/// Round levels for a logarithmic scale from `lo` to `hi`: 1, 2 and 5 of each decade (1, 1.5,
/// 2, 3, 5 and 7 under a decade and a half), rounded outward, or ending at `lo` or `hi` where
/// percentiles cut there (`open`). A range too narrow for three of them takes even round
/// steps. The flags say which levels take a label.
fn log_levels(lo: f64, hi: f64, open: (bool, bool)) -> Result<(Vec<f64>, Vec<bool>), String> {
    let decades = (hi / lo).log10();
    let parts: &[f64] = if decades < 1.5 {
        &[1.0, 1.5, 2.0, 3.0, 5.0, 7.0]
    } else if decades <= 8.0 {
        &[1.0, 2.0, 5.0]
    } else {
        &[1.0]
    };
    let stride = (decades / 24.0).ceil().max(1.0) as i32;
    let (below, above) = (lo * (1.0 + 1e-9), hi * (1.0 - 1e-9));
    let mut round = Vec::new();
    let (first, last) = (
        lo.log10().floor() as i32 - stride,
        hi.log10().ceil() as i32 + stride,
    );
    for e in first..=last {
        if e.rem_euclid(stride) == 0 {
            // Through text, so that 2e-3 is the number nearest to it.
            round.extend(
                parts
                    .iter()
                    .filter_map(|m| format!("{m}e{e}").parse::<f64>().ok()),
            );
        }
    }
    let from = if open.0 {
        lo
    } else {
        round
            .iter()
            .rev()
            .find(|&&v| v <= below)
            .copied()
            .unwrap_or(lo)
    };
    let to = if open.1 {
        hi
    } else {
        round.iter().find(|&&v| v >= above).copied().unwrap_or(hi)
    };
    let mut levels = vec![from];
    levels.extend(
        round
            .into_iter()
            .filter(|&v| v > from * (1.0 + 1e-9) && v < to * (1.0 - 1e-9)),
    );
    levels.push(to);
    if levels.len() < 4 {
        let step = round_step((hi - lo) / 8.0);
        levels = multiples(lo, hi, step)?.1;
        levels.retain(|&v| v > 0.0);
        if open.0 || levels.first().is_none_or(|&v| v > below) {
            levels.retain(|&v| v > lo * (1.0 + 1e-9));
            levels.insert(0, lo);
        }
        if open.1 {
            levels.retain(|&v| v < hi * (1.0 - 1e-9));
            levels.push(hi);
        }
    }
    if levels.len() > MAX_BANDS + 1 {
        return Err("the values span too many decades for one scale".into());
    }
    // An open end keeps its label; a neighbour too near to it gives up its own.
    let span = (levels[levels.len() - 1] / levels[0]).ln();
    let n = levels.len();
    let power = |v: f64| (v.log10() - v.log10().round()).abs() < 1e-9;
    let labelled = (0..n)
        .map(|i| {
            let near = |j: usize| (levels[j] / levels[i]).ln().abs() < 0.05 * span;
            let end = i == 0 || i + 1 == n;
            let crowded = (i == 1 && near(0)) || (i + 2 == n && near(n - 1));
            // Too many to read: only the powers of ten stay.
            !crowded && (n <= 14 || end || power(levels[i]))
        })
        .collect();
    Ok((levels, labelled))
}

/// The colour map that `heat` makes of `values`, and the labels of its colour scale (empty for
/// the scale's own choice).
pub fn color_map(heat: &Heat, values: &[f64]) -> Result<(ColorMap, Vec<(usize, String)>), String> {
    let mut v: Vec<f64> = values
        .iter()
        .copied()
        .filter(|&v| v.is_finite() && !is_missing(v) && (!heat.log || v > 0.0))
        .collect();
    if v.is_empty() {
        return Err(if heat.log {
            "no value above zero for a logarithmic scale".into()
        } else {
            "there is no value to colour".into()
        });
    }
    v.sort_unstable_by(f64::total_cmp);
    let (cut_lo, cut_hi) = heat.clip;
    if !(cut_lo >= 0.0 && cut_hi >= 0.0 && cut_lo + cut_hi < 100.0) {
        return Err("the percentiles cut everything".into());
    }
    let mut lo = percentile(&v, cut_lo);
    let mut hi = percentile(&v, 100.0 - cut_hi);
    let diverging = heat.scheme == Scheme::BlueRed && !heat.log;
    if heat.scheme == Scheme::BlueRed && heat.log {
        return Err("the diverging map takes a linear scale".into());
    }
    if diverging {
        let half = (hi - heat.centre).abs().max((heat.centre - lo).abs());
        (lo, hi) = (heat.centre - half, heat.centre + half);
    }
    if hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater) {
        let d = if lo == 0.0 { 0.5 } else { lo.abs() * 0.5 };
        (lo, hi) = if heat.log {
            (lo / 2.0, lo * 2.0)
        } else {
            (lo - d, hi + d)
        };
    }
    let even = |from: f64, to: f64, n: usize| -> Result<Vec<f64>, String> {
        if n == 0 || n > MAX_BANDS {
            return Err(format!("1 to {MAX_BANDS} bands"));
        }
        if !(to > from && from.is_finite() && to.is_finite()) {
            return Err("the levels must run from a smaller number to a larger one".into());
        }
        if heat.log && from <= 0.0 {
            return Err("a logarithmic scale starts above zero".into());
        }
        Ok((0..=n)
            .map(|i| {
                let t = i as f64 / n as f64;
                match (i, heat.log) {
                    (0, _) => from,
                    (i, _) if i == n => to,
                    (_, true) => from * (to / from).powf(t),
                    (_, false) => from + t * (to - from),
                }
            })
            .collect())
    };
    let cells = heat.draw == HeatDraw::Cells;
    let mut labels = Vec::new();
    let levels = match heat.levels {
        Levels::Auto if heat.log => {
            let (round, labelled) = log_levels(lo, hi, (cut_lo > 0.0, cut_hi > 0.0))?;
            // Cells take four bands to each round level, so they read as continuous.
            let split = if cells && round.len() * 4 <= MAX_BANDS {
                4
            } else {
                1
            };
            let mut levels = vec![round[0]];
            for w in round.windows(2) {
                levels
                    .extend((1..split).map(|k| w[0] * (w[1] / w[0]).powf(k as f64 / split as f64)));
                levels.push(w[1]);
            }
            let largest = round[round.len() - 1];
            labels = (0..round.len())
                .filter(|&i| labelled[i])
                .map(|i| (i * split, level_text(round[i], largest)))
                .collect();
            levels
        }
        Levels::Auto => {
            // Cells take four bands to each labelled step, so they read as continuous.
            let parts: i64 = if cells { 4 } else { 1 };
            let step = round_step((hi - lo) / if cells { 8.0 } else { 9.0 });
            let sub = step / parts as f64;
            let (first, levels) = multiples(lo, hi, sub)?;
            let every = if cells {
                parts
            } else {
                levels.len().div_ceil(8) as i64
            };
            labels = (0..levels.len())
                .filter(|&i| (first + i as i64).rem_euclid(every) == 0)
                .map(|i| (i, number_text(levels[i], step)))
                .collect();
            levels
        }
        Levels::Count(n) => even(lo, hi, n)?,
        Levels::Between { from, to, count } => even(from, to, count)?,
        Levels::Step(step) => {
            if heat.log {
                return Err("a logarithmic scale takes a number of levels, not a step".into());
            }
            if !(step > 0.0 && step.is_finite()) {
                return Err("the step must be above zero".into());
            }
            let (_, levels) = multiples(lo, hi, step)?;
            let every = levels.len().div_ceil(8);
            labels = (0..levels.len())
                .step_by(every)
                .map(|i| (i, number_text(levels[i], step)))
                .collect();
            levels
        }
    };
    let (first, last) = (levels[0], levels[levels.len() - 1]);
    let place = |x: f64| {
        let t = if diverging {
            let half = (last - heat.centre).abs().max((heat.centre - first).abs());
            0.5 + (x - heat.centre) / (2.0 * half)
        } else if heat.log {
            (x / first).ln() / (last / first).ln()
        } else {
            (x - first) / (last - first)
        };
        if heat.reverse { 1.0 - t } else { t }
    };
    let color = |x: f64| Some(scheme_color(heat.scheme, place(x)));
    let middle = |a: f64, b: f64| {
        if heat.log {
            (a * b).sqrt()
        } else {
            (a + b) / 2.0
        }
    };
    if labels.is_empty() {
        let largest = first.abs().max(last.abs());
        labels = (0..levels.len())
            .step_by(levels.len().div_ceil(if cells { 9 } else { 11 }))
            .map(|i| (i, level_text(levels[i], largest)))
            .collect();
    }
    let map = ColorMap {
        fills: levels
            .windows(2)
            .map(|w| color(middle(w[0], w[1])))
            .collect(),
        below: color(first),
        above: color(last),
        levels,
        lines: None,
    };
    Ok((map, labels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_round_clipped_and_centred() {
        let values: Vec<f64> = (0..=100).map(|i| f64::from(i) / 10.0).collect();
        let mut heat = Heat::default();
        let (map, labels) = color_map(&heat, &values).unwrap();
        assert_eq!((map.levels[0], map.levels[map.fills.len()]), (0.0, 10.0));
        assert_eq!(labels.first().unwrap().1, "0");
        heat.draw = HeatDraw::Filled;
        heat.levels = Levels::Step(3.0);
        assert_eq!(
            color_map(&heat, &values).unwrap().0.levels,
            [0.0, 3.0, 6.0, 9.0, 12.0]
        );
        heat.levels = Levels::Count(4);
        heat.clip = (10.0, 20.0);
        assert_eq!(
            color_map(&heat, &values).unwrap().0.levels,
            [1.0, 2.75, 4.5, 6.25, 8.0]
        );
        heat.clip = (0.0, 0.0);
        heat.scheme = Scheme::BlueRed;
        heat.centre = 2.0;
        assert_eq!(
            color_map(&heat, &values).unwrap().0.levels,
            [-6.0, -2.0, 2.0, 6.0, 10.0]
        );
        heat.log = true;
        assert!(color_map(&heat, &values).is_err());
        heat.scheme = Scheme::Viridis;
        heat.levels = Levels::Between {
            from: 1.0,
            to: 100.0,
            count: 2,
        };
        assert_eq!(
            color_map(&heat, &values).unwrap().0.levels,
            [1.0, 10.0, 100.0]
        );
        heat.levels = Levels::Step(1.0);
        assert!(color_map(&heat, &values).is_err());
    }

    #[test]
    fn logarithmic_levels_are_round_with_a_real_minus() {
        let heat = |levels, clip| Heat {
            draw: HeatDraw::Filled,
            log: true,
            levels,
            clip,
            ..Heat::default()
        };
        let of = |v: &[f64], clip| color_map(&heat(Levels::Auto, clip), v).unwrap().0.levels;
        // Three decades: 1, 2, 5, the ends rounded outward; no place for zero or below.
        assert_eq!(
            of(&[-3.0, 0.0, 1.3, 40.0, 800.0], (0.0, 0.0)),
            [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0]
        );
        // Under a decade and a half.
        assert_eq!(
            of(&[5.775, 30.0, 86.0], (0.0, 0.0)),
            [5.0, 7.0, 10.0, 15.0, 20.0, 30.0, 50.0, 70.0, 100.0]
        );
        // A percentile cut is an open end.
        let v: Vec<f64> = (1..=101).map(f64::from).collect();
        let cut = of(&v, (10.0, 10.0));
        assert_eq!((cut[0], cut[cut.len() - 1]), (11.0, 91.0));
        // Too narrow for round logarithmic levels: even round steps.
        assert_eq!(of(&[100.0, 104.0], (0.0, 0.0)).first(), Some(&100.0));
        assert_eq!(level_text(-2.5, 10.0), "\u{2212}2.5");
        assert_eq!(number_text(-4.0, 2.0), "\u{2212}4");
    }
}
