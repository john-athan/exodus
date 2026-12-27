//! Fit several peaks and a polynomial baseline together, on `exodus-fit`.
//!
//! The model is `y = b0 + b1 (x - x_ref) + ... + sum of peaks`, every peak one of the
//! [`Shape`]s of [`crate::shapes`], parameterised by area so that the area and its standard
//! error come straight from the fit. Heights and Voigt widths are derived, their errors
//! propagated to first order through the covariance matrix, `var f = g' C g` (GUM, JCGM
//! 100:2008, section 5).

use crate::error::parameter;
use crate::fit::{
    Data, FitReport, FitSettings, Model, Param, ParamState, Termination, Weighting, fit,
};
use crate::shapes::{gauss, lorentz, voigt, voigt_fwhm};
use crate::{Curve, Error, is_missing};

/// Line shape of a peak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Gauss,
    Lorentz,
    Voigt,
    PseudoVoigt,
}

/// How one quantity of one peak is determined.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    /// Fitted. `start` is estimated from the data when `None` (not for a centre), bounds are
    /// the defaults of [`PeakFitOptions`] when `None`.
    Free {
        start: Option<f64>,
        lower: Option<f64>,
        upper: Option<f64>,
    },
    Fixed(f64),
    /// The same parameter as that quantity of the peak with this index (a doublet with one
    /// width). That peak must not itself share it.
    SharedWith(usize),
}

impl Setting {
    pub const AUTO: Setting = Setting::Free {
        start: None,
        lower: None,
        upper: None,
    };

    pub fn start(v: f64) -> Setting {
        Setting::Free {
            start: Some(v),
            lower: None,
            upper: None,
        }
    }

    pub fn bounded(start: f64, lower: f64, upper: f64) -> Setting {
        Setting::Free {
            start: Some(start),
            lower: Some(lower),
            upper: Some(upper),
        }
    }
}

/// One peak of the model.
#[derive(Clone, Copy, Debug)]
pub struct PeakSpec {
    pub shape: Shape,
    pub center: Setting,
    pub area: Setting,
    /// Full width at half maximum; of the Gaussian part for [`Shape::Voigt`].
    pub width: Setting,
    /// Lorentzian width of a [`Shape::Voigt`], ignored by the others.
    pub width_lorentz: Setting,
    /// Lorentzian share of a [`Shape::PseudoVoigt`], in `0..=1`; ignored by the others.
    pub eta: Setting,
}

impl PeakSpec {
    /// A peak starting at `center`, everything else estimated.
    pub fn at(shape: Shape, center: f64) -> PeakSpec {
        PeakSpec {
            shape,
            center: Setting::start(center),
            area: Setting::AUTO,
            width: Setting::AUTO,
            width_lorentz: Setting::AUTO,
            eta: Setting::AUTO,
        }
    }
}

/// How the points are weighted.
#[derive(Clone, Debug, Default)]
pub enum Weights {
    #[default]
    None,
    /// `1 / y`, for counts; needs every `y > 0`.
    Statistical,
    /// `1 / sigma^2` from an error column: one standard deviation per **source row** of the
    /// curve, so that it stays with its value when rows are sorted or left out. Needs a
    /// curve with [`crate::Duplicates::Keep`] or without repeated X.
    SigmaByRow(Vec<f64>),
}

fn weighting(c: &Curve, weights: &Weights) -> Result<Weighting, Error> {
    let sigma = match weights {
        Weights::None => return Ok(Weighting::None),
        Weights::Statistical => return Ok(Weighting::Statistical),
        Weights::SigmaByRow(sigma) => sigma,
    };
    if sigma.len() != c.n_rows() {
        return Err(Error::Length {
            expected: c.n_rows(),
            found: sigma.len(),
        });
    }
    if c.n_merged() > 0 {
        return parameter("averaged repeats have no single error value: keep the repeats");
    }
    let mut out = vec![0.0; c.len()];
    for (row, &s) in sigma.iter().enumerate() {
        if let Some(point) = c.point_of_row(row) {
            if is_missing(s) || s <= 0.0 {
                return parameter(format!("row {} has no positive error value", row + 1));
            }
            out[point] = s;
        }
    }
    Ok(Weighting::Instrumental(out))
}

/// Settings of [`fit_peaks`].
#[derive(Clone, Debug, Default)]
pub struct PeakFitOptions {
    /// Degree of a polynomial baseline fitted with the peaks (0 is a constant); `None` for
    /// data that lie on zero.
    pub baseline_degree: Option<usize>,
    pub weights: Weights,
    pub settings: FitSettings,
}

