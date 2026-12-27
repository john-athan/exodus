//! Curve mathematics, signal processing and peak analysis, as pure functions over slices.
//!
//! The rule of this crate is the one of `exodus-fit`: an answer is either right, or it is an
//! error, or it carries a flag that says what is wrong with it. `docs/signal.md` lists the
//! definitions and the references.
//!
//! # Input data
//!
//! Every function that takes a curve takes a [`Curve`], built by [`Curve::new`] from two
//! columns. The constructor is the one place that decides what happens with awkward data:
//!
//! * A row is **missing** when X or Y is Origin's [`MISSING`], NaN or infinite. It is left
//!   out, and [`Curve::scatter`] puts a [`MISSING`] result back into its row.
//! * **Unsorted X** is sorted ascending (stable), and [`Curve::was_unsorted`] says so.
//! * **Duplicate X** is handled as [`Duplicates`] says: refused, averaged, or kept. A
//!   function that needs one Y for each X refuses kept duplicates.
//! * **Uneven spacing** is accepted wherever the mathematics allows it. The functions that
//!   need even spacing (all Fourier methods) refuse it with [`Error::Uneven`].
//!
//! Results that have no value at a place (outside the data of an interpolation, a division by
//! zero) hold [`MISSING`] there, never a guess.

// Index loops mirror the published formulas and are clearer than zipped iterators here.
#![allow(clippy::needless_range_loop)]

pub mod baseline;
pub mod calculus;
pub mod curves;
mod error;
pub mod fft;
pub mod interp;
pub mod peakfit;
pub mod peaks;
pub mod shapes;
pub mod smooth;
pub mod spectrum;

pub use error::Error;
pub use exodus_fit as fit;

/// Origin's missing value, the same double as `exodus_model::MISSING`.
pub const MISSING: f64 = -1.23456789e-300;

/// Whether a cell holds no usable number: [`MISSING`] (compared by bits), NaN or infinity.
pub fn is_missing(v: f64) -> bool {
    !v.is_finite() || v.to_bits() == MISSING.to_bits()
}

/// What [`Curve::new`] does with rows that share an X value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Duplicates {
    /// Return [`Error::Duplicate`].
    Refuse,
    /// Replace them by one point with the mean of their Y values.
    Mean,
    /// Keep every row as its own point (for fitting and LOWESS, which treat them as
    /// repeated observations).
    Keep,
}

/// A curve with finite values and ascending X, and the way back to the rows it came from.
#[derive(Clone, Debug)]
pub struct Curve {
    x: Vec<f64>,
    y: Vec<f64>,
    /// The point of each source row, `None` for a missing row.
    point_of_row: Vec<Option<usize>>,
    n_missing: usize,
    n_merged: usize,
    was_unsorted: bool,
    strict: bool,
}

impl Curve {
    /// Build a curve from two columns of the same length. See the crate documentation for
    /// what happens with missing, unsorted and duplicate values.
    pub fn new(x: &[f64], y: &[f64], duplicates: Duplicates) -> Result<Curve, Error> {
        if x.len() != y.len() {
            return Err(Error::Length {
                expected: x.len(),
                found: y.len(),
            });
        }
        let mut order: Vec<usize> = (0..x.len())
            .filter(|&i| !is_missing(x[i]) && !is_missing(y[i]))
            .collect();
        if order.is_empty() {
            return Err(Error::TooFew { need: 1, have: 0 });
        }
        let n_missing = x.len() - order.len();
        let was_unsorted = order.windows(2).any(|w| x[w[1]] < x[w[0]]);
        if was_unsorted {
            order.sort_by(|&a, &b| x[a].total_cmp(&x[b]));
        }
        let mut c = Curve {
            x: Vec::with_capacity(order.len()),
            y: Vec::with_capacity(order.len()),
            point_of_row: vec![None; x.len()],
            n_missing,
            n_merged: 0,
            was_unsorted,
            strict: true,
        };
        let mut count = 0usize;
        for &row in &order {
            let same = c.x.last() == Some(&x[row]);
            if same && duplicates == Duplicates::Refuse {
                return Err(Error::Duplicate { x: x[row], row });
            }
            if same && duplicates == Duplicates::Mean {
                count += 1;
                c.n_merged += 1;
                let last = c.y.last_mut().expect("a point exists when X repeats");
                *last += (y[row] - *last) / count as f64;
            } else {
                c.strict &= !same;
                count = 1;
                c.x.push(x[row]);
                c.y.push(y[row]);
            }
            c.point_of_row[row] = Some(c.x.len() - 1);
        }
        Ok(c)
    }

