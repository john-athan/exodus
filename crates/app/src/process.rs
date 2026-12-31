//! The curve operations of the Process panel, as pure functions from columns to columns.
//! The engine is `exodus-signal`; this module picks its input rows, names the results and
//! says in words how they were made. Each operation is a plain [`Op`] value, so a formula
//! function can call [`run`] with the same value later.

use exodus_model::{Cell, Column, ColumnData, MISSING, Worksheet};
use exodus_signal::baseline::{self, Baseline};
use exodus_signal::curves::{self, Normalization, Operation};
use exodus_signal::interp::{Interpolator, Method};
use exodus_signal::spectrum::{self, Detrend, Edge, Window as Taper};
use exodus_signal::{Curve, Duplicates, calculus, is_missing, smooth};

/// One curve read from a sheet: a value of X and of Y for every row, `MISSING` where the
/// cell is empty, holds text or is masked.
#[derive(Clone, Debug, Default)]
pub struct Series {
    /// The Y column's short name.
    pub column: String,
    /// Its long name, or the short one.
    pub label: String,
    pub units: String,
    pub x_label: String,
    pub x_units: String,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// Rows left out because they are masked.
    pub masked: usize,
}

/// A cell of a numeric or Text & Numeric column.
fn number(c: &Column, row: usize) -> f64 {
    match &c.data {
        ColumnData::Numeric(v) => v.get(row).copied().unwrap_or(MISSING),
        ColumnData::Mixed(v) => match v.get(row) {
            Some(Cell::Number(n)) => *n,
            _ => MISSING,
        },
        ColumnData::Text(_) => MISSING,
    }
}

fn named(c: &Column) -> String {
    if c.long_name.is_empty() {
        c.name.clone()
    } else {
        c.long_name.clone()
    }
}

impl Series {
    /// Column `y` of `ws` against column `x`; without one, against the column's sampling
    /// interval or the row numbers, as it is drawn ([`Column::row_x`]).
    pub fn read(ws: &Worksheet, x: Option<usize>, y: usize) -> Result<Series, String> {
        let yc = ws.columns.get(y).ok_or("The column is no longer there")?;
        let xc = x.and_then(|x| ws.columns.get(x));
        if matches!(yc.data, ColumnData::Text(_)) {
            return Err(format!("{} holds text, not numbers", yc.name));
        }
        if let Some(c) = xc.filter(|c| matches!(c.data, ColumnData::Text(_))) {
            return Err(format!("The X column {} holds text, not numbers", c.name));
        }
        let rows = crate::sheetedit::len(&yc.data);
        let mut s = Series {
            column: yc.name.clone(),
            label: named(yc),
            units: yc.units.clone(),
            x_label: xc.map_or_else(
                || if yc.sampling.is_some() { "X" } else { "Row" }.into(),
                named,
            ),
            x_units: xc.map_or_else(String::new, |c| c.units.clone()),
            ..Series::default()
        };
        for row in 0..rows {
            let masked = yc.mask.contains(row) || xc.is_some_and(|c| c.mask.contains(row));
            s.masked += usize::from(masked);
            s.x.push(match xc {
                _ if masked => MISSING,
                Some(c) => number(c, row),
                None => yc.row_x(row),
            });
            s.y.push(if masked { MISSING } else { number(yc, row) });
        }
        Ok(s)
    }

    /// The curve, rows of one X averaged.
    pub fn curve(&self) -> Result<Curve, String> {
        Curve::new(&self.x, &self.y, Duplicates::Mean).map_err(|e| e.to_string())
    }

