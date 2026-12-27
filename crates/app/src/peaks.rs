//! The peak workspace of one curve: a baseline, the peaks found above it and the fit of all
//! of them, as plain values and pure functions. The engine is `exodus-signal`.

use crate::process::{BaseMethod, BaselineSpec, OutCol, Series, baseline_of};
use exodus_model::MISSING;
use exodus_signal::peakfit::{
    FittedPeak, PeakFit, PeakFitOptions, PeakSpec, Setting, Shape, Value, fit_peaks,
};
use exodus_signal::peaks::{self, Criteria, Reference};
use exodus_signal::{Curve, is_missing};

/// More peaks than this are not fitted together: the preview would take too long and the
/// result would mean little.
pub const MOST_PEAKS: usize = 40;

pub const SHAPES: [Shape; 4] = [
    Shape::Gauss,
    Shape::Lorentz,
    Shape::Voigt,
    Shape::PseudoVoigt,
];

pub fn shape_name(s: Shape) -> &'static str {
    match s {
        Shape::Gauss => "Gauss",
        Shape::Lorentz => "Lorentz",
        Shape::Voigt => "Voigt",
        Shape::PseudoVoigt => "Pseudo-Voigt",
    }
}

/// One peak of the workspace and what the person decided about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cfg {
    pub center: f64,
    /// Added or moved by hand: it stays when the search changes.
    pub manual: bool,
    pub shape: Option<Shape>,
    /// The centre or width is held at this value.
    pub fix_center: Option<f64>,
    pub fix_width: Option<f64>,
    /// Bounds of the centre and the width.
    pub center_bounds: (Option<f64>, Option<f64>),
    pub width_bounds: (Option<f64>, Option<f64>),
}

impl Cfg {
    pub fn at(center: f64) -> Cfg {
        Cfg {
            center,
            manual: false,
            shape: None,
            fix_center: None,
            fix_width: None,
            center_bounds: (None, None),
            width_bounds: (None, None),
        }
    }

    /// Whether the search may drop it.
    fn custom(&self) -> bool {
        *self
            != Cfg {
                center: self.center,
                ..Cfg::at(0.0)
            }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub baseline: BaselineSpec,
    /// The smallest prominence of a found peak, in units of the noise.
    pub sensitivity: f64,
    pub shape: Shape,
    pub share_width: bool,
    pub peaks: Vec<Cfg>,
    /// Places where the person removed a peak.
    pub removed: Vec<f64>,
}

impl Default for Workspace {
    fn default() -> Self {
        Workspace {
            baseline: BaselineSpec {
                method: BaseMethod::Constant,
                ..BaselineSpec::default()
            },
            sensitivity: 10.0,
            shape: Shape::Gauss,
            share_width: false,
            peaks: Vec::new(),
            removed: Vec::new(),
        }
    }
}

impl Workspace {
    /// What the result depends on: the peaks the search put there are not part of it.
    pub fn input(&self) -> String {
        let own: Vec<&Cfg> = self.peaks.iter().filter(|p| p.custom()).collect();
        format!(
            "{:?}|{}|{:?}|{}|{own:?}|{:?}",
            self.baseline, self.sensitivity, self.shape, self.share_width, self.removed
        )
    }

    /// Removes peak `k` and remembers the place.
    pub fn remove(&mut self, k: usize) {
        if k < self.peaks.len() {
            let p = self.peaks.remove(k);
            self.removed.push(p.center);
        }
    }

    /// Puts peak `k` at `x` by hand. The place it was found at is retired, or the search
    /// would add a second peak there, on top of this one.
    pub fn place(&mut self, k: usize, x: f64, near: f64) {
        let Some(p) = self.peaks.get_mut(k) else {
            return;
        };
        if !p.manual && (p.center - x).abs() > near {
            self.removed.push(p.center);
        }
        p.manual = true;
        p.center = x;
    }

    /// Adds a peak by hand at `x`, keeping the list in X order.
    pub fn add(&mut self, x: f64, near: f64) -> usize {
        self.removed.retain(|r| (r - x).abs() > near);
        let k = self.peaks.partition_point(|p| p.center < x);
        self.peaks.insert(
            k,
            Cfg {
                manual: true,
                ..Cfg::at(x)
            },
        );
        k
    }