/// A number with its standard error. The error is `None` when the fit did not converge, the
/// data cannot support one (exact fit, singular), or the number depends on a parameter that
/// ended on a bound. It is `Some(0.0)` only for a fixed quantity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Value {
    pub value: f64,
    pub error: Option<f64>,
}

/// One fitted peak.
#[derive(Clone, Copy, Debug)]
pub struct FittedPeak {
    pub shape: Shape,
    pub center: Value,
    pub area: Value,
    pub height: Value,
    /// Full width of the whole line.
    pub fwhm: Value,
    /// Voigt only.
    pub fwhm_gauss: Option<Value>,
    pub fwhm_lorentz: Option<Value>,
    /// Pseudo-Voigt only.
    pub eta: Option<Value>,
}

/// Result of [`fit_peaks`].
#[derive(Clone, Debug)]
pub struct PeakFit {
    pub peaks: Vec<FittedPeak>,
    /// Baseline coefficients in powers of `x - x_ref`.
    pub baseline: Vec<Value>,
    pub x_ref: f64,
    /// The model at every point of the curve.
    pub fitted: Vec<f64>,
    /// True only when the iteration met a convergence criterion. Otherwise the numbers are
    /// where it stopped and carry no errors.
    pub converged: bool,
    pub termination: Termination,
    /// Things the user must know before using the numbers.
    pub warnings: Vec<String>,
    /// The underlying report (parameters in internal order and scaling).
    pub report: FitReport,
}

impl PeakFit {
    /// The baseline at `x`.
    pub fn baseline_at(&self, x: f64) -> f64 {
        self.baseline
            .iter()
            .rev()
            .fold(0.0, |s, c| s * (x - self.x_ref) + c.value)
    }

    /// Peak `i` alone at `x`, without the baseline.
    pub fn peak_at(&self, i: usize, x: f64) -> f64 {
        let p = &self.peaks[i];
        let d = x - p.center.value;
        let a = p.area.value;
        match p.shape {
            Shape::Gauss => a * gauss(d, p.fwhm.value).0,
            Shape::Lorentz => a * lorentz(d, p.fwhm.value).0,
            Shape::PseudoVoigt => {
                let eta = p.eta.map_or(0.0, |v| v.value);
                a * (eta * lorentz(d, p.fwhm.value).0 + (1.0 - eta) * gauss(d, p.fwhm.value).0)
            }
            Shape::Voigt => {
                let g = p.fwhm_gauss.map_or(0.0, |v| v.value);
                let l = p.fwhm_lorentz.map_or(0.0, |v| v.value);
                a * voigt(d, g, l).0
            }
        }
    }
}

/// The parameter indices of one peak. `extra` is the Lorentz width or eta.
#[derive(Clone, Copy)]
struct Slots {
    shape: Shape,
    center: usize,
    area: usize,
    width: usize,
    extra: Option<usize>,
}

struct Sum {
    peaks: Vec<Slots>,
    /// Baseline parameters come first: `p[0..terms]`, in powers of `(x - x_ref) / scale`.
    terms: usize,
    x_ref: f64,
    scale: f64,
}

impl Model for Sum {
    fn eval(&self, x: &[f64], p: &[f64]) -> f64 {
        let x = x[0];
        let t = (x - self.x_ref) / self.scale;
        let mut y = p[..self.terms].iter().rev().fold(0.0, |s, c| s * t + c);
        for s in &self.peaks {
            let (d, a, w) = (x - p[s.center], p[s.area], p[s.width]);
            let extra = s.extra.map_or(0.0, |i| p[i]);
            y += a * match s.shape {
                Shape::Gauss => gauss(d, w).0,
                Shape::Lorentz => lorentz(d, w).0,
                Shape::PseudoVoigt => extra * lorentz(d, w).0 + (1.0 - extra) * gauss(d, w).0,
                Shape::Voigt => voigt(d, w, extra).0,
            };
        }
        y
    }