    /// What was done to the rows before computing, for the comments cell.
    fn notes(&self, c: &Curve) -> Vec<String> {
        let mut out = Vec::new();
        if self.masked > 0 {
            out.push(format!("{} masked rows left out", self.masked));
        }
        if c.n_merged() > 0 {
            out.push(format!("{} rows with a repeated X averaged", c.n_merged()));
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BaseMethod {
    /// A constant fitted together with the peaks (peak workspace only).
    #[default]
    Constant,
    /// A line fitted together with the peaks (peak workspace only).
    Linear,
    /// Nothing: the data lie on zero.
    Zero,
    Anchors,
    Polynomial,
    Als,
    Arpls,
    RubberBand,
    Shirley,
}

impl BaseMethod {
    pub const ALL: [BaseMethod; 9] = [
        Self::Constant,
        Self::Linear,
        Self::Zero,
        Self::Anchors,
        Self::Polynomial,
        Self::Als,
        Self::Arpls,
        Self::RubberBand,
        Self::Shirley,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Constant => "Constant",
            Self::Linear => "Line",
            Self::Zero => "None",
            Self::Anchors => "Anchors",
            Self::Polynomial => "Polynomial",
            Self::Als => "ALS",
            Self::Arpls => "arPLS",
            Self::RubberBand => "Rubber band",
            Self::Shirley => "Shirley",
        }
    }
    /// The degree of the polynomial fitted with the peaks.
    pub fn fitted_degree(self) -> Option<usize> {
        match self {
            Self::Constant => Some(0),
            Self::Linear => Some(1),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BaselineSpec {
    pub method: BaseMethod,
    pub degree: usize,
    pub lambda: f64,
    pub p: f64,
    /// Points `(x, y)` the anchor baseline runs through, in any order.
    pub anchors: Vec<(f64, f64)>,
}

impl Default for BaselineSpec {
    fn default() -> Self {
        BaselineSpec {
            method: BaseMethod::Arpls,
            degree: 3,
            lambda: 1e5,
            p: 0.01,
            anchors: Vec::new(),
        }
    }
}

impl BaselineSpec {
    pub fn words(&self) -> String {
        match self.method {
            BaseMethod::Constant => "constant baseline fitted with the peaks".into(),
            BaseMethod::Linear => "straight baseline fitted with the peaks".into(),
            BaseMethod::Zero => "no baseline".into(),
            BaseMethod::Anchors => format!("baseline through {} anchors", self.anchors.len()),
            BaseMethod::Polynomial => {
                format!("iterative polynomial baseline, degree {}", self.degree)
            }
            BaseMethod::Als => format!("ALS baseline, lambda {:e}, p {}", self.lambda, self.p),
            BaseMethod::Arpls => format!("arPLS baseline, lambda {:e}", self.lambda),
            BaseMethod::RubberBand => "rubber band baseline".into(),
            BaseMethod::Shirley => "Shirley background between the ends".into(),
        }
    }
}

/// The baseline at every point of `c`, and whether it may be used (an iteration that did not
/// converge may not).
pub fn baseline_of(c: &Curve, s: &BaselineSpec) -> Result<(Vec<f64>, Option<String>), String> {
    let done = |b: Baseline| {
        let bad = (!b.converged).then(|| {
            format!(
                "The baseline did not converge after {} passes. It is not a result: change \
                 its settings.",
                b.iterations
            )
        });
        (b.values, bad)
    };
    let e = |e: exodus_signal::Error| e.to_string();
    Ok(match s.method {
        BaseMethod::Constant | BaseMethod::Linear | BaseMethod::Zero => (vec![0.0; c.len()], None),
        BaseMethod::Anchors => {
            if s.anchors.len() < 2 {
                return Err("The anchor baseline needs two anchors or more".into());
            }
            (
                baseline::anchors(c, &s.anchors, Method::Monotone, true).map_err(e)?,
                None,
            )
        }
        BaseMethod::Polynomial => done(baseline::polynomial(c, s.degree, 1e-3, 500).map_err(e)?),
        BaseMethod::Als => done(baseline::als(c, s.lambda, s.p, 100).map_err(e)?),
        BaseMethod::Arpls => done(baseline::arpls(c, s.lambda, 1e-3, 100).map_err(e)?),
        BaseMethod::RubberBand => (baseline::rubber_band(c).map_err(e)?, None),
        BaseMethod::Shirley => {
            let (a, z) = (c.x()[0], c.x()[c.len() - 1]);
            done(
                baseline::shirley(c, a, z, 3, 1e-6, 100)
                    .map_err(e)?
                    .baseline,
            )
        }
    })
}

/// One operation with its parameters.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    SavitzkyGolay {
        window: usize,
        order: usize,
    },
    MovingAverage {
        window: usize,
    },
    Median {
        window: usize,
    },
    Lowess {
        fraction: f64,
        passes: usize,
    },
    LowPass {
        cutoff: f64,
        order: u32,
    },
    /// `window` 0: central differences; else the slope of a Savitzky-Golay fit of order 3.
    Differentiate {
        window: usize,
    },
    Integrate,
    /// `points` 0: onto the X of another curve; else onto that many evenly spaced X.
    Interpolate {
        method: Method,
        points: usize,
    },
    Normalize {
        how: Normalization,
    },
    Average {
        method: Method,
    },
    Subtract {
        method: Method,
    },
    Divide {
        method: Method,
    },
    Spectrum {
        psd: bool,
        taper: Taper,
        detrend: Detrend,
    },
    Baseline {
        spec: BaselineSpec,
        subtract: bool,
    },
}

/// A new column of a result.
#[derive(Clone, Debug, PartialEq)]
pub struct OutCol {
    pub long_name: String,
    pub units: String,
    pub comments: String,
    pub values: Vec<f64>,
}

/// Where the results belong in the graph they came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Same quantity as the data: a curve over them.
    Overlay,
    /// Another quantity or another X: a graph of its own.
    NewGraph,
}

#[derive(Clone, Debug)]
pub struct Out {
    /// The X column of the results, when it is not the source's.
    pub x: Option<OutCol>,
    /// The first one is the curve to draw. Without `x`, one value per source row.
    pub y: Vec<OutCol>,
    pub place: Place,
    /// Things to know before using the numbers. Written into the comments.
    pub warnings: Vec<String>,
    /// Why this must not be applied.
    pub blocked: Option<String>,
}

pub const METHODS: [Method; 4] = [
    Method::Linear,
    Method::Monotone,
    Method::NaturalSpline,
    Method::Akima,
];
pub const TAPERS: [Taper; 6] = [
    Taper::Rectangular,
    Taper::Hann,
    Taper::Hamming,
    Taper::Blackman,
    Taper::BlackmanHarris,
    Taper::FlatTop,
];
pub const DETRENDS: [Detrend; 3] = [Detrend::None, Detrend::Mean, Detrend::Linear];

pub fn method_name(m: Method) -> &'static str {
    match m {
        Method::Linear => "linear",
        Method::Monotone => "monotone",
        Method::NaturalSpline => "natural spline",
        Method::Akima => "Akima",
    }
}

pub fn taper_name(t: Taper) -> &'static str {
    match t {
        Taper::Rectangular => "rectangular",
        Taper::Hann => "Hann",
        Taper::Hamming => "Hamming",
        Taper::Blackman => "Blackman",
        Taper::BlackmanHarris => "Blackman-Harris",
        Taper::FlatTop => "flat top",
    }
}