    /// The peaks to fit, from what is kept and what the search `found`.
    fn merged(&self, found: &[f64], near: f64) -> Vec<Cfg> {
        let mut out: Vec<Cfg> = self.peaks.iter().filter(|p| p.custom()).cloned().collect();
        for &x in found {
            let taken = out
                .iter()
                .map(|p| p.center)
                .chain(self.removed.iter().copied());
            if !taken.into_iter().any(|c| (c - x).abs() <= near) {
                out.push(Cfg::at(x));
            }
        }
        out.sort_by(|a, b| a.center.total_cmp(&b.center));
        out
    }
}

/// How close two places are to count as one peak.
pub fn near(x: &[f64]) -> f64 {
    let range = x.last().unwrap_or(&0.0) - x.first().unwrap_or(&0.0);
    (range / 200.0).max(2.0 * range / x.len().max(1) as f64)
}

#[derive(Clone, Debug)]
pub struct Computed {
    pub curve: Curve,
    /// The baseline at every point; zeros when it is fitted with the peaks or absent.
    pub base: Vec<f64>,
    pub peaks: Vec<Cfg>,
    /// The fit, or why there is none. `None` without peaks.
    pub fit: Option<Result<PeakFit, String>>,
    /// Why the baseline must not be used.
    pub bad_baseline: Option<String>,
}

impl Computed {
    /// The baseline at point `i`, with the one the fit found.
    pub fn base_at(&self, i: usize) -> f64 {
        let fitted = match &self.fit {
            Some(Ok(f)) => f.baseline_at(self.curve.x()[i]),
            _ => 0.0,
        };
        self.base[i] + fitted
    }

    /// The baseline at `x`, linearly between the points, with the one the fit found.
    pub fn base_between(&self, x: f64) -> f64 {
        let xs = self.curve.x();
        let i = xs.partition_point(|&v| v < x).clamp(1, xs.len() - 1);
        let t = ((x - xs[i - 1]) / (xs[i] - xs[i - 1])).clamp(0.0, 1.0);
        let flat = self.base[i - 1] + t * (self.base[i] - self.base[i - 1]);
        match &self.fit {
            Some(Ok(f)) => flat + f.baseline_at(x),
            _ => flat,
        }
    }

    /// Where peak `k` of the workspace is shown: on the fitted curve at its fitted position
    /// when the fit is a result, else on the data where it was found or put.
    pub fn top_of(&self, k: usize, placed: &[Cfg]) -> (f64, f64) {
        match &self.fit {
            Some(Ok(f)) if f.converged && f.peaks.len() == placed.len() => {
                let x = f.peaks[k].center.value;
                let sum: f64 = (0..f.peaks.len()).map(|j| f.peak_at(j, x)).sum();
                (x, self.base_between(x) + sum)
            }
            _ => {
                let (x, xs) = (placed[k].center, self.curve.x());
                let i = xs.partition_point(|&v| v < x).min(xs.len() - 1);
                (x, self.curve.y()[i])
            }
        }
    }

    /// Everything a person must know before using the numbers.
    pub fn warnings(&self) -> Vec<String> {
        match &self.fit {
            Some(Ok(f)) => f.warnings.clone(),
            _ => Vec::new(),
        }
    }

