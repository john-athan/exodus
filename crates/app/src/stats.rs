//! Statistics of worksheet cells for the inspector: count, missing, mean, standard deviation,
//! standard error, minimum, maximum, sum, median. Pure and tested against hand-computed values.
//!
//! The rules: only numbers count, and cells Origin masked are left out and counted apart.
//! Missing values (Origin's `--`, an empty cell) are counted apart, and so is text in a Text &
//! Numeric column. A value that is not a number (NaN) counts as missing. The figures are
//! those of `exodus_stats::describe`, the engine behind Describe and Compare, so both show the
//! same numbers. Where the engine refuses a column (a value beyond 1e70 or below 1e-70 in
//! size, or infinite), the figures that need its powers are left out with its sentence.

use exodus_model::{Cell, ColumnData, Mask, is_missing};
use exodus_stats::{Quantile, describe};
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// Numbers counted.
    pub n: usize,
    /// Missing values (and NaN).
    pub missing: usize,
    /// Text cells, not counted.
    pub text: usize,
    /// Cells Origin masked: left out of everything below, as Origin does.
    pub masked: usize,
    pub mean: Option<f64>,
    /// Sample standard deviation; needs two numbers.
    pub sd: Option<f64>,
    /// Standard error of the mean, `sd / sqrt(n)`.
    pub se: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub sum: Option<f64>,
    pub median: Option<f64>,
    /// Why mean, SD, SE and sum are missing although there are numbers.
    pub note: Option<String>,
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
    match describe(&values, Quantile::Origin, 0.95) {
        Ok(d) => {
            s.mean = Some(d.mean);
            s.sd = d.sd;
            s.se = d.se;
            s.min = Some(d.min);
            s.max = Some(d.max);
            s.sum = Some(d.sum);
            s.median = Some(d.median);
        }
        // The order statistics need no powers of the values.
        Err(why) => {
            values.sort_unstable_by(f64::total_cmp);
            s.min = values.first().copied();
            s.max = values.last().copied();
            s.median = Some(0.5 * values[(n - 1) / 2] + 0.5 * values[n / 2]);
            s.note = Some(why.to_string());
        }
    }
    s
}

/// The statistics of rows `rows` of a column. Rows past its end are not cells and not counted.
/// A masked cell is left out of every figure (a masked number, a masked missing cell and a
/// masked text alike) and counted in [`Stats::masked`].
pub fn of_column(data: &ColumnData, rows: Range<usize>, mask: &Mask) -> Stats {
    let mut values = Vec::new();
    let (mut missing, mut text) = (0, 0);
    let top = match data {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    };
    let shown = rows.start.min(top)..rows.end.min(top);
    let masked = mask.count_in(shown.clone());
    let keep = |row: usize| !mask.contains(row);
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
            for (i, &x) in v[r.clone()].iter().enumerate() {
                if keep(r.start + i) {
                    number(x, &mut values, &mut missing);
                }
            }
        }
        ColumnData::Mixed(v) => {
            let r = rows.start.min(v.len())..rows.end.min(v.len());
            for (i, c) in v[r.clone()].iter().enumerate() {
                if !keep(r.start + i) {
                    continue;
                }
                match c {
                    Cell::Number(x) => number(*x, &mut values, &mut missing),
                    Cell::Text(_) => text += 1,
                    Cell::Empty => missing += 1,
                }
            }
        }
        ColumnData::Text(v) => {
            let r = rows.start.min(v.len())..rows.end.min(v.len());
            text = v[r.clone()]
                .iter()
                .enumerate()
                .filter(|(i, s)| keep(r.start + i) && !s.is_empty())
                .count();
            missing = (r.end - r.start - masked) - text;
        }
    }
    Stats {
        masked,
        ..of(values, missing, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::MISSING;

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() <= 1e-12 * b.abs().max(1.0))
    }

    #[test]
    fn masked_cells_are_left_out_and_counted_apart() {
        // 1 2 3 4 100: with the 100 (row 5) and the missing cell (row 3) masked, the rest is
        // 1 2 4: mean 7/3; the missing cell is not counted as missing but as masked.
        let d = ColumnData::Numeric(vec![1.0, 2.0, exodus_model::MISSING, 4.0, 100.0]);
        let m = Mask::new(vec![2, 4]);
        let s = of_column(&d, 0..5, &m);
        assert_eq!((s.n, s.missing, s.masked), (3, 0, 2));
        assert_eq!(s.sum, Some(7.0));
        assert_eq!(s.max, Some(4.0));
        // Only the rows asked for count: rows 0 to 3 hold the masked missing cell.
        assert_eq!(of_column(&d, 0..3, &m).masked, 1);
        let all = of_column(&d, 0..5, &Mask::default());
        assert_eq!((all.n, all.missing, all.masked), (4, 1, 0));
        assert_eq!(all.max, Some(100.0));
        let t = ColumnData::Text(vec!["a".into(), "".into(), "b".into()]);
        let s = of_column(&t, 0..3, &Mask::new(vec![0]));
        assert_eq!((s.text, s.missing, s.masked), (1, 1, 1));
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
        let s = of_column(&d, 0..10, &Mask::default());
        assert_eq!((s.n, s.missing, s.text), (2, 2, 0));
        assert_eq!(s.mean, Some(2.0));
        let d = ColumnData::Mixed(vec![
            Cell::Number(2.0),
            Cell::Text("peak".into()),
            Cell::Empty,
            Cell::Number(MISSING),
            Cell::Number(6.0),
        ]);
        let s = of_column(&d, 0..5, &Mask::default());
        assert_eq!((s.n, s.missing, s.text), (2, 2, 1));
        assert_eq!(s.median, Some(4.0));
        // A range: rows 2 to 3 only.
        let s = of_column(&d, 1..3, &Mask::default());
        assert_eq!((s.n, s.missing, s.text), (0, 1, 1));
        assert_eq!(s.mean, None);
        let d = ColumnData::Text(vec!["a".into(), String::new()]);
        let s = of_column(&d, 0..2, &Mask::default());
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
        assert_eq!(of(vec![1e16, 1.0, 1.0, -1e16], 0, 0).sum, Some(2.0));
    }

    #[test]
    fn the_engine_reads_the_models_missing_value() {
        assert_eq!(exodus_stats::MISSING.to_bits(), MISSING.to_bits());
        assert!(exodus_stats::is_missing(MISSING));
    }

    #[test]
    fn values_the_engine_refuses_keep_their_order_statistics() {
        let s = of(vec![3e-90, 1e-90, 2e-90], 0, 0);
        assert_eq!(
            (s.min, s.median, s.max),
            (Some(1e-90), Some(2e-90), Some(3e-90))
        );
        assert_eq!((s.mean, s.sum), (None, None));
        assert!(s.note.is_some_and(|n| n.contains("1e-70")));
    }
}