pub fn detrend_name(d: Detrend) -> &'static str {
    match d {
        Detrend::None => "kept",
        Detrend::Mean => "mean removed",
        Detrend::Linear => "line removed",
    }
}

impl Op {
    /// The operations of the list, each with the parameters it starts with.
    pub fn defaults() -> Vec<Op> {
        vec![
            Op::SavitzkyGolay {
                window: 21,
                order: 2,
            },
            Op::MovingAverage { window: 11 },
            Op::Median { window: 5 },
            Op::Lowess {
                fraction: 0.1,
                passes: 3,
            },
            Op::LowPass {
                cutoff: 0.0,
                order: 4,
            },
            Op::Differentiate { window: 0 },
            Op::Integrate,
            Op::Interpolate {
                method: Method::Monotone,
                points: 0,
            },
            Op::Normalize {
                how: Normalization::Maximum,
            },
            Op::Average {
                method: Method::Linear,
            },
            Op::Subtract {
                method: Method::Linear,
            },
            Op::Divide {
                method: Method::Linear,
            },
            Op::Spectrum {
                psd: false,
                taper: Taper::Hann,
                detrend: Detrend::Mean,
            },
            Op::Baseline {
                spec: BaselineSpec::default(),
                subtract: true,
            },
        ]
    }

    pub fn name(&self) -> &'static str {
        match self {
            Op::SavitzkyGolay { .. } => "Savitzky-Golay",
            Op::MovingAverage { .. } => "Moving average",
            Op::Median { .. } => "Median",
            Op::Lowess { .. } => "LOWESS",
            Op::LowPass { .. } => "Low pass",
            Op::Differentiate { .. } => "Differentiate",
            Op::Integrate => "Integrate",
            Op::Interpolate { .. } => "Interpolate",
            Op::Normalize { .. } => "Normalize",
            Op::Average { .. } => "Average",
            Op::Subtract { .. } => "Subtract",
            Op::Divide { .. } => "Divide",
            Op::Spectrum { .. } => "Spectrum",
            Op::Baseline { .. } => "Baseline",
        }
    }

    /// How many other curves the operation reads: none, one, or any number.
    pub fn others(&self) -> (usize, usize) {
        match self {
            Op::Interpolate { points: 0, .. } | Op::Subtract { .. } | Op::Divide { .. } => (1, 1),
            Op::Average { .. } => (1, usize::MAX),
            _ => (0, 0),
        }
    }
}