    pub fn x(&self) -> &[f64] {
        &self.x
    }

    pub fn y(&self) -> &[f64] {
        &self.y
    }

    /// Number of points. Never zero.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.x.len()
    }

    /// Rows of the source columns.
    pub fn n_rows(&self) -> usize {
        self.point_of_row.len()
    }

    /// Rows left out because X or Y was missing.
    pub fn n_missing(&self) -> usize {
        self.n_missing
    }

    /// Rows that were averaged into another point.
    pub fn n_merged(&self) -> usize {
        self.n_merged
    }

    /// Whether the rows were not in ascending X order.
    pub fn was_unsorted(&self) -> bool {
        self.was_unsorted
    }

    /// Put one value per point back into the source rows. Missing rows get [`MISSING`];
    /// rows that were merged share their point's value.
    pub fn scatter(&self, values: &[f64]) -> Vec<f64> {
        assert_eq!(values.len(), self.len(), "one value per point");
        self.point_of_row
            .iter()
            .map(|p| p.map_or(MISSING, |p| values[p]))
            .collect()
    }

    /// The point of a source row, `None` for a missing row.
    pub fn point_of_row(&self, row: usize) -> Option<usize> {
        self.point_of_row.get(row).copied().flatten()
    }

    /// The first source row of a point (for messages).
    fn row_of_point(&self, point: usize) -> usize {
        self.point_of_row
            .iter()
            .position(|p| *p == Some(point))
            .unwrap_or(0)
    }

    pub(crate) fn require(&self, need: usize) -> Result<(), Error> {
        if self.len() < need {
            return Err(Error::TooFew {
                need,
                have: self.len(),
            });
        }
        Ok(())
    }

    /// Refuse kept duplicates: the caller needs one Y for each X.
    pub(crate) fn require_strict(&self) -> Result<(), Error> {
        if !self.strict {
            let i = self.x.windows(2).position(|w| w[0] == w[1]).unwrap_or(0);
            return Err(Error::Duplicate {
                x: self.x[i],
                row: self.row_of_point(i + 1),
            });
        }
        Ok(())
    }

    /// The common X step, or `None` when X is not evenly spaced: every `x[i]` must lie
    /// within one millionth of a step of `x[0] + i * step`.
    pub fn step(&self) -> Option<f64> {
        uneven_point(&self.x).is_none().then(|| mean_step(&self.x))
    }

    pub(crate) fn require_even(&self) -> Result<f64, Error> {
        self.require(2)?;
        self.require_strict()?;
        match uneven_point(&self.x) {
            None => Ok(mean_step(&self.x)),
            Some(i) => Err(Error::Uneven {
                row: self.row_of_point(i),
                step: self.x[i] - self.x[i - 1],
                expected: mean_step(&self.x),
            }),
        }
    }
}

fn mean_step(x: &[f64]) -> f64 {
    if x.len() < 2 {
        return 0.0;
    }
    (x[x.len() - 1] - x[0]) / (x.len() - 1) as f64
}

/// The first point whose step from its neighbour differs from the mean step, if any point is
/// off the even grid.
fn uneven_point(x: &[f64]) -> Option<usize> {
    let h = mean_step(x);
    if h.is_nan() || h <= 0.0 {
        return (x.len() > 1).then_some(1);
    }
    let off = (1..x.len()).any(|i| (x[i] - (x[0] + i as f64 * h)).abs() > 1e-6 * h);
    off.then(|| {
        (1..x.len())
            .max_by(|&a, &b| {
                let d = |i: usize| (x[i] - x[i - 1] - h).abs();
                d(a).total_cmp(&d(b))
            })
            .unwrap_or(1)
    })
}