    /// Why nothing can be applied.
    pub fn blocked(&self) -> Option<String> {
        if let Some(b) = &self.bad_baseline {
            return Some(b.clone());
        }
        match &self.fit {
            None => Some("No peaks: lower the threshold or click the graph to add one".into()),
            Some(Err(e)) => Some(e.clone()),
            Some(Ok(f)) if !f.converged => {
                Some("The fit did not converge: these are not results".into())
            }
            Some(Ok(_)) => None,
        }
    }
}

/// The fit specification of each peak.
fn specs(ws: &Workspace, peaks: &[Cfg]) -> Vec<PeakSpec> {
    let mut first_of: Vec<(Shape, usize)> = Vec::new();
    peaks
        .iter()
        .enumerate()
        .map(|(k, p)| {
            let shape = p.shape.unwrap_or(ws.shape);
            let mut s = PeakSpec::at(shape, p.center);
            let free = |start: Option<f64>, (lower, upper): (Option<f64>, Option<f64>)| {
                // The engine refuses a start outside the bounds: move it in.
                let start = start.map(|v| {
                    let v = lower.map_or(v, |l| v.max(l));
                    upper.map_or(v, |u| v.min(u))
                });
                Setting::Free {
                    start,
                    lower,
                    upper,
                }
            };
            s.center = match p.fix_center {
                Some(v) => Setting::Fixed(v),
                None => free(Some(p.center), p.center_bounds),
            };
            s.width = match p.fix_width {
                Some(v) => Setting::Fixed(v),
                None => free(None, p.width_bounds),
            };
            if ws.share_width {
                match first_of.iter().find(|(s, _)| *s == shape) {
                    Some(&(_, j)) if p.fix_width.is_none() => s.width = Setting::SharedWith(j),
                    Some(_) => {}
                    None => first_of.push((shape, k)),
                }
            }
            s
        })
        .collect()
}

/// Baseline, search and fit of `src` with the choices of `ws`.
pub fn compute(src: &Series, ws: &Workspace) -> Result<Computed, String> {
    let e = |e: exodus_signal::Error| e.to_string();
    let curve = src.curve()?;
    let (base, bad_baseline) = baseline_of(&curve, &ws.baseline)?;
    let flat: Vec<f64> = curve.y().iter().zip(&base).map(|(y, b)| y - b).collect();
    let above = Curve::new(curve.x(), &flat, exodus_signal::Duplicates::Refuse).map_err(e)?;
    let noise = peaks::noise(&above).map_err(e)?;
    let spread = {
        let lo = flat.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = flat.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        hi - lo
    };
    let criteria = Criteria {
        // Noise free data: a small share of the range stands for the noise.
        min_prominence: Some(ws.sensitivity * noise.max(spread * 1e-3)),
        ..Criteria::default()
    };
    let reference = match ws.baseline.method {
        BaseMethod::Constant | BaseMethod::Linear => Reference::Limits,
        _ => Reference::Zero,
    };
    let found: Vec<f64> = peaks::find_peaks(&above, criteria, reference)
        .map_err(e)?
        .iter()
        .map(|p| p.x)
        .collect();
    let list = ws.merged(&found, near(curve.x()));
    let fit = (!list.is_empty()).then(|| {
        if list.len() > MOST_PEAKS {
            return Err(format!(
                "{} peaks are too many to fit together (at most {MOST_PEAKS}): raise the \
                 threshold",
                list.len()
            ));
        }
        let options = PeakFitOptions {
            baseline_degree: ws.baseline.method.fitted_degree(),
            ..PeakFitOptions::default()
        };
        fit_peaks(&above, &specs(ws, &list), &options).map_err(e)
    });
    Ok(Computed {
        curve,
        base,
        peaks: list,
        fit,
        bad_baseline,
    })
}

/// What Apply writes: columns on the source rows, and the table sheet.
pub struct Applied {
    /// Baseline, the fitted sum, then one column per peak on the baseline.
    pub columns: Vec<OutCol>,
    pub table: Vec<(String, String, TableData)>,
}

pub enum TableData {
    Numbers(Vec<f64>),
    Text(Vec<String>),
}

pub fn apply(src: &Series, ws: &Workspace, done: &Computed) -> Result<Applied, String> {
    if let Some(why) = done.blocked() {
        return Err(why);
    }
    let Some(Ok(fit)) = &done.fit else {
        return Err("There is no fit".into());
    };
    let c = &done.curve;
    let mut how = format!("Fit of column {}, {}", src.column, ws.baseline.words());
    if ws.share_width {
        how.push_str(", one width per shape");
    }
    for w in &fit.warnings {
        how.push_str(&format!(". {w}"));
    }
    let col = |long: String, comments: String, v: Vec<f64>| OutCol {
        long_name: long,
        units: src.units.clone(),
        comments,
        values: c.scatter(&v),
    };
    let base: Vec<f64> = (0..c.len()).map(|i| done.base_at(i)).collect();
    let has_base = ws.baseline.method != BaseMethod::Zero;
    let mut columns = Vec::new();
    if has_base {
        columns.push(col(
            format!("Baseline of {}", src.label),
            how.clone(),
            base.clone(),
        ));
    }
    let sum = fit
        .fitted
        .iter()
        .zip(&done.base)
        .map(|(f, b)| f + b)
        .collect();
    columns.push(col(format!("Fit of {}", src.label), how.clone(), sum));
    for (k, p) in fit.peaks.iter().enumerate() {
        let v = c
            .x()
            .iter()
            .enumerate()
            .map(|(i, &x)| fit.peak_at(k, x) + base[i])
            .collect();
        let on = if has_base {
            ", drawn on the baseline"
        } else {
            ""
        };
        columns.push(col(
            format!("Peak {} of {}", k + 1, src.label),
            format!(
                "Peak {}: {} at {}{on}. {how}",
                k + 1,
                shape_name(p.shape),
                crate::table::number(p.center.value)
            ),
            v,
        ));
    }
    let numbers =
        |f: &dyn Fn(&FittedPeak) -> f64| TableData::Numbers(fit.peaks.iter().map(f).collect());
    let error = |v: Value| v.error.unwrap_or(MISSING);
    let area_units = match (src.units.as_str(), src.x_units.as_str()) {
        (y, "") => y.to_string(),
        ("", x) => x.to_string(),
        (y, x) => format!("{y}\u{b7}{x}"),
    };
    let (xu, yu) = (src.x_units.clone(), src.units.clone());
    let mut table = vec![
        (
            "Peak".to_string(),
            String::new(),
            TableData::Numbers((1..=fit.peaks.len()).map(|k| k as f64).collect()),
        ),
        (
            "Shape".to_string(),
            String::new(),
            TableData::Text(
                fit.peaks
                    .iter()
                    .map(|p| shape_name(p.shape).into())
                    .collect(),
            ),
        ),
    ];
    type Get = fn(&FittedPeak) -> Value;
    let quantities: [(&str, &str, Get); 4] = [
        ("Position", xu.as_str(), |p| p.center),
        ("Height", yu.as_str(), |p| p.height),
        ("Area", area_units.as_str(), |p| p.area),
        ("FWHM", xu.as_str(), |p| p.fwhm),
    ];
    for (name, units, get) in quantities {
        table.push((name.into(), units.into(), numbers(&|p| get(p).value)));
        table.push((
            format!("{name} error"),
            units.into(),
            numbers(&|p| error(get(p))),
        ));
    }
    debug_assert!(base.iter().all(|v| !is_missing(*v)));
    Ok(Applied { columns, table })
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_signal::shapes::gauss;

    fn series() -> Series {
        let x: Vec<f64> = (0..600).map(|i| i as f64 * 0.1).collect();
        let y = x
            .iter()
            .map(|&x| {
                2.0 + 40.0 * gauss(x - 20.0, 3.0).0
                    + 25.0 * gauss(x - 34.0, 3.0).0
                    + 0.02 * (91.0 * x).sin()
            })
            .collect();
        Series {
            column: "B".into(),
            label: "B".into(),
            x,
            y,
            ..Series::default()
        }
    }

    #[test]
    fn two_peaks_are_found_fitted_and_written() {
        let ws = Workspace::default();
        let done = compute(&series(), &ws).unwrap();
        assert_eq!(done.peaks.len(), 2, "{:?}", done.peaks);
        assert_eq!(done.blocked(), None);
        let Some(Ok(f)) = &done.fit else { panic!() };
        assert!((f.peaks[0].area.value - 40.0).abs() < 0.3);
        let a = apply(&series(), &ws, &done).unwrap();
        assert_eq!(a.columns.len(), 4);
        let TableData::Numbers(areas) = &a.table[6].2 else {
            panic!()
        };
        assert_eq!(areas[0].to_bits(), f.peaks[0].area.value.to_bits());
    }

    #[test]
    fn a_placed_peak_is_not_found_a_second_time() {
        let mut ws = Workspace {
            peaks: vec![Cfg::at(3.0)],
            ..Workspace::default()
        };
        ws.place(0, 3.5, 0.1);
        let merged = ws.merged(&[3.0], 0.1);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].center, 3.5);
    }

    #[test]
    fn a_removed_peak_stays_removed_and_an_added_one_stays() {
        let mut ws = Workspace::default();
        ws.peaks = compute(&series(), &ws).unwrap().peaks;
        ws.remove(1);
        ws.add(50.0, 0.3);
        ws.sensitivity = 20.0;
        let got: Vec<i64> = compute(&series(), &ws)
            .unwrap()
            .peaks
            .iter()
            .map(|p| p.center.round() as i64)
            .collect();
        assert_eq!(got, [20, 50]);
    }

    #[test]
    fn shared_and_fixed_widths_reach_the_fit() {
        let mut ws = Workspace {
            share_width: true,
            ..Workspace::default()
        };
        let done = compute(&series(), &ws).unwrap();
        let Some(Ok(f)) = &done.fit else { panic!() };
        assert_eq!(f.peaks[0].fwhm.value, f.peaks[1].fwhm.value);
        ws.share_width = false;
        ws.peaks = done.peaks.clone();
        ws.peaks[0].fix_width = Some(3.0);
        let done = compute(&series(), &ws).unwrap();
        let Some(Ok(f)) = &done.fit else { panic!() };
        assert_eq!(f.peaks[0].fwhm.value, 3.0);
    }
}