fn units_over(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (_, true) => a.into(),
        (true, false) => format!("1/({b})"),
        (false, false) => format!("{a}/{b}"),
    }
}

fn units_times(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (_, true) => a.into(),
        (true, false) => b.into(),
        (false, false) => format!("{a}\u{b7}{b}"),
    }
}

/// Carries out `op` on `src` (and `others`).
pub fn run(op: &Op, src: &Series, others: &[Series]) -> Result<Out, String> {
    let c = src.curve()?;
    // A curve chosen for an earlier setting is ignored by an operation that reads none.
    if others.len() < op.others().0 {
        return Err("Choose the other curve".into());
    }
    let mut warnings = src.notes(&c);
    let mut blocked = None;
    let e = |e: exodus_signal::Error| e.to_string();
    let of = format!("of column {}", src.column);
    // A result with one value per point, put back into the source rows.
    let rows = |name: &str, units: &str, how: &str, v: &[f64]| OutCol {
        long_name: format!("{name} {}", src.label),
        units: units.into(),
        comments: format!("{how}, {of}"),
        values: c.scatter(v),
    };
    let mut place = Place::Overlay;
    let mut x = None;
    let mut y = Vec::new();
    match op {
        Op::SavitzkyGolay { window, order } => {
            let v = smooth::savitzky_golay(&c, *window, *order, 0).map_err(e)?;
            let how = format!("Savitzky-Golay, {window} points, order {order}");
            y.push(rows("Smoothed", &src.units, &how, &v));
        }
        Op::MovingAverage { window } => {
            let v = smooth::moving_average(&c, *window).map_err(e)?;
            let how = format!("Moving average, {window} points");
            y.push(rows("Smoothed", &src.units, &how, &v));
        }
        Op::Median { window } => {
            let v = smooth::median_filter(&c, *window).map_err(e)?;
            let how = format!("Median filter, {window} points");
            y.push(rows("Smoothed", &src.units, &how, &v));
        }
        Op::Lowess { fraction, passes } => {
            let o = smooth::Lowess {
                fraction: *fraction,
                iterations: *passes,
                delta: None,
            };
            let v = smooth::lowess(&c, o).map_err(e)?;
            let lost = v.iter().filter(|v| is_missing(**v)).count();
            if lost > 0 {
                warnings.push(format!("{lost} points have no smoothed value"));
            }
            let how = format!("LOWESS, fraction {fraction}, {passes} robust passes");
            y.push(rows("Smoothed", &src.units, &how, &v));
        }
        Op::LowPass { cutoff, order } => {
            let edge = if *order == 0 {
                Edge::Sharp
            } else {
                Edge::Butterworth(*order)
            };
            let cutoff = match *cutoff {
                v if v > 0.0 => v,
                // A tenth of the sampling frequency to start with.
                _ => {
                    0.1 / c.step().ok_or_else(|| {
                        "X is not evenly spaced: interpolate onto an even grid first".to_string()
                    })?
                }
            };
            let v = smooth::fft_low_pass(&c, cutoff, edge).map_err(e)?;
            let shape = if *order == 0 {
                "sharp edge".to_string()
            } else {
                format!("Butterworth order {order}")
            };
            // With its unit when X has one.
            let per = units_over("", &src.x_units);
            let per = if per.is_empty() {
                per
            } else {
                format!(" {per}")
            };
            let how = format!(
                "FFT low pass, cutoff {}{per}, {shape}",
                crate::table::number(cutoff)
            );
            y.push(rows("Smoothed", &src.units, &how, &v));
        }
        Op::Differentiate { window } => {
            let (v, how) = if *window == 0 {
                (
                    calculus::derivative(&c).map_err(e)?,
                    "Derivative by central differences".to_string(),
                )
            } else {
                (
                    smooth::savitzky_golay(&c, *window, 3.min(window.saturating_sub(1)), 1)
                        .map_err(e)?,
                    format!("Derivative by Savitzky-Golay, {window} points, order 3"),
                )
            };
            let units = units_over(&src.units, &src.x_units);
            y.push(rows("Derivative of", &units, &how, &v));
            place = Place::NewGraph;
        }
        Op::Integrate => {
            let v = calculus::cumulative(&c);
            let units = units_times(&src.units, &src.x_units);
            y.push(rows(
                "Integral of",
                &units,
                "Cumulative trapezoid integral",
                &v,
            ));
            place = Place::NewGraph;
        }
        Op::Normalize { how } => {
            let v = curves::normalize(&c, *how).map_err(e)?;
            let words = match how {
                Normalization::Maximum => "Divided by its maximum".to_string(),
                Normalization::Range => "Scaled from 0 to 1".to_string(),
                Normalization::Area => "Divided by its area".to_string(),
                Normalization::ValueAt(at) => {
                    format!("Divided by its value at X = {}", crate::table::number(*at))
                }
                Normalization::ZScore => "Mean removed, divided by the SD".to_string(),
            };
            y.push(rows("Normalized", "", &words, &v));
            place = Place::NewGraph;
        }
        Op::Interpolate { method, points } => {
            let at = Interpolator::new(&c, *method).map_err(e)?;
            let (grid, x_label, x_units, x_comment, onto) = if *points == 0 {
                let o = &others[0];
                (
                    o.curve()?.x().to_vec(),
                    o.x_label.clone(),
                    o.x_units.clone(),
                    format!("X of column {}", o.column),
                    format!("the X of column {}", o.column),
                )
            } else {
                let (a, z) = at.range();
                let n = (*points).max(2);
                let grid = (0..n)
                    .map(|i| {
                        if i + 1 == n {
                            z
                        } else {
                            a + (z - a) * i as f64 / (n - 1) as f64
                        }
                    })
                    .collect();
                (
                    grid,
                    src.x_label.clone(),
                    src.x_units.clone(),
                    format!("{n} evenly spaced values"),
                    format!("{n} evenly spaced X"),
                )
            };
            let v = at.onto(&grid);
            let outside = v.iter().filter(|v| is_missing(**v)).count();
            if outside == v.len() {
                return Err("The two curves have no X range in common".into());
            }
            if outside > 0 {
                warnings.push(format!(
                    "{outside} places lie outside the data and stay empty"
                ));
            }
            let how = format!("{} interpolation onto {onto}", method_name(*method));
            x = Some(OutCol {
                long_name: x_label,
                units: x_units,
                comments: x_comment,
                values: grid,
            });
            y.push(OutCol {
                long_name: format!("Interpolated {}", src.label),
                units: src.units.clone(),
                comments: format!("{how}, {of}"),
                values: v,
            });
        }
        Op::Average { method } => {
            let mut all = vec![c.clone()];
            for o in others {
                all.push(o.curve()?);
            }
            // One X for all curves stays the source's; else a common grid.
            let same = all.iter().all(|a| a.x() == c.x());
            let grid = if same {
                c.x().to_vec()
            } else {
                curves::common_grid(&all).map_err(e)?
            };
            let a = curves::average(&all, &grid, *method, true).map_err(e)?;
            let names: Vec<&str> = std::iter::once(src.column.as_str())
                .chain(others.iter().map(|o| o.column.as_str()))
                .collect();
            let how = format!(
                "Mean of columns {}{}",
                names.join(", "),
                if same {
                    String::new()
                } else {
                    format!(
                        ", {} interpolation onto a common grid",
                        method_name(*method)
                    )
                }
            );
            let col = |long: &str, comments: String, v: &[f64]| OutCol {
                long_name: format!("{long} {}", src.label),
                units: src.units.clone(),
                comments,
                values: if same { c.scatter(v) } else { v.to_vec() },
            };
            y.push(col("Mean", how.clone(), &a.mean));
            y.push(col("SD of", format!("Standard deviation. {how}"), &a.sd));
            if !same {
                x = Some(OutCol {
                    long_name: src.x_label.clone(),
                    units: src.x_units.clone(),
                    comments: "Common grid of the averaged curves".into(),
                    values: grid,
                });
            }
        }
        Op::Subtract { method } | Op::Divide { method } => {
            let o = &others[0];
            let divide = matches!(op, Op::Divide { .. });
            let kind = if divide {
                Operation::Divide
            } else {
                Operation::Subtract
            };
            let r = curves::combine(&c, &o.curve()?, kind, *method).map_err(e)?;
            if r.n_outside > 0 {
                warnings.push(format!(
                    "{} points lie outside column {} and stay empty",
                    r.n_outside, o.column
                ));
            }
            if r.n_zero_divisor > 0 {
                warnings.push(format!("{} divisions by zero stay empty", r.n_zero_divisor));
            }
            let (name, sign, units) = if divide {
                place = Place::NewGraph;
                let units = if src.units == o.units {
                    String::new()
                } else {
                    units_over(&src.units, &o.units)
                };
                ("Ratio", "divided by", units)
            } else {
                ("Difference", "minus", src.units.clone())
            };
            let how = format!(
                "Column {} {sign} column {} ({} interpolation)",
                src.column,
                o.column,
                method_name(*method)
            );
            y.push(OutCol {
                long_name: format!("{name} {} {}", src.label, o.label),
                units,
                comments: how,
                values: c.scatter(&r.y),
            });
        }
        Op::Spectrum {
            psd,
            taper,
            detrend,
        } => {
            let s = spectrum::spectrum(&c, *taper, *detrend).map_err(e)?;
            let how = format!(
                "{} spectrum, {} window, {}",
                if *psd { "Power density" } else { "Amplitude" },
                taper_name(*taper),
                detrend_name(*detrend)
            );
            let (name, units, values) = if *psd {
                let sq = if src.units.is_empty() {
                    String::new()
                } else {
                    format!("({})\u{b2}", src.units)
                };
                ("PSD of", units_times(&sq, &src.x_units), s.psd)
            } else {
                ("Amplitude of", src.units.clone(), s.amplitude)
            };
            x = Some(OutCol {
                long_name: "Frequency".into(),
                units: if src.x_units == "s" {
                    "Hz".into()
                } else {
                    units_over("", &src.x_units)
                },
                comments: format!("{how}, {of}"),
                values: s.frequency,
            });
            y.push(OutCol {
                long_name: format!("{name} {}", src.label),
                units,
                comments: format!("{how}, {of}"),
                values,
            });
            place = Place::NewGraph;
        }
        Op::Baseline { spec, subtract } => {
            if spec.method.fitted_degree().is_some() {
                return Err("This baseline is fitted with peaks: use the Peaks tab".into());
            }
            let (b, bad) = baseline_of(&c, spec)?;
            blocked = bad;
            y.push(rows("Baseline of", &src.units, &spec.words(), &b));
            if *subtract {
                let v: Vec<f64> = c.y().iter().zip(&b).map(|(y, b)| y - b).collect();
                let how = format!("Minus the {}", spec.words());
                y.push(rows("Corrected", &src.units, &how, &v));
            }
        }
    }
    if !warnings.is_empty() {
        for col in &mut y {
            col.comments = format!("{}. {}", col.comments, warnings.join(". "));
        }
    }
    Ok(Out {
        x,
        y,
        place,
        warnings,
        blocked,
    })
}

