//! Functions of whole columns: statistics (`mean`, `sd`, ...), the running sum, differences,
//! interpolation and Origin's `data(a, b, step)`. Their arguments are evaluated for every row
//! of the columns they read, once, before the formula runs row by row.
//!
//! The names and rules are Origin's: `total` is the sum of a column and `sum` its running sum.
//! Missing values (and NaN) are left out of the statistics.

use exodus_model::MISSING;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VecFn {
    Total,
    Mean,
    /// Sample standard deviation (N - 1).
    Sd,
    Min,
    Max,
    Median,
    /// The running sum, as Origin's `sum` in a column formula.
    Sum,
    /// `x[k+1] - x[k]`; the last row is missing.
    Diff,
    /// `data(a, b, step)`: a, a + step, ... up to b.
    Data,
    /// `interp(x, xs, ys)`: linear, extrapolated from the two end points.
    Interp,
}

pub(crate) const ALL: [VecFn; 10] = [
    VecFn::Total,
    VecFn::Mean,
    VecFn::Sd,
    VecFn::Min,
    VecFn::Max,
    VecFn::Median,
    VecFn::Sum,
    VecFn::Diff,
    VecFn::Data,
    VecFn::Interp,
];

/// The most values `data(...)` makes: the rows the files hold.
const MAX_DATA: f64 = (1u32 << 22) as f64;

impl VecFn {
    pub fn name(self) -> &'static str {
        match self {
            VecFn::Total => "total",
            VecFn::Mean => "mean",
            VecFn::Sd => "sd",
            VecFn::Min => "min",
            VecFn::Max => "max",
            VecFn::Median => "median",
            VecFn::Sum => "sum",
            VecFn::Diff => "diff",
            VecFn::Data => "data",
            VecFn::Interp => "interp",
        }
    }

    /// The function `name(...)` with `args` arguments means, if it is one of these. `min` and
    /// `max` of two or more values are the row by row ones.
    pub fn by_name(name: &str, args: usize) -> Option<VecFn> {
        let f = match name.to_ascii_lowercase().as_str() {
            "stddev" => VecFn::Sd,
            "average" => VecFn::Mean,
            n => ALL.iter().copied().find(|f| f.name() == n)?,
        };
        (args < 2 || !matches!(f, VecFn::Min | VecFn::Max)).then_some(f)
    }

    /// Why `n` arguments are wrong, if they are.
    pub(crate) fn arity_refusal(self, n: usize) -> Option<&'static str> {
        match self {
            VecFn::Data if !(2..=3).contains(&n) => Some("data takes first, last and step"),
            VecFn::Interp if n != 3 => Some("interp takes x, the x column and the y column"),
            VecFn::Data | VecFn::Interp => None,
            _ if n != 1 => Some("this takes one column"),
            _ => None,
        }
    }
}

/// A vector function after its arguments were evaluated.
#[derive(Debug)]
pub(crate) enum Ready {
    /// One value for every row.
    Scalar(f64),
    /// A value per row; rows past the end are missing.
    Rows(Vec<f64>),
    /// The points `interp` reads, sorted by x.
    Table(Vec<(f64, f64)>),
}

fn number(x: f64) -> bool {
    x.to_bits() != MISSING.to_bits() && x.is_finite()
}

/// `f` of the argument values `args` (one vector per argument).
pub(crate) fn prepare(f: VecFn, args: Vec<Vec<f64>>) -> Ready {
    let mut args = args.into_iter();
    let first = args.next().unwrap_or_default();
    let numbers = || first.iter().copied().filter(|&x| number(x));
    let n = numbers().count();
    // Compensated, so large and close values keep their digits.
    let total = || {
        let (mut s, mut c) = (0.0f64, 0.0f64);
        for x in numbers() {
            let t = s + x;
            c += if s.abs() >= x.abs() {
                (s - t) + x
            } else {
                (x - t) + s
            };
            s = t;
        }
        s + c
    };
    let scalar = |v: Option<f64>| Ready::Scalar(v.filter(|_| n > 0).unwrap_or(MISSING));
    match f {
        VecFn::Total => scalar(Some(total())),
        VecFn::Mean => scalar(Some(total() / n as f64)),
        VecFn::Sd => {
            let mean = total() / n as f64;
            let ss: f64 = numbers().map(|x| (x - mean) * (x - mean)).sum();
            scalar((n >= 2).then(|| (ss / (n as f64 - 1.0)).sqrt()))
        }
        VecFn::Min => scalar(numbers().reduce(f64::min)),
        VecFn::Max => scalar(numbers().reduce(f64::max)),
        VecFn::Median => {
            let mut v: Vec<f64> = numbers().collect();
            v.sort_unstable_by(f64::total_cmp);
            scalar((n > 0).then(|| {
                if n % 2 == 1 {
                    v[n / 2]
                } else {
                    (v[n / 2 - 1] + v[n / 2]) / 2.0
                }
            }))
        }
        VecFn::Sum => {
            let mut run = 0.0;
            Ready::Rows(
                first
                    .iter()
                    .map(|&x| {
                        if number(x) {
                            run += x;
                            run
                        } else {
                            MISSING
                        }
                    })
                    .collect(),
            )
        }
        VecFn::Diff => Ready::Rows(
            first
                .windows(2)
                .map(|w| {
                    if number(w[0]) && number(w[1]) {
                        w[1] - w[0]
                    } else {
                        MISSING
                    }
                })
                .collect(),
        ),
        VecFn::Data => {
            let one = |v: Option<Vec<f64>>| v.and_then(|v| v.first().copied());
            let a = first.first().copied().unwrap_or(MISSING);
            let b = one(args.next()).unwrap_or(MISSING);
            let step = one(args.next()).unwrap_or(1.0);
            let count = ((b - a) / step + 1e-9).floor() + 1.0;
            if !(number(a) && number(b) && number(step) && (1.0..=MAX_DATA).contains(&count)) {
                return Ready::Rows(Vec::new());
            }
            Ready::Rows((0..count as usize).map(|k| a + k as f64 * step).collect())
        }
        VecFn::Interp => {
            // The x argument is evaluated row by row; these are the table's columns.
            let ys = args.next().unwrap_or_default();
            let mut t: Vec<(f64, f64)> = first
                .into_iter()
                .zip(ys)
                .filter(|&(x, y)| number(x) && number(y))
                .collect();
            t.sort_by(|a, b| a.0.total_cmp(&b.0));
            // Two points of one x give no single value.
            if t.windows(2).any(|w| w[0].0 == w[1].0) {
                t.clear();
            }
            Ready::Table(t)
        }
    }
}

/// The value at `x` of the straight line between the neighbours of `x` in `t`, or through
/// the two points of the nearer end.
pub(crate) fn interpolate(t: &[(f64, f64)], x: f64) -> f64 {
    if t.len() < 2 || !number(x) {
        return MISSING;
    }
    let k = t.partition_point(|p| p.0 < x).clamp(1, t.len() - 1);
    let ((x0, y0), (x1, y1)) = (t[k - 1], t[k]);
    if x == x1 {
        return y1;
    }
    y0 + (x - x0) * (y1 - y0) / (x1 - x0)
}