    fn jacobian(&self, x: &[f64], p: &[f64], out: &mut [f64]) -> bool {
        let x = x[0];
        let t = (x - self.x_ref) / self.scale;
        out.fill(0.0);
        let mut power = 1.0;
        for o in &mut out[..self.terms] {
            *o = power;
            power *= t;
        }
        for s in &self.peaks {
            let (d, a, w) = (x - p[s.center], p[s.area], p[s.width]);
            let extra = s.extra.map_or(0.0, |i| p[i]);
            // Unit value, derivative by the offset, by the width, by the extra.
            let (v, by_d, by_w, by_extra) = match s.shape {
                Shape::Gauss => {
                    let g = gauss(d, w);
                    (g.0, g.1, g.2, 0.0)
                }
                Shape::Lorentz => {
                    let l = lorentz(d, w);
                    (l.0, l.1, l.2, 0.0)
                }
                Shape::PseudoVoigt => {
                    let (g, l) = (gauss(d, w), lorentz(d, w));
                    let mix = |g: f64, l: f64| extra * l + (1.0 - extra) * g;
                    (mix(g.0, l.0), mix(g.1, l.1), mix(g.2, l.2), l.0 - g.0)
                }
                Shape::Voigt => voigt(d, w, extra),
            };
            // Added, not assigned: shared parameters collect every peak's share.
            out[s.center] -= a * by_d;
            out[s.area] += v;
            out[s.width] += a * by_w;
            if let Some(i) = s.extra {
                out[i] += a * by_extra;
            }
        }
        true
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Quantity {
    Center,
    Area,
    Width,
    Extra,
}

/// Fit `specs` to the curve. Kept duplicates are repeated observations.
///
/// Default bounds: centres within the data, widths between a twentieth of the finest step
/// and twice the X range, eta in `0..=1`, areas free (a negative area is a dip).
pub fn fit_peaks(c: &Curve, specs: &[PeakSpec], o: &PeakFitOptions) -> Result<PeakFit, Error> {
    if specs.is_empty() {
        return parameter("no peaks to fit");
    }
    if o.baseline_degree.is_some_and(|d| d > 8) {
        return parameter("baseline degrees above 8 compete with the peaks; subtract one first");
    }
    c.require(2)?;
    let (x, y) = (c.x(), c.y());
    let (first, last) = (x[0], x[c.len() - 1]);
    let range = last - first;
    if range.is_nan() || range <= 0.0 {
        return parameter("all X values are equal");
    }
    let finest = x
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|&d| d > 0.0)
        .fold(range, f64::min);
    let narrowest = 0.05 * finest;
    let low = y.iter().copied().fold(f64::INFINITY, f64::min);
    let high = y.iter().copied().fold(f64::NEG_INFINITY, f64::max);

    let terms = o.baseline_degree.map_or(0, |d| d + 1);
    // Start values only: a peak below the median of the data is taken for a dip, whose
    // baseline is at the top.
    let median = {
        let mut v = y.to_vec();
        let mid = v.len() / 2;
        *v.select_nth_unstable_by(mid, f64::total_cmp).1
    };
    let value_near = |at: f64| {
        let i = x.partition_point(|&v| v < at).min(c.len() - 1);
        (i, y[i])
    };
    let floor_at = |at: f64| match o.baseline_degree {
        None => 0.0,
        Some(_) if value_near(at).1 >= median => low,
        Some(_) => high,
    };
    let start_level = match specs[0].center {
        Setting::Free { start: Some(v), .. } | Setting::Fixed(v) => floor_at(v),
        _ => low,
    };
    let mut params: Vec<Param> = (0..terms)
        .map(|k| Param::new(if k == 0 { start_level } else { 0.0 }))
        .collect();

    // Estimated width: how far the data around the centre stay above half their height.
    let width_near = |at: f64| {
        let (i, v) = value_near(at);
        let floor = floor_at(at);
        let half = floor + 0.5 * (v - floor);
        let same = |j: usize| (y[j] - half) * (v - floor) > 0.0;
        let mut l = i;
        while l > 0 && same(l - 1) {
            l -= 1;
        }
        let mut r = i;
        while r + 1 < c.len() && same(r + 1) {
            r += 1;
        }
        (x[r] - x[l] + finest).min(range / 2.0)
    };

    let mut slots: Vec<Slots> = Vec::new();
    for (k, spec) in specs.iter().enumerate() {
        let add = |params: &mut Vec<Param>,
                   setting: Setting,
                   q: Quantity,
                   start: f64,
                   bounds: (f64, f64),
                   what: &str|
         -> Result<usize, Error> {
            match setting {
                Setting::SharedWith(j) => {
                    let other = slots.get(j).filter(|_| j < k).and_then(|s| match q {
                        Quantity::Center => Some(s.center),
                        Quantity::Area => Some(s.area),
                        Quantity::Width => Some(s.width),
                        Quantity::Extra => s.extra.filter(|_| s.shape == spec.shape),
                    });
                    other.ok_or_else(|| {
                        Error::Parameter(format!(
                            "peak {}: {what} can only be shared with an earlier peak that \
                             has it",
                            k + 1
                        ))
                    })
                }
                Setting::Fixed(v) => {
                    let allowed = match q {
                        Quantity::Width => v > 0.0,
                        Quantity::Extra if spec.shape == Shape::PseudoVoigt => {
                            (0.0..=1.0).contains(&v)
                        }
                        Quantity::Extra => v >= 0.0,
                        _ => true,
                    };
                    if !allowed || !v.is_finite() {
                        return parameter(format!("peak {}: impossible {what} {v}", k + 1));
                    }
                    params.push(Param::fixed(v));
                    Ok(params.len() - 1)
                }
                Setting::Free {
                    start: s,
                    lower,
                    upper,
                } => {
                    // A width or share can never leave its physical range.
                    let physical = matches!(q, Quantity::Width | Quantity::Extra);
                    let lower =
                        lower.map_or(bounds.0, |l| if physical { l.max(bounds.0) } else { l });
                    let upper = upper.unwrap_or(bounds.1);
                    if lower.is_nan() || upper.is_nan() || lower > upper {
                        return parameter(format!(
                            "peak {}: the bounds of the {what} are {lower} to {upper}",
                            k + 1
                        ));
                    }
                    let start = s.unwrap_or_else(|| start.clamp(lower, upper));
                    if !(start >= lower && start <= upper) {
                        return parameter(format!(
                            "peak {}: the starting {what} {start} is outside {lower} to {upper}",
                            k + 1
                        ));
                    }
                    params.push(Param::bounded(start, lower, upper));
                    Ok(params.len() - 1)
                }
            }
        };
        let center_start = match spec.center {
            Setting::Free { start: Some(v), .. } | Setting::Fixed(v) => v,
            Setting::SharedWith(_) => 0.5 * (first + last),
            Setting::Free { start: None, .. } => {
                return parameter(format!("peak {} needs a starting centre", k + 1));
            }
        };
        let center = add(
            &mut params,
            spec.center,
            Quantity::Center,
            center_start,
            (first, last),
            "centre",
        )?;
        let mut width_start = width_near(center_start);
        if spec.shape == Shape::Voigt {
            width_start *= 0.6;
        }
        let width = add(
            &mut params,
            spec.width,
            Quantity::Width,
            width_start,
            (narrowest, 2.0 * range),
            "width",
        )?;
        let extra = match spec.shape {
            Shape::Voigt => Some(add(
                &mut params,
                spec.width_lorentz,
                Quantity::Extra,
                width_start,
                (0.0, 2.0 * range),
                "Lorentzian width",
            )?),
            Shape::PseudoVoigt => Some(add(
                &mut params,
                spec.eta,
                Quantity::Extra,
                0.5,
                (0.0, 1.0),
                "eta",
            )?),
            _ => None,
        };
        let height = value_near(center_start).1 - floor_at(center_start);
        let w = params[width].init;
        let per_height = match spec.shape {
            Shape::Gauss => 1.064,
            Shape::Lorentz => 1.571,
            Shape::PseudoVoigt => 1.3,
            Shape::Voigt => 2.0,
        };
        let area = add(
            &mut params,
            spec.area,
            Quantity::Area,
            height * w * per_height,
            (f64::NEG_INFINITY, f64::INFINITY),
            "area",
        )?;
        slots.push(Slots {
            shape: spec.shape,
            center,
            area,
            width,
            extra,
        });
    }

    let model = Sum {
        peaks: slots,
        terms,
        x_ref: 0.5 * (first + last),
        scale: 0.5 * range,
    };
    let data = Data::new(x.to_vec(), y.to_vec());
    let weighting = weighting(c, &o.weights)?;
    let mut settings = o.settings.clone();
    // The derivatives are tested against differences in this crate's tests.
    settings.check_jacobian = false;
    let report = fit(&model, &data, &params, &weighting, &settings)?;
    Ok(collect(c, model, report, high - low, finest))
}

/// Turn the parameter report into peaks, with errors propagated.
fn collect(c: &Curve, model: Sum, report: FitReport, spread: f64, finest: f64) -> PeakFit {
    let p = &report.params;
    let converged = report.converged;
    // A derived quantity `value` with gradient `terms` (parameter, derivative).
    let derived = |value: f64, terms: &[(usize, f64)]| {
        let error = (|| {
            if !converged {
                return None;
            }
            let free: Vec<(usize, f64)> = terms
                .iter()
                .copied()
                .filter(|&(i, _)| report.state[i] != ParamState::Fixed)
                .collect();
            if free.is_empty() {
                return Some(0.0);
            }
            if free
                .iter()
                .any(|&(i, _)| report.state[i] != ParamState::Free)
            {
                return None;
            }
            let cov = report.covariance.as_ref()?;
            let mut var = 0.0;
            for &(i, gi) in &free {
                for &(j, gj) in &free {
                    var += gi * gj * cov.get(i, j);
                }
            }
            (var >= 0.0).then(|| var.sqrt())
        })();
        Value { value, error }
    };
    let own = |i: usize| derived(p[i], &[(i, 1.0)]);

    let mut warnings = Vec::new();
    if !converged {
        warnings.push(format!(
            "the fit did not converge ({:?}): these are not results",
            report.termination
        ));
    }
    if report.errors_withheld.is_some() {
        warnings.push("the fit is exact to rounding: no error estimates".to_string());
    }
    let mut peaks = Vec::new();
    for (k, s) in model.peaks.iter().enumerate() {
        let n = k + 1;
        let (a, w) = (p[s.area], p[s.width]);
        let extra = s.extra.map_or(0.0, |i| p[i]);
        let at_bound = |i: usize| {
            matches!(
                report.state[i],
                ParamState::AtLowerBound | ParamState::AtUpperBound
            )
        };
        for (i, name) in [
            (Some(s.center), "centre"),
            (Some(s.area), "area"),
            (Some(s.width), "width"),
            (s.extra, "shape parameter"),
        ] {
            if i.is_some_and(at_bound) {
                warnings.push(format!("peak {n}: the {name} ended on its bound"));
            }
        }
        let (height, fwhm) = match s.shape {
            Shape::Gauss | Shape::Lorentz => {
                let unit = if s.shape == Shape::Gauss {
                    gauss(0.0, w)
                } else {
                    lorentz(0.0, w)
                };
                (
                    derived(a * unit.0, &[(s.area, unit.0), (s.width, a * unit.2)]),
                    own(s.width),
                )
            }
            Shape::PseudoVoigt => {
                let (g, l) = (gauss(0.0, w), lorentz(0.0, w));
                let unit = extra * l.0 + (1.0 - extra) * g.0;
                let by_w = extra * l.2 + (1.0 - extra) * g.2;
                let mut terms = vec![(s.area, unit), (s.width, a * by_w)];
                terms.extend(s.extra.map(|i| (i, a * (l.0 - g.0))));
                (derived(a * unit, &terms), own(s.width))
            }
            Shape::Voigt => {
                let v = voigt(0.0, w, extra);
                let f = voigt_fwhm(w, extra);
                let mut height = vec![(s.area, v.0), (s.width, a * v.2)];
                let mut width = vec![(s.width, f.1)];
                if let Some(i) = s.extra {
                    height.push((i, a * v.3));
                    width.push((i, f.2));
                }
                (derived(a * v.0, &height), derived(f.0, &width))
            }
        };
        if fwhm.value < finest {
            warnings.push(format!(
                "peak {n}: narrower than the step between points, its shape is not measured"
            ));
        }
        if height.value.abs() > 3.0 * spread {
            warnings.push(format!("peak {n}: far higher than the data range"));
        }
        peaks.push(FittedPeak {
            shape: s.shape,
            center: own(s.center),
            area: own(s.area),
            height,
            fwhm,
            fwhm_gauss: (s.shape == Shape::Voigt).then(|| own(s.width)),
            fwhm_lorentz: s.extra.filter(|_| s.shape == Shape::Voigt).map(own),
            eta: s.extra.filter(|_| s.shape == Shape::PseudoVoigt).map(own),
        });
    }
    if let Some(cor) = &report.correlation {
        let worst = (0..p.len())
            .flat_map(|i| (i + 1..p.len()).map(move |j| (i, j)))
            .map(|(i, j)| cor.get(i, j).abs())
            .filter(|v| v.is_finite())
            .fold(0.0, f64::max);
        if worst > 0.99 {
            warnings.push(format!(
                "two parameters are correlated at {worst:.4}: the data barely separate them"
            ));
        }
    }

    // Powers of (x - x_ref) / scale to powers of (x - x_ref).
    let baseline = (0..model.terms)
        .map(|k| {
            let f = model.scale.powi(-(k as i32));
            derived(p[k] * f, &[(k, f)])
        })
        .collect();
    let fitted = c.x().iter().map(|&x| model.eval(&[x], p)).collect();
    PeakFit {
        peaks,
        baseline,
        x_ref: model.x_ref,
        fitted,
        converged,
        termination: report.termination,
        warnings,
        report,
    }
}