/// What a range of X holds: the numbers the inspector shows for selected points.
#[derive(Clone, Debug, PartialEq)]
pub struct Measures {
    pub from: f64,
    pub to: f64,
    pub points: usize,
    /// Signed area between the data and zero.
    pub area: f64,
    /// Signed area between the data and the straight line from end to end.
    pub area_chord: f64,
    pub mean: f64,
    pub max: f64,
    pub max_at: f64,
    /// Width at half of the highest point above the straight line, when both sides fall
    /// that far within the range.
    pub fwhm: Option<f64>,
    /// Centre of the area above the straight line, when that area is positive.
    pub centroid: Option<f64>,
}

/// The measures of `src` between `from` and `to` (both taken to the data points).
pub fn measure(src: &Series, from: f64, to: f64) -> Result<Measures, String> {
    let c = src.curve()?;
    let inside: Vec<usize> = (0..c.len())
        .filter(|&i| c.x()[i] >= from && c.x()[i] <= to)
        .collect();
    if inside.len() < 2 {
        return Err("Select two points or more".into());
    }
    let r = inside[0]..inside[inside.len() - 1] + 1;
    let (x, y) = (&c.x()[r.clone()], &c.y()[r]);
    let n = x.len();
    let (a, z) = (x[0], x[n - 1]);
    let e = |e: exodus_signal::Error| e.to_string();
    let area = calculus::area(&c, a, z, calculus::Reference::Zero)
        .map_err(e)?
        .signed;
    let area_chord = calculus::area(&c, a, z, calculus::Reference::Chord)
        .map_err(e)?
        .signed;
    let above: Vec<f64> = (0..n)
        .map(|i| y[i] - (y[0] + (y[n - 1] - y[0]) * (x[i] - a) / (z - a)))
        .collect();
    let top = |v: &[f64]| (0..n).max_by(|&i, &j| v[i].total_cmp(&v[j])).unwrap_or(0);
    let k = top(&above);
    let half = 0.5 * above[k];
    let cross =
        |i: usize, j: usize| x[i] + (x[j] - x[i]) * (above[i] - half) / (above[i] - above[j]);
    // Between the outermost points above half the height, not the crossings nearest the
    // maximum: one noisy point beside the top would cut the width to a sliver.
    let fwhm = (above[k] > 0.0)
        .then(|| {
            let l = (0..n).find(|&i| above[i] > half)?.checked_sub(1)?;
            let h = (0..n).rev().find(|&i| above[i] > half)? + 1;
            (h < n).then(|| cross(h - 1, h) - cross(l + 1, l))
        })
        .flatten();
    let mut moment = 0.0;
    for i in 1..n {
        let h = x[i] - x[i - 1];
        let (u, v) = (x[i - 1] - x[k], x[i] - x[k]);
        moment += h / 6.0 * (above[i - 1] * (2.0 * u + v) + above[i] * (u + 2.0 * v));
    }
    let m = top(y);
    Ok(Measures {
        from: a,
        to: z,
        points: n,
        area,
        area_chord,
        mean: y.iter().sum::<f64>() / n as f64,
        max: y[m],
        max_at: x[m],
        fwhm,
        centroid: (area_chord > 0.0).then(|| x[k] + moment / area_chord),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series() -> Series {
        let x: Vec<f64> = (0..201).map(|i| i as f64 * 0.1).collect();
        let mut y: Vec<f64> = x
            .iter()
            .map(|&x| 1.0 + 5.0 * (-(x - 10.0f64).powi(2) / 2.0).exp() + 0.01 * (37.0 * x).sin())
            .collect();
        y[7] = MISSING;
        Series {
            column: "B".into(),
            label: "Counts".into(),
            units: "a.u.".into(),
            x_label: "Time".into(),
            x_units: "s".into(),
            x,
            y,
            masked: 0,
        }
    }

    fn bits(v: &[f64]) -> Vec<u64> {
        v.iter().map(|v| v.to_bits()).collect()
    }

    #[test]
    fn missing_is_the_models_missing() {
        assert_eq!(exodus_signal::MISSING.to_bits(), MISSING.to_bits());
    }

    #[test]
    fn every_operation_gives_the_engines_numbers() {
        let s = series();
        let c = s.curve().unwrap();
        let mut other = series();
        other.column = "C".into();
        other.y.iter_mut().for_each(|v| {
            if !is_missing(*v) {
                *v *= 2.0
            }
        });
        for op in Op::defaults() {
            let others = if op.others().0 > 0 {
                std::slice::from_ref(&other)
            } else {
                &[]
            };
            // The missing row leaves X uneven: what needs even X must say so.
            let even = matches!(op, Op::LowPass { .. } | Op::Spectrum { .. });
            let mut full = s.clone();
            if even {
                assert!(run(&op, &s, others).unwrap_err().contains("evenly spaced"));
                full.y[7] = 1.0;
            }
            let out = run(&op, &full, others).unwrap_or_else(|e| panic!("{}: {e}", op.name()));
            assert!(out.blocked.is_none(), "{}: {:?}", op.name(), out.blocked);
            assert!(out.y[0].comments.len() > 8);
        }
        let got = |op: Op| run(&op, &s, &[]).unwrap().y[0].values.clone();
        let want = smooth::savitzky_golay(&c, 21, 2, 0).unwrap();
        assert_eq!(
            bits(&got(Op::SavitzkyGolay {
                window: 21,
                order: 2
            })),
            bits(&c.scatter(&want))
        );
        let want = smooth::moving_average(&c, 11).unwrap();
        assert_eq!(
            bits(&got(Op::MovingAverage { window: 11 })),
            bits(&c.scatter(&want))
        );
        let want = calculus::derivative(&c).unwrap();
        assert_eq!(
            bits(&got(Op::Differentiate { window: 0 })),
            bits(&c.scatter(&want))
        );
        assert_eq!(got(Op::Integrate)[7].to_bits(), MISSING.to_bits());
    }

    #[test]
    fn a_sampled_column_is_analysed_against_its_sampling_x() {
        use crate::fitting::{self, Spec, Weights};
        // x = 0.5, 0.501, ...: a line of slope 3, a peak at 2 and a 5 Hz sine.
        let x: Vec<f64> = (0..4096).map(|i| 0.5 + i as f64 * 0.001).collect();
        let line: Vec<f64> = x.iter().map(|x| 3.0 * x + 1.0).collect();
        let peak: Vec<f64> = x
            .iter()
            .map(|x| (-(x - 2.0).powi(2) * 50.0).exp())
            .collect();
        let sine: Vec<f64> = x
            .iter()
            .map(|x| (std::f64::consts::TAU * 5.0 * x).sin())
            .collect();
        let sampled = |y: &[f64]| {
            let column = Column {
                name: "B".into(),
                data: ColumnData::Numeric(y.to_vec()),
                sampling: Some((0.5, 0.001)),
                ..Column::default()
            };
            let ws = Worksheet {
                name: "Sheet1".into(),
                columns: vec![column],
            };
            Series::read(&ws, None, 0).unwrap()
        };
        let top = measure(&sampled(&peak), 0.0, 10.0).unwrap();
        assert!((top.max_at - 2.0).abs() < 1e-9, "{}", top.max_at);
        let spectrum = run(
            &Op::Spectrum {
                psd: false,
                taper: Taper::Hann,
                detrend: Detrend::Mean,
            },
            &sampled(&sine),
            &[],
        )
        .unwrap();
        let power = &spectrum.y[0].values;
        let k = (0..power.len())
            .max_by(|&a, &b| power[a].total_cmp(&power[b]))
            .unwrap();
        let frequency = spectrum.x.unwrap().values[k];
        assert!((frequency - 5.0).abs() < 0.3, "{frequency}");

        // The fit reads the plot, which carries the same interval.
        let mut project = fitting::tests::project_with(x, line, None);
        let exodus_model::Window::Graph(g) = &mut project.root.windows[1] else {
            panic!("no graph");
        };
        let plot = &mut g.layers[0].plots[0];
        (plot.x, plot.x_sampling) = (None, Some((0.5, 0.001)));
        let plot = plot.clone();
        let spec = Spec::new(crate::fitmodel::ModelKind::Linear, Weights::None, None);
        let points = fitting::spec_points(&project, &plot, &spec).unwrap();
        let fit = fitting::run(&spec, &points).unwrap();
        assert!((fit.params[1] - 3.0).abs() < 1e-9, "{:?}", fit.params);
    }

    #[test]
    fn a_comment_says_how_the_column_was_made() {
        let out = run(
            &Op::SavitzkyGolay {
                window: 21,
                order: 2,
            },
            &series(),
            &[],
        )
        .unwrap();
        assert_eq!(out.y[0].long_name, "Smoothed Counts");
        assert_eq!(
            out.y[0].comments,
            "Savitzky-Golay, 21 points, order 2, of column B"
        );
        let d = run(&Op::Differentiate { window: 0 }, &series(), &[]).unwrap();
        assert_eq!(d.y[0].units, "a.u./s");
    }

    #[test]
    fn a_selected_range_is_measured() {
        let s = series();
        let m = measure(&s, 5.0, 15.0).unwrap();
        let c = s.curve().unwrap();
        let want = calculus::area(&c, m.from, m.to, calculus::Reference::Chord).unwrap();
        assert_eq!(m.area_chord, want.signed);
        assert!((m.max_at - 10.0).abs() < 0.11);
        assert!((m.fwhm.unwrap() - 2.3548).abs() < 0.05);
        assert!((m.centroid.unwrap() - 10.0).abs() < 0.02);
        assert!(measure(&s, 5.0, 5.01).is_err());
    }
}
