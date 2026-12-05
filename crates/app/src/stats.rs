//! Statistics of worksheet cells for the inspector: count, missing, mean, standard deviation,
//! standard error, minimum, maximum, sum, median. Pure and tested against hand-computed values.
//!
//! The rules: only numbers count. Missing values (Origin's `--`, an empty cell) are counted
//! apart, and so is text in a Text & Numeric column. A value that is not a number (NaN) counts
//! as missing. Sums are compensated (Neumaier), the variance is the two-pass sample variance
//! (divided by N - 1), so a column of large, close values keeps its digits.

use ordinate_model::{Cell, ColumnData, is_missing};
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// Numbers counted.
    pub n: usize,
    /// Missing values (and NaN).
    pub missing: usize,
    /// Text cells, not counted.
    pub text: usize,
    pub mean: Option<f64>,
    /// Sample standard deviation; needs two numbers.
    pub sd: Option<f64>,
    /// Standard error of the mean, `sd / sqrt(n)`.
    pub se: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub sum: Option<f64>,
    pub median: Option<f64>,
}

/// Neumaier's compensated sum.
fn sum(values: &[f64]) -> f64 {
    let (mut s, mut c) = (0.0f64, 0.0f64);
    for &x in values {
        let t = s + x;
        if s.abs() >= x.abs() {
            c += (s - t) + x;
        } else {
            c += (x - t) + s;
        }
        s = t;
    }
    s + c
}

/// The statistics of `values` (numbers only), with `missing` and `text` cells beside them.
pub fn of(mut values: Vec<f64>, missing: usize, text: usize) -> Stats {
    let n = values.len();
    let mut s = Stats {
        n,
        missing,
        text,
        ..Stats::default()
    };
    if n == 0 {
        return s;
    }
    let total = sum(&values);
    let mean = total / n as f64;
    s.sum = Some(total);
    s.mean = Some(mean);
    if n > 1 && mean.is_finite() {
        let dev: Vec<f64> = values.iter().map(|x| (x - mean) * (x - mean)).collect();
        let sd = (sum(&dev) / (n - 1) as f64).sqrt();
        s.sd = Some(sd);
        s.se = Some(sd / (n as f64).sqrt());
    }
    values.sort_by(f64::total_cmp);
    s.min = values.first().copied();
    s.max = values.last().copied();
    s.median = Some(if n % 2 == 1 {
        values[n / 2]
    } else {
        // The midpoint of the two middle values, computed so it cannot overflow.
        let (a, b) = (values[n / 2 - 1], values[n / 2]);
        a + (b - a) / 2.0
    });
    s
}

/// The statistics of rows `rows` of a column. Rows past its end are not cells and not counted.
pub fn of_column(data: &ColumnData, rows: Range<usize>) -> Stats {
    let mut values = Vec::new();
    let (mut missing, mut text) = (0, 0);
    let number = |x: f64, values: &mut Vec<f64>, missing: &mut usize| {
        if is_missing(x) || x.is_nan() {
            *missing += 1;
        } else {
            values.push(x);
        }
    };
    match data {
        ColumnData::Numeric(v) => {
            let r = rows.start.min(v.len())..rows.end.min(v.len());
            for &x in &v[r] {
                number(x, &mut values, &mut missing);
            }
        }
        ColumnData::Mixed(v) => {
            let r = rows.start.min(v.len())..rows.end.min(v.len());
            for c in &v[r] {
                match c {
                    Cell::Number(x) => number(*x, &mut values, &mut missing),
                    Cell::Text(_) => text += 1,
                    Cell::Empty => missing += 1,
                }
            }
        }
        ColumnData::Text(v) => {
            let r = rows.start.min(v.len())..rows.end.min(v.len());
            text = v[r].iter().filter(|s| !s.is_empty()).count();
            missing = rows.end.min(v.len()) - rows.start.min(v.len()) - text;
        }
    }
    of(values, missing, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ordinate_model::MISSING;

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() <= 1e-12 * b.abs().max(1.0))
    }

    #[test]
    fn hand_computed_values() {
        // 2 4 4 4 5 5 7 9: sum 40, mean 5, squared deviations 9+1+1+1+0+0+4+16 = 32,
        // sample variance 32/7, median (4+5)/2.
        let s = of(vec![2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0], 0, 0);
        assert_eq!(s.n, 8);
        assert_eq!(s.sum, Some(40.0));
        assert_eq!(s.mean, Some(5.0));
        assert!(close(s.sd, (32.0f64 / 7.0).sqrt()));
        assert!(close(s.se, (32.0f64 / 7.0).sqrt() / 8f64.sqrt()));
        assert_eq!((s.min, s.max), (Some(2.0), Some(9.0)));
        assert_eq!(s.median, Some(4.5));
        // Odd count: the middle value. 1 3 8: mean 4, deviations 9+1+16 = 26, variance 13.
        let s = of(vec![8.0, 1.0, 3.0], 0, 0);
        assert_eq!(s.median, Some(3.0));
        assert_eq!(s.mean, Some(4.0));
        assert!(close(s.sd, 13f64.sqrt()));
    }

    #[test]
    fn missing_and_text_are_counted_apart() {
        let d = ColumnData::Numeric(vec![1.0, MISSING, 3.0, f64::NAN]);
        let s = of_column(&d, 0..10);
        assert_eq!((s.n, s.missing, s.text), (2, 2, 0));
        assert_eq!(s.mean, Some(2.0));
        let d = ColumnData::Mixed(vec![
            Cell::Number(2.0),
            Cell::Text("peak".into()),
            Cell::Empty,
            Cell::Number(MISSING),
            Cell::Number(6.0),
        ]);
        let s = of_column(&d, 0..5);
        assert_eq!((s.n, s.missing, s.text), (2, 2, 1));
        assert_eq!(s.median, Some(4.0));
        // A range: rows 2 to 3 only.
        let s = of_column(&d, 1..3);
        assert_eq!((s.n, s.missing, s.text), (0, 1, 1));
        assert_eq!(s.mean, None);
        let d = ColumnData::Text(vec!["a".into(), String::new()]);
        let s = of_column(&d, 0..2);
        assert_eq!((s.n, s.missing, s.text), (0, 1, 1));
    }

    #[test]
    fn one_value_has_no_spread_and_none_has_nothing() {
        let s = of(vec![3.5], 1, 0);
        assert_eq!(
            (s.mean, s.median, s.sd, s.se),
            (Some(3.5), Some(3.5), None, None)
        );
        assert_eq!(of(Vec::new(), 4, 0).sum, None);
    }

    #[test]
    fn large_close_values_keep_their_digits() {
        // Naive one-pass variance loses everything here; two passes give exactly 1/3 * 3/2.
        let v: Vec<f64> = [1.0, 2.0, 3.0].iter().map(|x| 1e9 + x).collect();
        let s = of(v, 0, 0);
        assert!(close(s.sd, 1.0));
        assert_eq!(s.mean, Some(1e9 + 2.0));
        // Compensated: 1e16 + 1 + 1 - 1e16 is 2, not 0.
        assert_eq!(sum(&[1e16, 1.0, 1.0, -1e16]), 2.0);
    }
}
