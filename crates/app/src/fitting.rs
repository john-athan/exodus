//! Fitting a plot of the project: which points, which weights, the fit itself, and what it
//! leaves in the project. Pure: no drawing, no window; tested with synthetic data.
//!
//! A fit is kept the way Origin keeps one, as windows of the project, so the existing views
//! show it: the fitted curve is a plot of its own in the source layer (data in a workbook
//! `FitCurve1`), the residuals are a graph of their own, and the report is a note the window
//! draws as a report. These windows live in one folder appended at the end of the project, so
//! the tree rows of everything that was there before never move.
//!
//! Every fit, refit or removal is one undoable step: [`State`] is a snapshot of everything a
//! fit can change (the records, the fit folder, the source layer's plots and legend), and a
//! [`Swap`] holds the snapshots before and after.
//!
//! What a fit reports is never dressed up: a fit that did not converge has a [`Status::Failed`]
//! and no curve; errors that are not there have a reason ([`Outcome::errors_absent`]).

use crate::fitlib::Func;
use crate::fitmodel::{FitModel, ModelKind, Unit};
use exodus_fit::{
    Data, FitReport, FitSettings, GlobalDataset, LinearOptions, Matrix, Param, ParamState,
    Precision, Termination, Weighting, fit, fit_global, polynomial_fit,
};
use exodus_model::{
    Axis, Column, ColumnData, ColumnRef, Designation, Folder, FunctionCurve, Graph, Layer, MISSING,
    Note, Plot, PlotKind, PlotStyle, Project, Rect, Rgba, Scale, Symbol, TextLabel, Window,
    WindowId, Workbook, Worksheet, is_missing,
};
use exodus_plot::{DataSource, ProjectData};
use std::collections::{BTreeMap, BTreeSet};

/// The fitted curve's colour: the mockup's orange, on the page in both palettes.
pub const FIT_COLOR: Rgba = Rgba(0xD9, 0x48, 0x0F, 255);
/// Confidence level of the intervals.
pub const CONFIDENCE: f64 = 0.95;
/// Points of the drawn fit curve.
const CURVE_POINTS: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weights {
    None,
    /// `w = 1 / sigma^2` from the plot's Y error column.
    Instrumental,
    /// `w = 1 / y`: counting data.
    Statistical,
    /// `w` itself from the plot's Y error column (Origin's direct weighting).
    Direct,
}

impl Weights {
    /// The weights read the plot's Y error column.
    pub fn needs_column(self) -> bool {
        matches!(self, Weights::Instrumental | Weights::Direct)
    }
}

/// What to fit and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub model: ModelKind,
    pub weights: Weights,
    /// Start values typed by the user; `None` means the model's own heuristic. A locked
    /// parameter keeps its start value.
    pub starts: Option<Vec<f64>>,
    pub locked: Vec<bool>,
    /// Lower and upper bound of each parameter; `None`: none.
    pub bounds: Vec<(Option<f64>, Option<f64>)>,
    /// Worksheet rows to fit; `None` means every point of the plot.
    pub rows: Option<BTreeSet<usize>>,
    /// Only points with x from the first to the second value are fitted.
    pub x_range: (Option<f64>, Option<f64>),
    /// Draw the confidence band, the prediction band.
    pub bands: (bool, bool),
}

impl Spec {
    pub fn new(model: ModelKind, weights: Weights, rows: Option<BTreeSet<usize>>) -> Spec {
        Spec {
            locked: vec![false; model.n_params()],
            bounds: vec![(None, None); model.n_params()],
            model,
            weights,
            starts: None,
            rows,
            x_range: (None, None),
            bands: (false, false),
        }
    }

    /// The same fit with another model: start values and locks belong to the old one.
    pub fn with_model(&self, model: ModelKind) -> Spec {
        Spec {
            locked: vec![false; model.n_params()],
            bounds: vec![(None, None); model.n_params()],
            model,
            starts: None,
            ..self.clone()
        }
    }
}

/// The plot a fit belongs to: the graph by its window id (a file may hold two graphs of one
/// name, `22852285__Static_mechanical_tests.opju`), with its name for messages; layer and plot
/// by index. A target without an id (`WindowId::NONE`) finds its graph by name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    pub graph: String,
    pub graph_id: WindowId,
    pub layer: usize,
    pub plot: usize,
}

/// The points of a plot a fit uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Points {
    /// Worksheet row of each point.
    pub rows: Vec<usize>,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// Standard deviations from the Y error column, with instrumental weights.
    pub sigma: Option<Vec<f64>>,
    /// Rows of the range Origin masked in the x, y or error column that hold numbers: left
    /// out of the fit, and counted for the report.
    pub masked: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    /// Levenberg-Marquardt converged (an exact fit at the noise floor included).
    Converged {
        termination: Termination,
        iterations: usize,
    },
    /// A model linear in its parameters, solved directly by QR.
    Solved {
        ill_conditioned: bool,
        double_double: bool,
    },
    /// Levenberg-Marquardt stopped without converging: nothing here is a result.
    Failed {
        termination: Termination,
        iterations: usize,
    },
}

impl Status {
    /// The parameters are a result.
    pub fn usable(self) -> bool {
        !matches!(self, Status::Failed { .. })
    }

    /// The badge: short, and true.
    pub fn badge(self) -> String {
        match self {
            Status::Converged {
                termination: Termination::NoiseFloor,
                iterations,
            } => format!("Exact fit \u{b7} {iterations} it."),
            Status::Converged { iterations, .. } => format!("Converged \u{b7} {iterations} it."),
            Status::Solved {
                ill_conditioned: true,
                ..
            } => "Ill-conditioned".into(),
            Status::Solved { .. } => "Solved \u{b7} linear".into(),
            Status::Failed { termination, .. } => match termination {
                Termination::MaxIterations => "Not converged".into(),
                Termination::SingularJacobian => "Not determined".into(),
                Termination::NonFiniteValues => "Not finite".into(),
                Termination::Stalled => "Stalled".into(),
                _ => "Stopped".into(),
            },
        }
    }

    /// The badge's warning colour is for anything a reader must not take at face value.
    pub fn warns(self) -> bool {
        matches!(
            self,
            Status::Failed { .. }
                | Status::Solved {
                    ill_conditioned: true,
                    ..
                }
        )
    }

    /// What happened, in a sentence, for the badge's tooltip and the report.
    pub fn explain(self, max_iterations: usize) -> String {
        match self {
            Status::Converged {
                termination,
                iterations,
            } => {
                let how = match termination {
                    Termination::ConvergedChi2 => "on chi-square",
                    Termination::ConvergedParameters => "on the parameter step",
                    Termination::ConvergedChi2AndParameters => "on chi-square and parameter step",
                    Termination::ConvergedGradient => "on the gradient",
                    Termination::NoiseFloor => "to an exact fit at rounding level",
                    _ => "",
                };
                let its = if iterations == 1 {
                    "iteration"
                } else {
                    "iterations"
                };
                format!(
                    "Converged {how} after {iterations} {its}, at a stationary point with a full-rank Jacobian."
                )
            }
            Status::Solved {
                ill_conditioned,
                double_double,
            } => {
                let mut s = "Linear least squares, solved directly by QR".to_string();
                if double_double {
                    s.push_str(" in double-double arithmetic");
                }
                s.push('.');
                if ill_conditioned {
                    s.push_str(
                        " The design is ill-conditioned: rounding the data alone can move the 8th digit.",
                    );
                }
                s
            }
            Status::Failed {
                termination,
                iterations,
            } => match termination {
                Termination::MaxIterations => format!(
                    "Not converged: the iteration limit ({max_iterations}) ran out. The values are not a result; start closer to the data or fit a smaller range."
                ),
                Termination::SingularJacobian => format!(
                    "Not determined after {iterations} iterations: a parameter has no effect or depends on others. Lock one or choose a simpler model."
                ),
                Termination::NonFiniteValues => format!(
                    "The model, its chi-square or a statistic went to NaN or infinity after {iterations} iterations (values near 1e300 overflow when squared). Change a start value, rescale the data or fit a smaller range."
                ),
                Termination::Stalled => format!(
                    "Stalled after {iterations} iterations away from a minimum. Try other start values."
                ),
                other => format!("Stopped after {iterations} iterations ({other:?})."),
            },
        }
    }
}

/// A fit's numbers. Read [`Outcome::status`] first: with [`Status::Failed`] only `starts` and
/// the counts mean anything.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub status: Status,
    pub params: Vec<f64>,
    /// The start values the fit began from.
    pub starts: Vec<f64>,
    pub fixed: Vec<bool>,
    /// Parameters the fit ended on a bound with.
    pub state: Vec<ParamState>,
    pub std_errors: Vec<Option<f64>>,
    pub conf_int: Vec<Option<(f64, f64)>>,
    pub t_values: Vec<Option<f64>>,
    pub p_values: Vec<Option<f64>>,
    pub covariance: Option<Matrix>,
    pub correlation: Option<Matrix>,
    pub n_obs: usize,
    /// Points Origin masked, left out of the fit ([`Points::masked`]).
    pub masked: usize,
    pub dof: usize,
    /// Degrees of freedom behind the errors: of all plots together in a global fit, else `dof`.
    pub error_dof: usize,
    pub chi2: f64,
    pub reduced_chi2: Option<f64>,
    pub r_squared: Option<f64>,
    pub adj_r_squared: Option<f64>,
    /// `y - f` at each fitted point, unweighted.
    pub residuals: Vec<f64>,
    /// Why there are no standard errors, when there are none for a usable fit.
    pub errors_absent: Option<String>,
    pub weighted: bool,
    /// Range and finest spacing of the fitted x values, for [`poor_reasons`].
    pub x_extent: Option<XExtent>,
    /// Why a converged fit is poorly determined, in plain words (empty when it is not).
    pub poor: Vec<String>,
}

/// The fitted x values: their range and the smallest gap between neighbours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XExtent {
    pub min: f64,
    pub max: f64,
    pub min_dx: f64,
}

impl XExtent {
    /// `None` without a finite x value.
    pub fn of(x: &[f64]) -> Option<XExtent> {
        let mut v: Vec<f64> = x.iter().copied().filter(|a| a.is_finite()).collect();
        if v.is_empty() {
            return None;
        }
        v.sort_by(f64::total_cmp);
        let min_dx = v
            .windows(2)
            .map(|w| w[1] - w[0])
            .filter(|d| *d > 0.0)
            .fold(f64::INFINITY, f64::min);
        Some(XExtent {
            min: v[0],
            max: v[v.len() - 1],
            min_dx,
        })
    }
}

/// A pair of free parameters this correlated cannot be told apart.
pub const POOR_CORRELATION: f64 = 0.999;

/// The sentence for the badge's tooltip: the rule, once.
pub const POOR_RULE: &str = "Converged, but a parameter's error exceeds its value, two parameters are almost perfectly correlated (|r| of 0.999 or more), or a peak lies outside the data or is narrower than the point spacing, so the numbers do not pin the model down.";

/// Why a converged fit of `model` is poorly determined, one plain sentence per reason, first
/// reason first (parameters in catalogue order, then correlations, then the peak checks).
///
/// 1. A free parameter whose error is larger than its value (`|se| > |value|`). A value of
///    exactly 0 counts only for an x-unit parameter (location or width, `Unit::X`), and then
///    for any `se > 0`; for the others (an offset or an area at 0) the relative error says
///    nothing.
/// 2. Two free parameters with `|r| >= 0.999`.
/// 3. A peak model (Gaussian, Lorentzian) with its centre outside the fitted x range.
/// 4. A peak model with a width below the smallest x spacing of the fitted points.
///
/// Missing errors or correlations never flag anything: nothing is known then.
pub fn poor_reasons(model: &ModelKind, o: &Outcome) -> Vec<String> {
    if !matches!(o.status, Status::Converged { .. }) {
        return Vec::new();
    }
    let names = model.params();
    let free = |k: usize| !o.fixed.get(k).copied().unwrap_or(false);
    let mut out = Vec::new();
    for (k, (name, unit)) in names.iter().enumerate() {
        let (Some(&v), Some(Some(se))) = (o.params.get(k), o.std_errors.get(k)) else {
            continue;
        };
        if !free(k) || !se.is_finite() {
            continue;
        }
        let bad = if v == 0.0 {
            *se > 0.0 && *unit == Unit::X
        } else {
            se.abs() > v.abs()
        };
        if bad {
            out.push(format!(
                "{name} is not determined: its error is larger than its value"
            ));
        }
    }
    if let Some(c) = &o.correlation {
        for i in 0..names.len().min(c.n_rows) {
            for j in (i + 1)..names.len().min(c.n_cols) {
                let r = c.get(i, j);
                if free(i) && free(j) && r.is_finite() && r.abs() >= POOR_CORRELATION {
                    out.push(format!(
                        "{} and {} cannot be told apart: correlation {:.3}",
                        names[i].0, names[j].0, r
                    ));
                }
            }
        }
    }
    let peak = match model {
        ModelKind::Gauss | ModelKind::Lorentz => Some((0, 1)),
        ModelKind::Lib(Func::GaussAmp) => Some((1, 2)),
        ModelKind::Lib(Func::PsdVoigt1 | Func::Voigt) => Some((1, 3)),
        _ => None,
    };
    if let Some((ic, iw)) = peak
        && let Some(e) = o.x_extent
    {
        // A Voigt is as wide as the wider of its two parts.
        let (xc, w) = (
            o.params[ic],
            match model {
                ModelKind::Lib(Func::Voigt) => o.params[3].abs().max(o.params[4].abs()),
                _ => o.params[iw],
            },
        );
        if xc < e.min || xc > e.max {
            out.push(format!(
                "xc lies outside the data ({} to {})",
                crate::numfmt::sig(e.min, 4),
                crate::numfmt::sig(e.max, 4)
            ));
        }
        if e.min_dx.is_finite() && w.abs() < e.min_dx {
            out.push(format!(
                "w is narrower than the point spacing ({})",
                crate::numfmt::sig(e.min_dx, 3)
            ));
        }
    }
    out
}

impl Outcome {
    /// The badge: the status, and "poorly determined" when [`Outcome::poor`] says so.
    pub fn badge(&self) -> String {
        if self.poor.is_empty() {
            self.status.badge()
        } else {
            "Converged, poorly determined".into()
        }
    }

    /// Warning colour for the badge.
    pub fn warns(&self) -> bool {
        self.status.warns() || !self.poor.is_empty()
    }
}

/// Settings every fit of the app uses: `exodus_fit`'s defaults, Origin's conventions.
pub fn settings() -> FitSettings {
    FitSettings {
        confidence_level: CONFIDENCE,
        scale_errors_by_reduced_chi2: true,
        ..FitSettings::default()
    }
}

/// The points of `plot` in `project`: rows with a missing or non-finite x or y are left out.
/// With instrumental weights every kept row needs a positive error value.
pub fn points(
    project: &Project,
    plot: &Plot,
    rows: Option<&BTreeSet<usize>>,
    weights: Weights,
    x_range: (Option<f64>, Option<f64>),
) -> Result<Points, String> {
    if plot.kind == PlotKind::Bar {
        return Err("A bar plot (x and y swapped) cannot be fitted yet".into());
    }
    let data = ProjectData::from_project(project);
    let y = data
        .values(&plot.y)
        .ok_or_else(|| format!("Column {} has no numbers", plot.y.column))?;
    let x: Vec<f64> = match &plot.x {
        Some(r) => data
            .values(r)
            .ok_or_else(|| format!("Column {} has no numbers", r.column))?
            .into_owned(),
        None => (0..y.len()).map(|i| plot.row_x(i)).collect(),
    };
    let sig = match weights {
        Weights::None | Weights::Statistical => None,
        Weights::Instrumental | Weights::Direct => {
            let r = plot
                .y_error
                .as_ref()
                .ok_or("This plot has no Y error column to weight by")?;
            Some(
                data.values(r)
                    .ok_or_else(|| format!("Error column {} has no numbers", r.column))?
                    .into_owned(),
            )
        }
    };
    let ok = |v: f64| !is_missing(v) && v.is_finite();
    // A row masked in any column the fit reads is out, as in Origin.
    let mut read = vec![&plot.y];
    read.extend(plot.x.as_ref());
    if weights.needs_column() {
        read.extend(plot.y_error.as_ref());
    }
    let masks: Vec<&exodus_model::Mask> = read.into_iter().filter_map(|r| data.mask(r)).collect();
    let mut out = Points {
        rows: Vec::new(),
        x: Vec::new(),
        y: Vec::new(),
        sigma: sig.as_ref().map(|_| Vec::new()),
        masked: 0,
    };
    let mut bad_sigma = Vec::new();
    for i in 0..x.len().min(y.len()) {
        if rows.is_some_and(|r| !r.contains(&i)) || !ok(x[i]) || !ok(y[i]) {
            continue;
        }
        if x_range.0.is_some_and(|a| x[i] < a) || x_range.1.is_some_and(|b| x[i] > b) {
            continue;
        }
        if masks.iter().any(|m| m.contains(i)) {
            out.masked += 1;
            continue;
        }
        if let (Some(s), Some(o)) = (&sig, out.sigma.as_mut()) {
            match s.get(i).copied().filter(|v| ok(*v) && *v > 0.0) {
                Some(v) => o.push(v),
                None => {
                    bad_sigma.push(i + 1);
                    continue;
                }
            }
        }
        out.rows.push(i);
        out.x.push(x[i]);
        out.y.push(y[i]);
    }
    if !bad_sigma.is_empty() {
        let list: Vec<String> = bad_sigma.iter().take(6).map(|r| r.to_string()).collect();
        let more = if bad_sigma.len() > 6 { ", ..." } else { "" };
        return Err(format!(
            "The Y error column has no positive value at row {}{more}: weight by it only where every point has one",
            list.join(", ")
        ));
    }
    if out.x.is_empty() {
        return Err(if out.masked > 0 {
            format!(
                "No points to fit: every row in the range is missing or masked ({} masked)",
                out.masked
            )
        } else if x_range != (None, None) {
            "No points to fit: none lies in the x range".into()
        } else {
            "No points to fit: every row in the range is missing".into()
        });
    }
    Ok(out)
}

/// The residual is at rounding level of the data, as `exodus_fit` defines its noise floor.
fn at_noise_floor(residuals: &[f64], y: &[f64]) -> bool {
    let norm = |v: &[f64]| v.iter().map(|a| a * a).sum::<f64>().sqrt();
    norm(residuals) <= 1e4 * f64::EPSILON * norm(y)
}

/// The report's line for points Origin masked: they were not fitted.
pub fn masked_note(n: usize) -> String {
    format!(
        "{n} {} masked, excluded",
        if n == 1 { "point" } else { "points" }
    )
}

fn no_dof() -> String {
    "No degrees of freedom: as many points as fitted parameters, so no error estimates".into()
}

fn exact() -> String {
    "Exact fit: no error estimates (the residuals are at rounding level)".into()
}

/// The lower bound of parameter `k` when none was typed. The widths of a Voigt start at 0, as
/// in Origin: the profile takes their size only, so the fit would otherwise stall at a pure
/// Gaussian or Lorentzian.
fn lowest(m: &ModelKind, k: usize) -> f64 {
    match m {
        ModelKind::Lib(Func::Voigt) if k >= 3 => 0.0,
        _ => f64::NEG_INFINITY,
    }
}

/// Fits `pts` with `spec`. Models linear in their parameters are solved by QR unless a
/// parameter is locked; everything else goes through Levenberg-Marquardt.
pub fn run(spec: &Spec, pts: &Points) -> Result<Outcome, String> {
    let m = &spec.model;
    if let Some(why) = m.refuses(&pts.x) {
        return Err(why);
    }
    let n = m.n_params();
    let locked: Vec<bool> = (0..n)
        .map(|k| spec.locked.get(k).copied().unwrap_or(false))
        .collect();
    let free = locked.iter().filter(|l| !**l).count();
    if free > pts.x.len() {
        return Err(underdetermined(free, pts.x.len()));
    }
    let bounds: Vec<(f64, f64)> = (0..n)
        .map(|k| {
            let (lo, hi) = spec.bounds.get(k).copied().unwrap_or((None, None));
            (lo.unwrap_or(lowest(m, k)), hi.unwrap_or(f64::INFINITY))
        })
        .collect();
    if let Some(k) = (0..n).find(|&k| bounds[k].0 > bounds[k].1) {
        return Err(format!(
            "The lower bound of {} is above its upper bound",
            m.params()[k].0
        ));
    }
    let bounded = bounds.iter().any(|b| b.0.is_finite() || b.1.is_finite());
    if m.is_linear() && !locked.iter().any(|l| *l) && !bounded {
        return run_linear(m, spec.weights, pts).map(|o| Outcome {
            masked: pts.masked,
            ..o
        });
    }
    let guessed = m.guess(&pts.x, &pts.y);
    let starts: Vec<f64> = match (&spec.starts, &guessed) {
        (Some(s), _) if s.len() == n => s.clone(),
        (_, Ok(g)) => g.clone(),
        (_, Err(e)) => return Err(format!("No start values: {e}. Type them in")),
    };
    if let Some(why) = non_finite_start(m, pts, &starts) {
        return Err(why);
    }
    // A start outside its bounds begins on the bound.
    let params: Vec<Param> = starts
        .iter()
        .zip(&locked)
        .zip(&bounds)
        .map(|((&v, &l), &(lo, hi))| {
            if l {
                Param::fixed(v)
            } else {
                Param::bounded(v.clamp(lo, hi), lo, hi)
            }
        })
        .collect();
    let starts: Vec<f64> = params.iter().map(|p| p.init).collect();
    let weighting = weighting(spec.weights, pts)?;
    let s = settings();
    let report = fit(
        &FitModel(m),
        &Data::new(pts.x.clone(), pts.y.clone()),
        &params,
        &weighting,
        &s,
    )
    .map_err(|e| match e {
        // The check compares slopes with finite differences at the start, down to steps of a
        // thousand units in the last place; a start where even those disagree (overflow far
        // from the data) is the user's to change.
        exodus_fit::FitError::InvalidJacobian { param } => format!(
            "Cannot start: at these start values the slope check fails for {}. A start value is far from the data; change it",
            m.params().get(param).map_or("a parameter".to_string(), |p| p.0.clone())
        ),
        e => fit_error_text(&e),
    })?;
    // `exodus_fit` withholds the errors of a residual at its noise floor on every path.
    let mut o = from_report(report, starts, locked, spec.weights != Weights::None);
    o.x_extent = XExtent::of(&pts.x);
    o.masked = pts.masked;
    o.poor = poor_reasons(m, &o);
    Ok(o)
}

/// The weights in the form `exodus_fit` takes.
fn weighting(w: Weights, pts: &Points) -> Result<Weighting, String> {
    let column = || pts.sigma.clone().ok_or("No Y error column to weight by");
    Ok(match w {
        Weights::None => Weighting::None,
        Weights::Instrumental => Weighting::Instrumental(column()?),
        Weights::Direct => Weighting::Direct(column()?),
        Weights::Statistical => {
            if let Some(i) = pts.y.iter().position(|v| *v <= 0.0) {
                return Err(format!(
                    "Statistical weights 1/y need y > 0; row {} is not",
                    pts.rows.get(i).map_or(i + 1, |r| r + 1)
                ));
            }
            Weighting::Statistical
        }
    })
}

/// More free parameters than points: no fit can tell them apart, so none is run.
fn underdetermined(free: usize, points: usize) -> String {
    format!(
        "Cannot fit: {} cannot determine {free} free parameters. Lock {} of them, choose a simpler model or fit more points",
        plural_points(points),
        free - points
    )
}

fn plural_points(n: usize) -> String {
    if n == 1 {
        "1 point".into()
    } else {
        format!("{n} points")
    }
}

/// Why the model cannot start: it is NaN or infinite at a point at the start values. When it
/// stays so at other parameter values too, the formula or the data is at fault (a division by
/// zero, a log of a negative number), not the start values, and the reason says so.
fn non_finite_start(m: &ModelKind, pts: &Points, starts: &[f64]) -> Option<String> {
    let i = (0..pts.x.len()).find(|&i| !m.eval(pts.x[i], starts).is_finite())?;
    let (x, row) = (pts.x[i], pts.rows.get(i).map_or(i + 1, |r| r + 1));
    let shown = crate::table::number(x);
    let others: [&dyn Fn(f64) -> f64; 3] =
        [&|p| p * 0.5 + 0.37, &|p| p * 2.0 - 1.3, &|p| -p + 0.71];
    let always = others.iter().all(|f| {
        let q: Vec<f64> = starts.iter().map(|&p| f(p)).collect();
        !m.eval(x, &q).is_finite()
    });
    Some(if always {
        format!(
            "Cannot fit: the formula is NaN or infinite at x = {shown} (row {row}) whatever the parameters, as from a division by zero or a log or root outside its range. Check the formula, or fit a range without that row"
        )
    } else {
        format!(
            "Cannot start: at these start values the model is NaN or infinite at x = {shown} (row {row}). Change a start value"
        )
    })
}

/// An error of `exodus_fit` in plain words. A missing value reaching the fit is the one the
/// fit refuses by name ([`exodus_fit::FitError::MissingInput`]): [`points`] leaves such rows
/// out, so seeing it means a row slipped past, and the sentence says what to do.
pub fn fit_error_text(e: &exodus_fit::FitError) -> String {
    match e {
        exodus_fit::FitError::MissingInput(what) => format!(
            "Cannot fit: a {what} value is missing (an empty cell). Rows with a missing x or y are left out of a fit, so select the rows that hold values"
        ),
        e => format!("Cannot fit: {e}"),
    }
}

/// A report of `exodus_fit` as the card shows it.
pub fn from_report(r: FitReport, starts: Vec<f64>, fixed: Vec<bool>, weighted: bool) -> Outcome {
    // A fit whose chi-square or statistics overflowed (a model near 1e300 squared) has no
    // result: "Converged" with Inf beside it would be a lie.
    let finite = r.chi2.is_finite()
        && r.reduced_chi2.is_none_or(f64::is_finite)
        && r.r_squared.is_none_or(f64::is_finite)
        && r.adj_r_squared.is_none_or(f64::is_finite)
        && r.params.iter().all(|p| p.is_finite());
    let status = if r.converged && !finite {
        Status::Failed {
            termination: Termination::NonFiniteValues,
            iterations: r.iterations,
        }
    } else if r.converged {
        Status::Converged {
            termination: r.termination,
            iterations: r.iterations,
        }
    } else {
        Status::Failed {
            termination: r.termination,
            iterations: r.iterations,
        }
    };
    let any_error = r
        .std_errors
        .iter()
        .zip(&r.state)
        .any(|(e, s)| e.is_some() && *s == ParamState::Free);
    let errors_absent = if !status.usable() || any_error {
        None
    } else if r.dof == 0 {
        Some(no_dof())
    } else if r.errors_withheld.is_some() {
        Some(exact())
    } else if r.state.iter().all(|s| *s == ParamState::Fixed) {
        Some("Every parameter is locked: nothing was fitted".into())
    } else {
        Some("No error estimates: the covariance is not defined at this point".into())
    };
    Outcome {
        status,
        params: r.params,
        starts,
        fixed,
        state: r.state,
        std_errors: r.std_errors,
        conf_int: r.conf_int,
        t_values: r.t_values,
        p_values: r.p_values,
        covariance: r.covariance,
        correlation: r.correlation,
        n_obs: r.n_obs,
        masked: 0,
        dof: r.dof,
        error_dof: r.dof,
        chi2: r.chi2,
        reduced_chi2: r.reduced_chi2,
        r_squared: r.r_squared,
        adj_r_squared: r.adj_r_squared,
        residuals: r.residuals,
        errors_absent,
        weighted,
        x_extent: None,
        poor: Vec::new(),
    }
}

fn run_linear(m: &ModelKind, w: Weights, pts: &Points) -> Result<Outcome, String> {
    let order = m.n_params() - 1;
    let weights: Option<Vec<f64>> = match weighting(w, pts)? {
        Weighting::None => None,
        Weighting::Instrumental(s) => Some(s.iter().map(|v| 1.0 / (v * v)).collect()),
        Weighting::Statistical => Some(pts.y.iter().map(|v| 1.0 / v).collect()),
        Weighting::Direct(w) => Some(w),
    };
    let opts = LinearOptions {
        weights,
        confidence_level: CONFIDENCE,
        scale_errors_by_reduced_chi2: true,
        ..LinearOptions::default()
    };
    let r = polynomial_fit(&pts.x, &pts.y, order, &opts).map_err(|e| match e {
        exodus_fit::FitError::RankDeficient { .. } => format!(
            "The data cannot determine a polynomial of order {order}: {e}. Choose a lower order"
        ),
        e => fit_error_text(&e),
    })?;
    let n = r.coefficients.len();
    let exact_fit = r.dof > 0 && at_noise_floor(&r.residuals, &pts.y);
    let (std_errors, covariance, conf_int, t_values, p_values, errors_absent) = if exact_fit {
        (
            vec![None; n],
            None,
            vec![None; n],
            vec![None; n],
            vec![None; n],
            Some(exact()),
        )
    } else if r.dof == 0 || r.std_errors.iter().all(Option::is_none) {
        (
            vec![None; n],
            None,
            vec![None; n],
            vec![None; n],
            vec![None; n],
            Some(no_dof()),
        )
    } else {
        (
            r.std_errors.clone(),
            r.covariance.clone(),
            r.conf_int.clone(),
            r.t_values.clone(),
            r.p_values.clone(),
            None,
        )
    };
    let correlation = covariance.as_ref().map(|c| {
        let mut data = vec![f64::NAN; n * n];
        for i in 0..n {
            for j in 0..n {
                data[i * n + j] = c.get(i, j) / (c.get(i, i) * c.get(j, j)).sqrt();
            }
        }
        Matrix {
            n_rows: n,
            n_cols: n,
            data,
        }
    });
    let reduced = (r.dof > 0).then_some(r.chi2 / r.dof as f64);
    Ok(Outcome {
        status: Status::Solved {
            ill_conditioned: r.ill_conditioned,
            double_double: r.precision == Precision::DoubleDouble,
        },
        starts: r.coefficients.clone(),
        params: r.coefficients,
        fixed: vec![false; n],
        state: vec![ParamState::Free; n],
        std_errors,
        conf_int,
        t_values,
        p_values,
        covariance,
        correlation,
        n_obs: r.n_obs,
        masked: 0,
        dof: r.dof,
        error_dof: r.dof,
        chi2: r.chi2,
        reduced_chi2: reduced,
        r_squared: r.r_squared,
        adj_r_squared: r.adj_r_squared,
        residuals: r.residuals,
        errors_absent,
        weighted: w != Weights::None,
        x_extent: XExtent::of(&pts.x),
        poor: Vec::new(),
    })
}

/// Names and units of the fitted columns, for labels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    pub book: String,
    /// The book's window id: two books of one name are told apart by it.
    pub book_id: exodus_model::WindowId,
    pub sheet: String,
    pub x_name: String,
    pub y_name: String,
    pub x_units: String,
    pub y_units: String,
    pub sigma_name: Option<String>,
}

/// One fit of the project.
#[derive(Clone, Debug, PartialEq)]
pub struct FitRecord {
    pub id: u32,
    pub target: Target,
    pub spec: Spec,
    /// `Err` when the fit could not even be attempted (too few points, a bad error column).
    pub result: Result<Outcome, String>,
    /// Worksheet rows actually fitted.
    pub rows: Vec<usize>,
    pub source: Source,
    pub curve_book: String,
    pub residual_graph: String,
    pub report: String,
    /// The fit of the same points this one replaced with another model, for the comparison.
    pub previous: Option<Compared>,
    /// The global fit this is one dataset of.
    pub group: Option<Group>,
    /// What a fit read from the file has to say: its numbers are no longer the file's.
    pub note: Option<String>,
}

/// A global fit: the plots fitted together and the parameters they share.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub members: Vec<Target>,
    pub shared: Vec<bool>,
}

impl FitRecord {
    pub fn outcome(&self) -> Option<&Outcome> {
        self.result.as_ref().ok()
    }

    /// Rows fitted, as a person reads them.
    pub fn range_text(&self) -> String {
        let chosen = self.spec.rows.is_some() || self.spec.x_range != (None, None);
        let r = range_text(chosen, &self.rows);
        match self.outcome().map_or(0, |o| o.masked) {
            0 => r,
            m => format!("{r}, {}", masked_note(m)),
        }
    }

    pub fn weights_text(&self) -> String {
        match (&self.spec.weights, &self.source.sigma_name) {
            (Weights::Instrumental, Some(c)) => format!("weights 1/\u{3c3}\u{b2} from {c}"),
            (Weights::Instrumental, None) => "weights 1/\u{3c3}\u{b2}".into(),
            (Weights::Statistical, _) => "weights 1/y".into(),
            (Weights::Direct, Some(c)) => format!("weights from {c}"),
            (Weights::Direct, None) => "direct weights".into(),
            (Weights::None, _) => "no weights".into(),
        }
    }
}

/// What a fit is compared by.
#[derive(Clone, Debug, PartialEq)]
pub struct Compared {
    pub name: String,
    pub aic: f64,
    pub bic: f64,
    pub chi2: f64,
    pub dof: usize,
    pub rows: Vec<usize>,
    pub weights: Weights,
}

/// Akaike's and the Bayesian information criterion, from the (weighted) residual sum of
/// squares: `n ln(chi2/n) + 2K` and `+ K ln n`, `K` the free parameters and the variance.
pub fn criteria(o: &Outcome) -> Option<(f64, f64)> {
    if !o.status.usable() || o.n_obs == 0 || o.chi2.is_nan() || o.chi2 <= 0.0 {
        return None;
    }
    let n = o.n_obs as f64;
    let k = (o.n_obs - o.dof + 1) as f64;
    let l = n * (o.chi2 / n).ln();
    Some((l + 2.0 * k, l + k * n.ln()))
}

fn compared(rec: &FitRecord) -> Option<Compared> {
    let o = rec.outcome()?;
    let (aic, bic) = criteria(o)?;
    Some(Compared {
        name: rec.spec.model.name(),
        aic,
        bic,
        chi2: o.chi2,
        dof: o.dof,
        rows: rec.rows.clone(),
        weights: rec.spec.weights,
    })
}

/// The F-test between two fits of the same points, `(F, p)`: whether the model with more
/// parameters lowers chi-square by more than chance. `None` where it says nothing (equal
/// numbers of parameters, or the larger model fits worse).
pub fn f_test(a: (f64, usize), b: (f64, usize)) -> Option<(f64, f64)> {
    let (simple, full) = if a.1 > b.1 { (a, b) } else { (b, a) };
    let d1 = simple.1.checked_sub(full.1).filter(|d| *d > 0)? as f64;
    let d2 = full.1 as f64;
    if d2 == 0.0 || full.0.is_nan() || full.0 <= 0.0 || simple.0 < full.0 {
        return None;
    }
    let f = (simple.0 - full.0) / d1 / (full.0 / d2);
    let p = exodus_fit::special::inc_beta_reg(d2 / 2.0, d1 / 2.0, d2 / (d2 + d1 * f));
    Some((f, p))
}

/// The line comparing a fit with the one before the model was switched.
pub fn comparison(rec: &FitRecord) -> Option<String> {
    let prev = rec.previous.as_ref()?;
    let o = rec.outcome()?;
    let (aic, bic) = criteria(o)?;
    if prev.rows != rec.rows || prev.weights != rec.spec.weights {
        return None;
    }
    let sig = |v: f64| crate::numfmt::sig(v, 3);
    let mut s = format!(
        "Against {}: \u{394}AIC {}, \u{394}BIC {} (negative favours this model)",
        prev.name,
        sig(aic - prev.aic),
        sig(bic - prev.bic),
    );
    if let Some((f, p)) = f_test((prev.chi2, prev.dof), (o.chi2, o.dof)) {
        s.push_str(&format!(
            "; F {}, p {} if one model contains the other",
            sig(f),
            sig(p)
        ));
    }
    Some(s + ".")
}

/// The band limits at `x`: `[LCL, UCL, LPL, UPL]`. The confidence band is where the curve
/// lies, `y +- t sqrt(g' C g)`; the prediction band is where a new point lies,
/// `y +- t sqrt(s^2 + g' C g)`, which weights do not define (no noise is known at an `x`
/// without data). In a global fit `C` rests on all plots and `s` on this one, and each band takes
/// its `t` from there. All missing without a covariance.
pub fn band_limits(m: &ModelKind, o: &Outcome, weighted: bool, x: f64) -> [f64; 4] {
    let mut out = [MISSING; 4];
    let Some(c) = &o.covariance else {
        return out;
    };
    if o.error_dof == 0 || !o.std_errors.iter().any(Option::is_some) {
        return out;
    }
    let n = o.params.len();
    let mut g = vec![0.0; n];
    m.jacobian(x, &o.params, &mut g);
    let mut var = 0.0;
    for i in 0..n {
        for j in 0..n {
            if o.std_errors[i].is_some() && o.std_errors[j].is_some() {
                var += g[i] * c.get(i, j) * g[j];
            }
        }
    }
    let y = m.eval(x, &o.params);
    let t = |dof: usize| exodus_fit::special::t_quantile(0.5 + CONFIDENCE / 2.0, dof as f64);
    if !(var >= 0.0 && y.is_finite()) {
        return out;
    }
    let half = t(o.error_dof) * var.sqrt();
    out[0] = y - half;
    out[1] = y + half;
    if !weighted
        && o.dof > 0
        && let Some(s2) = o.reduced_chi2
    {
        let half = t(o.dof) * (s2 + var).sqrt();
        out[2] = y - half;
        out[3] = y + half;
    }
    out
}

/// Rows of a fit as a person reads them: `rows 5 to 17 (13 points)`, `all 23 points`,
/// `9 selected points` when the selection has gaps. `rows` ascending.
pub fn range_text(selected: bool, rows: &[usize]) -> String {
    let n = rows.len();
    let pts = if n == 1 { "point" } else { "points" };
    match (selected, rows.first(), rows.last()) {
        (false, _, _) => format!("all {n} {pts}"),
        (true, Some(a), Some(b)) if b - a + 1 == n => {
            format!("rows {} to {} ({n} {pts})", a + 1, b + 1)
        }
        (true, _, _) => format!("{n} selected {pts}"),
    }
}

/// Every fit of the project, and where their windows are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FitBook {
    pub records: Vec<FitRecord>,
    /// Index of the fit folder among the root folders, once there is one.
    pub folder: Option<usize>,
    pub next_id: u32,
    /// The highest number whose workbook a save wrote: undo does not give it out again, since
    /// the file keeps the workbook.
    pub written: u32,
    /// Workbooks a removed fit leaves behind, each with the reason: something the file holds
    /// needs them (`Viewer::note_linked_books`).
    pub linked: BTreeMap<String, String>,
}

impl FitBook {
    pub fn find(&self, t: &Target) -> Option<usize> {
        self.records.iter().position(|r| r.target == *t)
    }
}

/// A source layer's plots and legend, as a fit leaves them.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerState {
    pub graph: String,
    pub graph_id: WindowId,
    pub layer: usize,
    pub plots: Vec<Plot>,
    pub legend: Option<TextLabel>,
}

/// Everything a fit step can change.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub book: FitBook,
    pub folder: Option<Folder>,
    pub layers: Vec<LayerState>,
    /// Curve workbooks the file holds (outside the fit folder), as they were.
    pub books: Vec<Workbook>,
    /// Workbooks removed fits took with them: those this state holds, to be put back, and
    /// those it lacks.
    pub kept: Vec<crate::fitbook::Removed>,
    pub dropped: Vec<String>,
}

/// One undoable fit step.
#[derive(Clone, Debug, PartialEq)]
pub struct Swap {
    /// What the step did (the crash journal keeps the step as that action).
    pub act: Act,
    pub before: State,
    pub after: State,
}

/// The kind of a fit step.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// The fit of one plot was made, redone or removed.
    One(Target),
    Global(Vec<Target>),
    Batch(Vec<Target>, Box<Spec>),
    /// Several of the above at once, told apart by `before` and `after`.
    Changes,
}

/// One thing to do to get from one state of the fits to another.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Fit(Target, Box<Spec>),
    Remove(Target),
    Global(Vec<Target>, Vec<Spec>, Vec<bool>),
    Batch(Vec<Target>, Box<Spec>),
    /// Takes a results workbook out of the fit folder.
    Drop(String),
}

/// The global fit `record` of `state` belongs to, as an action.
fn global_of(state: &State, group: &Group) -> Option<Action> {
    let specs = group
        .members
        .iter()
        .map(|t| {
            state
                .book
                .find(t)
                .map(|i| state.book.records[i].spec.clone())
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Action::Global(
        group.members.clone(),
        specs,
        group.shared.clone(),
    ))
}

/// The names of the results workbooks in the fit folder of `state`.
fn tables(state: &State) -> Vec<String> {
    let mine = |n: &str| state.book.records.iter().any(|r| r.curve_book == n);
    state
        .folder
        .iter()
        .flat_map(|f| workbooks(f))
        .filter(|b| b.name.starts_with("FitBatch") && !mine(&b.name))
        .map(|b| b.name.clone())
        .collect()
}

/// The actions that do what `act` did to reach `to`.
pub fn actions(act: &Act, from: &State, to: &State) -> Option<Vec<Action>> {
    Some(match act {
        Act::One(t) => vec![match to.book.find(t) {
            Some(i) => Action::Fit(t.clone(), Box::new(to.book.records[i].spec.clone())),
            None => Action::Remove(t.clone()),
        }],
        Act::Global(targets) => {
            let group = targets
                .first()
                .and_then(|t| to.book.find(t))
                .and_then(|i| to.book.records[i].group.as_ref())?;
            vec![global_of(to, group)?]
        }
        Act::Batch(targets, spec) => vec![Action::Batch(targets.clone(), spec.clone())],
        Act::Changes => difference(from, to)?,
    })
}

/// The actions that turn the fits of `from` into those of `to`.
pub fn difference(from: &State, to: &State) -> Option<Vec<Action>> {
    let mut out: Vec<Action> = from
        .book
        .records
        .iter()
        .filter(|r| to.book.find(&r.target).is_none())
        .map(|r| Action::Remove(r.target.clone()))
        .collect();
    let (had, has) = (tables(from), tables(to));
    out.extend(
        had.into_iter()
            .filter(|n| !has.contains(n))
            .map(Action::Drop),
    );
    let mut grouped: Vec<Target> = Vec::new();
    for r in &to.book.records {
        let same = from
            .book
            .find(&r.target)
            .map(|i| &from.book.records[i])
            .is_some_and(|o| o.spec == r.spec && o.group == r.group);
        if same || grouped.contains(&r.target) {
            continue;
        }
        match &r.group {
            Some(g) => {
                grouped.extend(g.members.iter().cloned());
                out.push(global_of(to, g)?);
            }
            None => out.push(Action::Fit(r.target.clone(), Box::new(r.spec.clone()))),
        }
    }
    Some(out)
}

/// Carries out `actions` as one step.
pub fn redo(
    project: &mut Project,
    book: &mut FitBook,
    mut actions: Vec<Action>,
) -> Result<Swap, String> {
    let targets: Vec<Target> = actions
        .iter()
        .flat_map(|a| match a {
            Action::Fit(t, _) | Action::Remove(t) => vec![t.clone()],
            Action::Global(t, ..) | Action::Batch(t, _) => t.clone(),
            Action::Drop(_) => Vec::new(),
        })
        .collect();
    let layers = layers_of(&targets);
    let before = State::capture(project, book, &layers);
    let run = |project: &mut Project, book: &mut FitBook, a: Action| -> Result<Swap, String> {
        match a {
            Action::Fit(t, spec) => apply(project, book, &t, *spec),
            Action::Remove(t) => remove(project, book, &t).ok_or("the fit is not there".into()),
            Action::Global(t, specs, shared) => apply_global(project, book, &t, specs, shared),
            Action::Batch(t, spec) => apply_batch(project, book, &t, &spec).map(|x| x.0),
            Action::Drop(name) => {
                let before = State::capture(project, book, &[]);
                if let Some(f) = book.folder.and_then(|i| project.root.folders.get_mut(i)) {
                    f.windows
                        .retain(|w| !matches!(w, Window::Workbook(b) if b.name == name));
                }
                let after = State::capture(project, book, &[]);
                Ok(Swap {
                    act: Act::Changes,
                    before,
                    after,
                })
            }
        }
    };
    if actions.len() == 1
        && let Some(a) = actions.pop()
    {
        return run(project, book, a);
    }
    let (mut kept, mut dropped) = (Vec::new(), Vec::new());
    for a in actions {
        match run(project, book, a) {
            Ok(s) => {
                kept.extend(s.before.kept);
                dropped.extend(s.after.dropped);
            }
            Err(e) => {
                before.restore(project, book);
                return Err(e);
            }
        }
    }
    let mut after = State::capture(project, book, &layers);
    let mut before = before;
    before.kept = kept;
    after.dropped = dropped;
    Ok(Swap {
        act: Act::Changes,
        before,
        after,
    })
}

/// Whether graph `g` is the one named by `id` (or, without an id, by `name`).
fn is_graph(g: &Graph, id: WindowId, name: &str) -> bool {
    if id.is_none() {
        g.name == name
    } else {
        g.id == id
    }
}

fn graph_mut<'a>(f: &'a mut Folder, id: WindowId, name: &str) -> Option<&'a mut Graph> {
    for w in &mut f.windows {
        if let Window::Graph(g) = w
            && is_graph(g, id, name)
        {
            return Some(g);
        }
    }
    f.folders.iter_mut().find_map(|s| graph_mut(s, id, name))
}

fn graph_ref<'a>(f: &'a Folder, id: WindowId, name: &str) -> Option<&'a Graph> {
    for w in &f.windows {
        if let Window::Graph(g) = w
            && is_graph(g, id, name)
        {
            return Some(g);
        }
    }
    f.folders.iter().find_map(|s| graph_ref(s, id, name))
}

/// The first graph named `name`.
#[cfg(test)]
pub fn find_graph<'a>(project: &'a Project, name: &str) -> Option<&'a Graph> {
    graph_ref(&project.root, WindowId::NONE, name)
}

/// The graph a fit target names.
pub fn target_graph<'a>(project: &'a Project, t: &Target) -> Option<&'a Graph> {
    graph_ref(&project.root, t.graph_id, &t.graph)
}

/// The plot a fit target names.
pub fn target_plot<'a>(project: &'a Project, t: &Target) -> Option<&'a Plot> {
    target_graph(project, t)?
        .layers
        .get(t.layer)?
        .plots
        .get(t.plot)
}

/// Every workbook of `f` and below.
pub fn workbooks(f: &Folder) -> Vec<&Workbook> {
    let mut out: Vec<&Workbook> = f
        .windows
        .iter()
        .filter_map(|w| match w {
            Window::Workbook(b) => Some(b),
            _ => None,
        })
        .collect();
    out.extend(f.folders.iter().flat_map(workbooks));
    out
}

fn book_mut<'a>(f: &'a mut Folder, name: &str) -> Option<&'a mut Workbook> {
    for w in &mut f.windows {
        if let Window::Workbook(b) = w
            && b.name == name
        {
            return Some(b);
        }
    }
    f.folders.iter_mut().find_map(|s| book_mut(s, name))
}

/// The curve workbooks of `book` that the fit folder does not hold.
fn file_books(project: &Project, book: &FitBook) -> Vec<Workbook> {
    let own: BTreeSet<&str> = book
        .folder
        .and_then(|i| project.root.folders.get(i))
        .map(|f| workbooks(f).iter().map(|b| b.name.as_str()).collect())
        .unwrap_or_default();
    workbooks(&project.root)
        .into_iter()
        .filter(|b| !own.contains(b.name.as_str()))
        .filter(|b| book.records.iter().any(|r| r.curve_book == b.name))
        .cloned()
        .collect()
}

impl State {
    /// The snapshot of `book`, its folder and the layers `layers` (graph id and name, layer
    /// index).
    pub fn capture(
        project: &Project,
        book: &FitBook,
        layers: &[(WindowId, String, usize)],
    ) -> State {
        let folder = book
            .folder
            .and_then(|i| project.root.folders.get(i))
            .cloned();
        let layers = layers
            .iter()
            .filter_map(|(id, g, li)| {
                let l = graph_ref(&project.root, *id, g)?.layers.get(*li)?;
                Some(LayerState {
                    graph: g.clone(),
                    graph_id: *id,
                    layer: *li,
                    plots: l.plots.clone(),
                    legend: l.legend.clone(),
                })
            })
            .collect();
        State {
            book: book.clone(),
            folder,
            layers,
            books: file_books(project, book),
            kept: Vec::new(),
            dropped: Vec::new(),
        }
    }

    /// Puts the project and `book` back to this snapshot.
    pub fn restore(&self, project: &mut Project, book: &mut FitBook) {
        let current = book.folder;
        let written = book.written;
        *book = self.book.clone();
        book.written = written;
        book.next_id = book.next_id.max(written);
        match (&self.folder, self.book.folder) {
            (Some(f), Some(i)) => {
                if i < project.root.folders.len() {
                    project.root.folders[i] = f.clone();
                } else {
                    project.root.folders.push(f.clone());
                }
            }
            _ => {
                if let Some(i) = current
                    && i < project.root.folders.len()
                {
                    project.root.folders.remove(i);
                }
            }
        }
        crate::fitbook::restore(project, &self.dropped, &self.kept);
        for b in &self.books {
            if let Some(now) = book_mut(&mut project.root, &b.name) {
                *now = b.clone();
            }
        }
        for ls in &self.layers {
            if let Some(l) = graph_mut(&mut project.root, ls.graph_id, &ls.graph)
                .and_then(|g| g.layers.get_mut(ls.layer))
            {
                l.plots = ls.plots.clone();
                l.legend = ls.legend.clone();
            }
        }
    }
}

fn names_in(f: &Folder, out: &mut BTreeSet<String>) {
    for w in &f.windows {
        out.insert(match w {
            Window::Workbook(b) => b.name.clone(),
            Window::Matrix(m) => m.name.clone(),
            Window::Graph(g) => g.name.clone(),
            Window::Note(n) => n.name.clone(),
        });
    }
    for s in &f.folders {
        names_in(s, out);
    }
}

/// `base`, or `base 2`, `base 3`, ... whichever no window of the project has.
fn unique(project: &Project, base: &str) -> String {
    let mut taken = BTreeSet::new();
    names_in(&project.root, &mut taken);
    if !taken.contains(base) {
        return base.to_string();
    }
    (2..)
        .map(|k| format!("{base} {k}"))
        .find(|n| !taken.contains(n))
        .expect("an unused name exists")
}

/// `base1`, `base2`, ...: the first name no window has. A workbook the file can take has
/// letters and digits only.
fn numbered(project: &Project, base: &str, from: u32) -> String {
    let mut taken = BTreeSet::new();
    names_in(&project.root, &mut taken);
    (from..)
        .map(|k| format!("{base}{k}"))
        .find(|n| !taken.iter().any(|t| t.eq_ignore_ascii_case(n)))
        .expect("an unused name exists")
}

fn column(name: &str, long: &str, units: &str, d: Designation, v: Vec<f64>) -> Column {
    Column {
        name: name.into(),
        long_name: long.into(),
        units: units.into(),
        designation: d,
        data: ColumnData::Numeric(v),
        ..Column::default()
    }
}

pub fn source_of(project: &Project, plot: &Plot) -> Source {
    let mut s = Source {
        book: plot.y.book.clone(),
        book_id: plot.y.book_id,
        sheet: plot.y.sheet.clone(),
        y_name: plot.y.column.clone(),
        x_name: plot.x.as_ref().map_or("row".into(), |r| r.column.clone()),
        sigma_name: plot.y_error.as_ref().map(|r| r.column.clone()),
        ..Source::default()
    };
    let data = ProjectData::from_project(project);
    s.y_units = data.units(&plot.y).unwrap_or_default();
    s.x_units = plot
        .x
        .as_ref()
        .and_then(|r| data.units(r))
        .unwrap_or_default();
    s
}

/// `n` x values across `[a, b]`, spaced evenly on the axis's scale.
fn sample(a: f64, b: f64, scale: Scale, n: usize) -> Vec<f64> {
    let log = matches!(scale, Scale::Log10 | Scale::Ln | Scale::Log2) && a > 0.0 && b > 0.0;
    (0..n)
        .map(|i| {
            let t = i as f64 / (n - 1) as f64;
            if log {
                (a.ln() + t * (b.ln() - a.ln())).exp()
            } else {
                a + t * (b - a)
            }
        })
        .collect()
}

/// A symmetric residual range: the largest residual plus a tenth, up to 1, 2 or 5 times a
/// power of ten.
pub fn residual_range(r: &[f64]) -> f64 {
    let m = r.iter().fold(0.0_f64, |a, v| a.max(v.abs())) * 1.1;
    if !(m.is_finite() && m > 0.0) {
        return 1.0;
    }
    let p = 10f64.powi(m.log10().floor() as i32);
    [1.0, 2.0, 5.0, 10.0]
        .iter()
        .map(|k| k * p)
        .find(|v| *v >= m)
        .unwrap_or(10.0 * p)
}

/// Whether `g` is the residual graph of a fit, as [`install`] makes it.
pub fn is_residual_graph(g: &Graph) -> bool {
    let first = g.layers.first().and_then(|l| l.plots.first());
    g.name.starts_with("Residuals")
        && first.is_some_and(|p| {
            p.name == "Zero" && p.function.as_ref().is_some_and(|f| f.formula == "0")
        })
}

/// The layers of `targets` for a snapshot, each once.
fn layers_of(targets: &[Target]) -> Vec<(WindowId, String, usize)> {
    let mut out: Vec<(WindowId, String, usize)> = Vec::new();
    for t in targets {
        let k = (t.graph_id, t.graph.clone(), t.layer);
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// The points a fit of `plot` with `spec` uses.
pub fn spec_points(project: &Project, plot: &Plot, spec: &Spec) -> Result<Points, String> {
    points(
        project,
        plot,
        spec.rows.as_ref(),
        spec.weights,
        spec.x_range,
    )
}

/// Puts `spec` and `result` into the record of `target`, a new one the first time.
fn record(
    project: &Project,
    book: &mut FitBook,
    target: &Target,
    plot: &Plot,
    spec: Spec,
    result: Result<Outcome, String>,
    rows: Vec<usize>,
) -> usize {
    let source = source_of(project, plot);
    let idx = match book.find(target) {
        Some(i) => i,
        None => {
            book.next_id += 1;
            let curve_book = numbered(project, "FitCurve", book.next_id);
            book.records.push(FitRecord {
                id: book.next_id,
                target: target.clone(),
                spec: spec.clone(),
                result: result.clone(),
                rows: rows.clone(),
                source: source.clone(),
                curve_book,
                residual_graph: unique(project, "Residuals"),
                report: unique(project, "Fit report"),
                previous: None,
                group: None,
                note: None,
            });
            book.records.len() - 1
        }
    };
    let previous = compared(&book.records[idx]);
    let rec = &mut book.records[idx];
    if rec.spec.model != spec.model {
        rec.previous = previous;
    }
    rec.spec = spec;
    rec.result = result;
    rec.rows = rows;
    rec.source = source;
    rec.note = None;
    idx
}

/// Fits `target` with `spec` and leaves the result in the project: creates the fit's windows
/// the first time, updates them on a refit. Returns the swap to record, or why nothing was
/// done (no such plot, or a first fit that cannot even be attempted).
pub fn apply(
    project: &mut Project,
    book: &mut FitBook,
    target: &Target,
    spec: Spec,
) -> Result<Swap, String> {
    let layers = layers_of(std::slice::from_ref(target));
    let before = State::capture(project, book, &layers);
    let plot = target_plot(project, target)
        .ok_or("The plot is no longer there")?
        .clone();
    let pts = spec_points(project, &plot, &spec);
    let result = pts
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|p| run(&spec, p));
    if book.find(target).is_none()
        && let Err(e) = &result
    {
        return Err(e.clone());
    }
    let rows = pts.as_ref().map(|p| p.rows.clone()).unwrap_or_default();
    let idx = record(project, book, target, &plot, spec, result, rows);
    // A fit changed on its own leaves its global fit.
    if let Some(g) = book.records[idx].group.take() {
        for r in &mut book.records {
            if g.members.contains(&r.target) {
                r.group = None;
            }
        }
    }
    install(project, book, idx, pts.as_ref().ok(), false);
    let after = State::capture(project, book, &layers);
    Ok(Swap {
        act: Act::One(target.clone()),
        before,
        after,
    })
}

/// The results of one global fit of `specs` (one model, one set of options; the starts may
/// differ), with the parameters marked in `shared` common to every plot.
pub fn run_global(specs: &[Spec], pts: &[Points], shared: &[bool]) -> Result<Vec<Outcome>, String> {
    let spec = &specs[0];
    let m = &spec.model;
    let n = m.n_params();
    let is_shared = |k: usize| shared.get(k).copied().unwrap_or(false);
    let locked = |k: usize| spec.locked.get(k).copied().unwrap_or(false);
    // Where each plot's parameters sit in the joint list: shared ones once.
    let mut maps: Vec<Vec<usize>> = Vec::new();
    let mut params: Vec<Param> = Vec::new();
    let mut shared_at: Vec<Option<usize>> = vec![None; n];
    let mut starts: Vec<Vec<f64>> = Vec::new();
    for (d, (s, p)) in specs.iter().zip(pts).enumerate() {
        if let Some(why) = m.refuses(&p.x) {
            return Err(why);
        }
        let start = match (&s.starts, m.guess(&p.x, &p.y)) {
            (Some(v), _) if v.len() == n => v.clone(),
            (_, Ok(g)) => g,
            (_, Err(e)) => return Err(format!("No start values for plot {}: {e}", d + 1)),
        };
        if let Some(why) = non_finite_start(m, p, &start) {
            return Err(why);
        }
        let mut map = Vec::new();
        for k in 0..n {
            if let Some(g) = shared_at[k] {
                map.push(g);
                continue;
            }
            let (lo, hi) = spec.bounds.get(k).copied().unwrap_or((None, None));
            let (lo, hi) = (lo.unwrap_or(lowest(m, k)), hi.unwrap_or(f64::INFINITY));
            if lo > hi {
                return Err(format!(
                    "The lower bound of {} is above its upper bound",
                    m.params()[k].0
                ));
            }
            map.push(params.len());
            if is_shared(k) {
                shared_at[k] = Some(params.len());
            }
            params.push(if locked(k) {
                Param::fixed(start[k])
            } else {
                Param::bounded(start[k].clamp(lo, hi), lo, hi)
            });
        }
        starts.push(map.iter().map(|&g| params[g].init).collect());
        maps.push(map);
    }
    let total: usize = pts.iter().map(|p| p.x.len()).sum();
    let free = params.iter().filter(|p| !p.fixed).count();
    if free > total {
        return Err(underdetermined(free, total));
    }
    let model = FitModel(m);
    let mut sets = Vec::new();
    for (p, map) in pts.iter().zip(&maps) {
        sets.push(GlobalDataset {
            model: &model,
            data: Data::new(p.x.clone(), p.y.clone()),
            weighting: weighting(spec.weights, p)?,
            param_map: map.clone(),
        });
    }
    let g = fit_global(&sets, &params, &settings()).map_err(|e| fit_error_text(&e))?;
    let r = &g.fit;
    let mut out = Vec::new();
    let mut offset = 0;
    for (d, (p, map)) in pts.iter().zip(&maps).enumerate() {
        let pick = |v: &[Option<f64>]| map.iter().map(|&i| v[i]).collect::<Vec<_>>();
        let sub = |c: &Matrix| Matrix {
            n_rows: n,
            n_cols: n,
            data: map
                .iter()
                .flat_map(|&i| map.iter().map(move |&j| c.get(i, j)))
                .collect(),
        };
        let stats = &g.datasets[d];
        // This plot's own degrees of freedom: its points less the parameters it uses.
        let used = map.iter().filter(|&&i| !params[i].fixed).count();
        let dof = stats.n_obs.saturating_sub(used);
        let report = FitReport {
            params: map.iter().map(|&i| r.params[i]).collect(),
            state: map.iter().map(|&i| r.state[i]).collect(),
            std_errors: pick(&r.std_errors),
            covariance: r.covariance.as_ref().map(sub),
            correlation: r.correlation.as_ref().map(sub),
            t_values: pick(&r.t_values),
            p_values: pick(&r.p_values),
            conf_int: map.iter().map(|&i| r.conf_int[i]).collect(),
            n_obs: stats.n_obs,
            chi2: stats.chi2,
            rss: stats.rss,
            r_squared: stats.r_squared,
            adj_r_squared: stats
                .r_squared
                .filter(|_| dof > 0 && stats.n_obs > 1)
                .map(|r| 1.0 - (1.0 - r) * (stats.n_obs - 1) as f64 / dof as f64),
            dof,
            reduced_chi2: (dof > 0).then_some(stats.chi2 / dof as f64),
            residuals: r.residuals[offset..offset + stats.n_obs].to_vec(),
            ..r.clone()
        };
        offset += stats.n_obs;
        let fixed = (0..n).map(locked).collect();
        let mut o = from_report(
            report,
            starts[d].clone(),
            fixed,
            spec.weights != Weights::None,
        );
        o.error_dof = r.dof;
        o.x_extent = XExtent::of(&p.x);
        o.masked = p.masked;
        o.poor = poor_reasons(m, &o);
        out.push(o);
    }
    Ok(out)
}

/// Fits every target with one model, `shared` parameters common to all. One undoable step.
pub fn apply_global(
    project: &mut Project,
    book: &mut FitBook,
    targets: &[Target],
    specs: Vec<Spec>,
    shared: Vec<bool>,
) -> Result<Swap, String> {
    let layers = layers_of(targets);
    let before = State::capture(project, book, &layers);
    let mut plots = Vec::new();
    let mut pts = Vec::new();
    for (t, s) in targets.iter().zip(&specs) {
        let plot = target_plot(project, t)
            .ok_or("The plot is no longer there")?
            .clone();
        pts.push(spec_points(project, &plot, s).map_err(|e| format!("{}: {e}", plot.y.column))?);
        plots.push(plot);
    }
    let outcomes = run_global(&specs, &pts, &shared)?;
    let group = Group {
        members: targets.to_vec(),
        shared,
    };
    for (k, (o, spec)) in outcomes.into_iter().zip(specs).enumerate() {
        let idx = record(
            project,
            book,
            &targets[k],
            &plots[k],
            spec,
            Ok(o),
            pts[k].rows.clone(),
        );
        book.records[idx].group = Some(group.clone());
        install(project, book, idx, Some(&pts[k]), false);
    }
    let after = State::capture(project, book, &layers);
    Ok(Swap {
        act: Act::Global(targets.to_vec()),
        before,
        after,
    })
}

/// Fits each target on its own with `spec` and collects the results in one new workbook.
/// Returns the swap and the workbook's name. One undoable step.
pub fn apply_batch(
    project: &mut Project,
    book: &mut FitBook,
    targets: &[Target],
    spec: &Spec,
) -> Result<(Swap, String), String> {
    let layers = layers_of(targets);
    let before = State::capture(project, book, &layers);
    let mut names = Vec::new();
    let mut results = Vec::new();
    for t in targets {
        let y = target_plot(project, t).map(|p| p.y.column.clone());
        names.push(y.unwrap_or_default());
        let r = apply(project, book, t, spec.clone());
        results.push(match r {
            Ok(_) => book
                .find(t)
                .map(|i| book.records[i].result.clone())
                .unwrap_or_else(|| Err("not fitted".into())),
            Err(e) => Err(e),
        });
    }
    if results.iter().all(Result::is_err) {
        let why = results
            .into_iter()
            .find_map(Result::err)
            .unwrap_or_default();
        before.restore(project, book);
        return Err(why);
    }
    let name = numbered(project, "FitBatch", 1);
    let cell = |v: Option<f64>| v.unwrap_or(MISSING);
    let usable = |r: &Result<Outcome, String>| r.clone().ok().filter(|o| o.status.usable());
    let text = |v: Vec<String>, name: &str, d: Designation| Column {
        name: name.into(),
        long_name: name.into(),
        designation: d,
        data: ColumnData::Text(v),
        ..Column::default()
    };
    let mut columns = vec![text(names, "Plot", Designation::X)];
    for (k, (pname, _)) in spec.model.params().iter().enumerate() {
        let values = results
            .iter()
            .map(|r| cell(usable(r).map(|o| o.params[k])))
            .collect();
        let errors = results
            .iter()
            .map(|r| cell(usable(r).and_then(|o| o.std_errors[k])))
            .collect();
        columns.push(column(
            &format!("P{}", k + 1),
            pname,
            "",
            Designation::Y,
            values,
        ));
        columns.push(column(
            &format!("E{}", k + 1),
            &format!("{pname} error"),
            "",
            Designation::YError,
            errors,
        ));
    }
    let stat = |f: &dyn Fn(&Outcome) -> Option<f64>| -> Vec<f64> {
        results
            .iter()
            .map(|r| cell(usable(r).and_then(|o| f(&o))))
            .collect()
    };
    columns.push(column(
        "N",
        "N",
        "",
        Designation::Y,
        stat(&|o| Some(o.n_obs as f64)),
    ));
    columns.push(column(
        "RedChiSq",
        "Reduced chi-square",
        "",
        Designation::Y,
        stat(&|o| o.reduced_chi2),
    ));
    columns.push(column(
        "AdjR2",
        "Adjusted R-squared",
        "",
        Designation::Y,
        stat(&|o| o.adj_r_squared),
    ));
    let status = results
        .iter()
        .map(|r| match r {
            Ok(o) if o.status.usable() => "ok".to_string(),
            _ => "failed".to_string(),
        })
        .collect();
    columns.push(text(status, "Status", Designation::Y));
    let table = Workbook {
        id: project.next_window_id(),
        name: name.clone(),
        label: format!("{} fits", spec.model.name()),
        sheets: vec![Worksheet {
            name: "Results".into(),
            columns,
        }],
    };
    let fi = fit_folder(project, book);
    project.root.folders[fi]
        .windows
        .push(Window::Workbook(table));
    let after = State::capture(project, book, &layers);
    let act = Act::Batch(targets.to_vec(), Box::new(spec.clone()));
    Ok((Swap { act, before, after }, name))
}

/// The fit folder, appended once at the end of the project.
fn fit_folder(project: &mut Project, book: &mut FitBook) -> usize {
    match book.folder {
        Some(i) if i < project.root.folders.len() => i,
        _ => {
            project.root.folders.push(Folder {
                name: "Fits".into(),
                ..Folder::default()
            });
            let i = project.root.folders.len() - 1;
            book.folder = Some(i);
            i
        }
    }
}

/// Builds what record `idx` shows: its workbook, its curve and bands in the source layer, the
/// residual graph and the report. `restoring` a fit read from a file keeps the file's
/// workbook and graph as they are and makes only the residual graph and the report.
pub fn install(
    project: &mut Project,
    book: &mut FitBook,
    idx: usize,
    pts: Option<&Points>,
    restoring: bool,
) {
    let rec = book.records[idx].clone();
    let Some(plot) = target_plot(project, &rec.target).cloned() else {
        return;
    };
    let Some(graph) = target_graph(project, &rec.target) else {
        return;
    };
    let layer = graph.layers[rec.target.layer].clone();
    let (page_w, page_h) = (graph.width, graph.height);
    let usable = rec.outcome().filter(|o| o.status.usable());
    let fi = fit_folder(project, book);

    // Curve, band and residual data. A fit that is not a result has none.
    let src_len = pts_len(project, &plot);
    let mut curve_cols: Vec<Vec<f64>> = vec![Vec::new(); 6];
    let mut rx = Vec::new();
    let mut rr = Vec::new();
    if let (Some(o), Some(p)) = (usable, pts) {
        let lo = p.x.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = p.x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        for x in sample(lo, hi, layer.x.scale, CURVE_POINTS) {
            let y = rec.spec.model.eval(x, &o.params);
            let b = band_limits(&rec.spec.model, o, o.weighted, x);
            for (c, v) in curve_cols.iter_mut().zip([x, y, b[0], b[1], b[2], b[3]]) {
                c.push(if v.is_finite() { v } else { MISSING });
            }
        }
        rx = vec![MISSING; src_len];
        rr = vec![MISSING; src_len];
        for (k, &row) in p.rows.iter().enumerate() {
            if row < src_len {
                rx[row] = p.x[k];
                rr[row] = o.residuals[k];
            }
        }
    }
    let fit_name = format!("{} fit", rec.spec.model.name());
    // The fit's windows keep their ids on a refit; the first fit gives them new ones.
    let ids = {
        let next = project.next_window_id().0;
        let mut fresh = (next..).map(WindowId);
        let windows = project.root.all_windows();
        let mut id = |f: &dyn Fn(&Window) -> bool| {
            windows
                .iter()
                .find(|w| f(w))
                .map(|w| w.id())
                .unwrap_or_else(|| fresh.next().expect("ids"))
        };
        [
            id(&|w| matches!(w, Window::Workbook(b) if b.name == rec.curve_book)),
            id(&|w| matches!(w, Window::Graph(g) if g.name == rec.residual_graph)),
            id(&|w| matches!(w, Window::Note(n) if n.name == rec.report)),
        ]
    };
    let mut c = curve_cols.into_iter();
    let mut next = || c.next().unwrap_or_default();
    let curve_x = next();
    let curve_y = next();
    let mut curve = vec![
        column(
            "X",
            &rec.source.x_name,
            &rec.source.x_units,
            Designation::X,
            curve_x,
        ),
        column(
            "Fit",
            &fit_name,
            &rec.source.y_units,
            Designation::Y,
            curve_y,
        ),
    ];
    for (name, long) in [
        ("LCL", "Lower 95 % confidence"),
        ("UCL", "Upper 95 % confidence"),
        ("LPL", "Lower 95 % prediction"),
        ("UPL", "Upper 95 % prediction"),
    ] {
        curve.push(column(
            name,
            long,
            &rec.source.y_units,
            Designation::Y,
            next(),
        ));
    }
    let sheets = vec![
        crate::fitsave::parameters(&rec),
        Worksheet {
            name: "Curve".into(),
            columns: curve,
        },
        Worksheet {
            name: "Residuals".into(),
            columns: vec![
                column(
                    "X",
                    &rec.source.x_name,
                    &rec.source.x_units,
                    Designation::X,
                    rx,
                ),
                column(
                    "Residual",
                    "Residual",
                    &rec.source.y_units,
                    Designation::Y,
                    rr.clone(),
                ),
            ],
        },
    ];
    let rref = |col: &str, sheet: &str| ColumnRef {
        book: rec.curve_book.clone(),
        book_id: ids[0],
        sheet: sheet.into(),
        column: col.into(),
    };
    let r_lim = residual_range(
        &rr.iter()
            .copied()
            .filter(|v| !is_missing(*v))
            .collect::<Vec<_>>(),
    );

    let label = format!("{fit_name} of {}", rec.source.y_name);
    let in_folder = workbooks(&project.root.folders[fi])
        .iter()
        .any(|b| b.name == rec.curve_book);
    let in_file = !in_folder
        && workbooks(&project.root)
            .iter()
            .any(|b| b.name == rec.curve_book);
    if restoring {
    } else if in_file {
        if let Some(b) = book_mut(&mut project.root, &rec.curve_book) {
            b.label = label;
            b.sheets = sheets;
        }
    } else {
        let folder = &mut project.root.folders[fi];
        let at = folder
            .windows
            .iter()
            .position(|w| matches!(w, Window::Workbook(b) if b.name == rec.curve_book));
        // A fit without a result writes no workbook.
        let wb = usable.map(|_| {
            Window::Workbook(Workbook {
                id: ids[0],
                name: rec.curve_book.clone(),
                label,
                sheets,
            })
        });
        match (at, wb) {
            (Some(i), Some(wb)) => folder.windows[i] = wb,
            (Some(i), None) => {
                folder.windows.remove(i);
            }
            (None, Some(wb)) => folder.windows.push(wb),
            (None, None) => {}
        }
    }

    let folder = &mut project.root.folders[fi];
    let mut kept_x: Option<Axis> = None;
    folder.windows.retain(|w| match w {
        Window::Note(n) => n.name != rec.report,
        Window::Graph(g) if g.name == rec.residual_graph => {
            // A refit keeps the residual graph's X axis as the user left it.
            kept_x = g.layers.first().map(|l| l.x.clone());
            false
        }
        _ => true,
    });
    let symbol = match plot.style.symbol {
        Symbol::None => Symbol::Circle,
        s => s,
    };
    let (span_lo, span_hi) = wide(&layer.x);
    let mut plots = vec![Plot {
        name: "Zero".into(),
        kind: PlotKind::Line,
        function: Some(FunctionCurve {
            formula: "0".into(),
            x: vec![span_lo, span_hi],
            y: vec![0.0, 0.0],
        }),
        style: PlotStyle {
            color: Rgba(0x8A, 0x8A, 0x84, 255),
            line_width: 0.75,
            symbol: Symbol::None,
            ..PlotStyle::default()
        },
        ..Plot::default()
    }];
    if usable.is_some() {
        plots.push(Plot {
            name: format!("{}_Residual@3", rec.curve_book),
            kind: PlotKind::Scatter,
            x: Some(rref("X", "Residuals")),
            y: rref("Residual", "Residuals"),
            style: PlotStyle {
                color: Rgba(0x1B, 0x1B, 0x19, 255),
                symbol,
                // 3 pt radius at 100 %: the source's own size is often a dot.
                symbol_size: RESIDUAL_SYMBOL_SIZE,
                ..PlotStyle::default()
            },
            ..Plot::default()
        });
    }
    folder.windows.push(Window::Graph(Graph {
        id: ids[1],
        name: rec.residual_graph.clone(),
        label: format!("Residuals of {}", rec.source.y_name),
        width: page_w,
        height: page_h,
        layers: vec![Layer {
            right_y: None,
            exchanged: false,
            link: None,
            space: None,
            frame: residual_frame(layer.frame, &layer.y, r_lim),
            // A fresh residual graph labels both axes, whatever the source layer hides (the
            // second layer of a double-Y graph hides its labels, for one).
            x: kept_x.unwrap_or_else(|| Axis {
                tick_labels_hidden: false,
                ..layer.x.clone()
            }),
            y: Axis {
                tick_labels_hidden: false,
                // Beside the tick labels: an offset stored for a layer without them would
                // put the title on top of them.
                title_offset: None,
                from: -r_lim,
                to: r_lim,
                scale: Scale::Linear,
                factor: None,
                major_step: None,
                breaks: Vec::new(),
                title: if rec.source.y_units.is_empty() {
                    "Residual".into()
                } else {
                    format!("Residual ({})", rec.source.y_units)
                },
                ..layer.y.clone()
            },
            plots,
            texts: Vec::new(),
            legend: None,
            shapes: Vec::new(),
            color_scale: None,
            pictures: Vec::new(),
            tables: Vec::new(),
            polar: None,
        }],
        layout: None,
    }));
    folder.windows.push(Window::Note(Note {
        id: ids[2],
        name: rec.report.clone(),
        text: report_text(&rec),
    }));
    if restoring {
        return;
    }

    // The fitted curve and its bands in the source layer, only while the fit is a result.
    let mut wanted: Vec<(&str, f64, Vec<f64>)> = Vec::new();
    if usable.is_some() {
        // A prediction band is in Origin's "Dash", which the file stores by number.
        let dash = crate::plotstyle::dash_for(1, 0.75);
        wanted.push(("Fit", 1.5, Vec::new()));
        if rec.spec.bands.0 {
            wanted.push(("LCL", 0.75, Vec::new()));
            wanted.push(("UCL", 0.75, Vec::new()));
        }
        if rec.spec.bands.1 && rec.spec.weights == Weights::None {
            wanted.push(("LPL", 0.75, dash.clone()));
            wanted.push(("UPL", 0.75, dash));
        }
    }
    if let Some(l) = graph_mut(&mut project.root, rec.target.graph_id, &rec.target.graph)
        .and_then(|g| g.layers.get_mut(rec.target.layer))
    {
        let gone: Vec<usize> = l
            .plots
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.y.book == rec.curve_book && !wanted.iter().any(|w| w.0 == p.y.column)
            })
            .map(|(i, _)| i)
            .collect();
        for &i in gone.iter().rev() {
            l.plots.remove(i);
            if let Some(lg) = l.legend.as_mut() {
                lg.text = legend_without(&lg.text, i + 1);
            }
        }
        for (col, width, dash) in wanted {
            if l.plots
                .iter()
                .any(|p| p.y.book == rec.curve_book && p.y.column == col)
            {
                continue;
            }
            l.plots.push(Plot {
                // The dataset's name, as the file will give it: book, column, sheet 2.
                name: format!("{}_{col}@2", rec.curve_book),
                kind: PlotKind::Line,
                x: Some(rref("X", "Curve")),
                y: rref(col, "Curve"),
                y_offset: plot.y_offset,
                x_offset: plot.x_offset,
                y_factor: plot.y_factor,
                // It has an x column, so no sampling interval.
                x_sampling: None,
                style: PlotStyle {
                    color: FIT_COLOR,
                    line_width: width,
                    symbol: Symbol::None,
                    dash,
                    ..PlotStyle::default()
                },
                ..Plot::default()
            });
            let k = l.plots.len();
            if col == "Fit"
                && let Some(lg) = l.legend.as_mut()
                && !lg.text.trim().is_empty()
            {
                lg.text = format!("{}\n\\l({k}) %({k})", lg.text.trim_end());
            }
        }
    }
}

/// Removes fit `target`: its curve and bands, its windows, its record. A workbook the file
/// already holds stays in it. One undoable step.
pub fn remove(project: &mut Project, book: &mut FitBook, target: &Target) -> Option<Swap> {
    let idx = book.find(target)?;
    let layers = layers_of(std::slice::from_ref(target));
    let mut before = State::capture(project, book, &layers);
    let rec = book.records.remove(idx);
    for r in &mut book.records {
        if let Some(g) = &mut r.group {
            g.members.retain(|m| m != target);
            if g.members.len() < 2 {
                r.group = None;
            }
        }
    }
    if let Some(l) = graph_mut(&mut project.root, target.graph_id, &target.graph)
        .and_then(|g| g.layers.get_mut(target.layer))
    {
        while let Some(i) = l.plots.iter().position(|p| p.y.book == rec.curve_book) {
            l.plots.remove(i);
            if let Some(lg) = l.legend.as_mut() {
                lg.text = legend_without(&lg.text, i + 1);
            }
        }
    }
    if let Some(fi) = book.folder
        && let Some(f) = project.root.folders.get_mut(fi)
    {
        f.windows.retain(|w| match w {
            Window::Graph(g) => g.name != rec.residual_graph,
            Window::Note(n) => n.name != rec.report,
            _ => true,
        });
    }
    // The workbook goes too, wherever it is, unless something else needs it.
    let removed = crate::fitbook::take(project, &rec.curve_book, &book.linked);
    let mut after = State::capture(project, book, &layers);
    if let Some(r) = removed {
        after.dropped.push(r.book.name.clone());
        before.kept.push(r);
    }
    Some(Swap {
        act: Act::One(target.clone()),
        before,
        after,
    })
}

/// The legend text without the line of plot `k` (counted from 1); later plots move up one.
fn legend_without(text: &str, k: usize) -> String {
    let own = format!("\\l({k})");
    let lines: Vec<&str> = text.split('\n').filter(|l| !l.contains(&own)).collect();
    let mut out = lines.join("\n");
    // Plots after the removed one are one lower now.
    for j in (k + 1)..(k + 64) {
        for (a, b) in [("\\l(", "\\l("), ("%(", "%(")] {
            out = out.replace(&format!("{a}{j})"), &format!("{b}{})", j - 1));
        }
    }
    out
}

fn pts_len(project: &Project, plot: &Plot) -> usize {
    ProjectData::from_project(project)
        .values(&plot.y)
        .map_or(0, |v| v.len())
}

/// The source layer's frame, its left edge moved in far enough for the residual axis's tick
/// labels and title (a source that hides its Y labels leaves no room for them). The right
/// edge stays, so the plot area still lines up with the source's on the right.
fn residual_frame(frame: Rect, y: &Axis, r_lim: f64) -> Rect {
    if y.side == exodus_model::AxisSide::Right {
        return frame;
    }
    let size = |v: f64, d: f64| if v > 0.0 && v.is_finite() { v } else { d };
    // The longest label is the negative end, e.g. "-20" or "-0.5"; digits are about 0.6 em.
    let chars = format!("{}", -r_lim).chars().count() as f64;
    let labels = chars * 0.6 * size(y.label_size, 10.0);
    // Tick, gaps, labels, title line, and a little air at the page edge.
    let room = 5.0 + 3.0 + labels + 5.0 + 1.2 * size(y.title_size, 12.0) + 4.0;
    if frame.x >= room || frame.width <= room - frame.x {
        return frame;
    }
    let shift = room - frame.x;
    Rect {
        x: room,
        width: frame.width - shift,
        ..frame
    }
}

/// Symbol diameter of the residual points in points.
const RESIDUAL_SYMBOL_SIZE: f64 = 6.0;

/// Ends for the zero line of the residuals: well past the axis range either way.
fn wide(a: &Axis) -> (f64, f64) {
    let (lo, hi) = (a.from.min(a.to), a.from.max(a.to));
    if matches!(a.scale, Scale::Log10 | Scale::Ln | Scale::Log2) && lo > 0.0 {
        (lo / 1e6, hi * 1e6)
    } else {
        let span = (hi - lo).abs().max(1.0);
        (lo - 100.0 * span, hi + 100.0 * span)
    }
}

/// The report as plain text: what the note holds, so it reads anywhere the note is shown.
pub fn report_text(rec: &FitRecord) -> String {
    use crate::numfmt;
    let mut s = format!(
        "{} fit of {} vs {} ({} / {}), {}\n{}\n",
        rec.spec.model.name(),
        rec.source.y_name,
        rec.source.x_name,
        rec.source.book,
        rec.source.sheet,
        rec.range_text(),
        rec.spec.model.formula()
    );
    let o = match &rec.result {
        Err(e) => {
            s.push_str(&format!("Not fitted: {e}\n"));
            return s;
        }
        Ok(o) => o,
    };
    s.push_str(&o.status.explain(settings().max_iterations));
    s.push('\n');
    if !o.status.usable() {
        s.push_str("No parameter values: the fit is not a result. Start values were:\n");
        for ((name, _), v) in rec.spec.model.params().iter().zip(&o.starts) {
            s.push_str(&format!("  {name} start {}\n", numfmt::full(*v)));
        }
        return s;
    }
    for (k, (name, _)) in rec.spec.model.params().iter().enumerate() {
        let (v, e) = numfmt::with_error(o.params[k], o.std_errors[k]);
        let tail = if o.fixed[k] {
            " (locked)".to_string()
        } else if matches!(o.state.get(k), Some(ParamState::AtLowerBound)) {
            " (at its lower bound)".to_string()
        } else if matches!(o.state.get(k), Some(ParamState::AtUpperBound)) {
            " (at its upper bound)".to_string()
        } else {
            e.map(|e| format!(" +- {e}")).unwrap_or_default()
        };
        s.push_str(&format!("  {name} = {v}{tail}\n"));
    }
    if let Some(why) = &o.errors_absent {
        s.push_str(why);
        s.push('\n');
    }
    if o.masked > 0 {
        s.push_str(&masked_note(o.masked));
        s.push('\n');
    }
    if let Some(c) = o.reduced_chi2 {
        s.push_str(&format!("Reduced chi-square {}\n", numfmt::chi2(c)));
    }
    if let Some(r) = o.adj_r_squared {
        s.push_str(&format!("Adjusted R-squared {}\n", numfmt::r_squared(r)));
    }
    if let Some((aic, bic)) = criteria(o) {
        s.push_str(&format!(
            "AIC {}, BIC {}\n",
            numfmt::sig(aic, 6),
            numfmt::sig(bic, 6)
        ));
    }
    if let Some(line) = comparison(rec) {
        s.push_str(&line);
        s.push('\n');
    }
    if let Some(g) = &rec.group {
        let names = rec.spec.model.params();
        let shared: Vec<&str> = names
            .iter()
            .zip(&g.shared)
            .filter(|(_, s)| **s)
            .map(|(n, _)| n.0.as_str())
            .collect();
        s.push_str(&format!(
            "Global fit of {} plots, shared: {}. Errors are the joint fit's; the statistics are of this plot's points, a shared parameter counted in full.\n",
            g.members.len(),
            if shared.is_empty() {
                "nothing".into()
            } else {
                shared.join(", ")
            }
        ));
    }
    s.push_str(&format!(
        "Errors scaled by sqrt(reduced chi-square), {}, {:.0} % intervals\n",
        rec.weights_text(),
        CONFIDENCE * 100.0
    ));
    s
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::figure::tests::{col, cref};
    use exodus_model::{Axis, Rect as MRect};

    /// Deterministic noise in about [-1, 1]: a fixed linear congruential sequence.
    pub fn noise(n: usize, seed: u64) -> Vec<f64> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                ((s >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
            })
            .collect()
    }

    /// A project with one book (A x, B y, C y error) and one graph plotting B vs A with a
    /// legend.
    pub fn project_with(x: Vec<f64>, y: Vec<f64>, sigma: Option<Vec<f64>>) -> Project {
        let mut cols = vec![col("A", x.clone()), col("B", y)];
        cols[0].designation = Designation::X;
        if let Some(s) = sigma {
            let mut c = col("C", s);
            c.designation = Designation::YError;
            cols.push(c);
        }
        let book = Workbook {
            id: exodus_model::WindowId(1),
            name: "Book1".into(),
            label: String::new(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: cols.clone(),
            }],
        };
        let lo = x.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let graph = Graph {
            id: exodus_model::WindowId(2),
            name: "Graph1".into(),
            label: String::new(),
            width: 600.0,
            height: 400.0,
            layers: vec![Layer {
                right_y: None,
                exchanged: false,
                link: None,
                space: None,
                frame: MRect {
                    x: 100.0,
                    y: 50.0,
                    width: 400.0,
                    height: 300.0,
                },
                x: Axis {
                    from: lo,
                    to: hi,
                    ..Axis::default()
                },
                y: Axis {
                    from: -1.0,
                    to: 5.0,
                    ..Axis::default()
                },
                plots: vec![Plot {
                    kind: PlotKind::Scatter,
                    x: Some(cref("A")),
                    y: cref("B"),
                    y_error: (cols.len() == 3).then(|| cref("C")),
                    ..Plot::default()
                }],
                texts: Vec::new(),
                legend: Some(TextLabel {
                    text: "\\l(1) %(1)".into(),
                    ..TextLabel::default()
                }),
                shapes: Vec::new(),
                pictures: Vec::new(),
                tables: Vec::new(),
                polar: None,
                color_scale: None,
            }],
            layout: None,
        };
        Project {
            version: None,
            description: String::new(),
            root: Folder {
                name: String::new(),
                windows: vec![Window::Workbook(book), Window::Graph(graph)],
                folders: Vec::new(),
            },
        }
    }

    pub fn target() -> Target {
        Target {
            graph: "Graph1".into(),
            graph_id: WindowId::NONE,
            layer: 0,
            plot: 0,
        }
    }

    fn grid(n: usize, a: f64, b: f64) -> Vec<f64> {
        (0..n)
            .map(|i| a + (b - a) * i as f64 / (n - 1) as f64)
            .collect()
    }

    fn synth(m: &ModelKind, truth: &[f64], x: &[f64], amp: f64, seed: u64) -> Vec<f64> {
        let e = noise(x.len(), seed);
        x.iter()
            .zip(e)
            .map(|(&v, e)| m.eval(v, truth) + amp * e)
            .collect()
    }

    /// Fits synthetic data of every model through the project, the way a click does, and
    /// finds the parameters within a few standard errors of the truth.
    #[test]
    fn every_model_recovers_its_parameters_through_the_app_path() {
        let cases: Vec<(ModelKind, Vec<f64>, (f64, f64))> = vec![
            (ModelKind::Linear, vec![0.5, 0.3], (0.0, 10.0)),
            (
                ModelKind::Poly(3),
                vec![1.0, -0.4, 0.06, -0.002],
                (0.0, 10.0),
            ),
            (ModelKind::ExpDecay1, vec![2.0, 1.6, 0.05], (0.0, 12.0)),
            (
                ModelKind::ExpDecay2,
                vec![2.1, 1.6, 0.4, 6.5, 0.05],
                (0.25, 11.25),
            ),
            (ModelKind::Gauss, vec![2.0, 0.8, 3.0, 0.1], (-2.0, 6.0)),
            (ModelKind::Lorentz, vec![2.0, 0.8, 3.0, 0.1], (-2.0, 6.0)),
            (ModelKind::Boltzmann, vec![1.0, 4.0, 3.0, 0.6], (0.0, 6.0)),
            (ModelKind::Power, vec![2.0, 1.5], (0.5, 5.0)),
        ];
        for (m, truth, (a, b)) in cases {
            let x = grid(120, a, b);
            let y = synth(&m, &truth, &x, 0.002, 7);
            let mut project = project_with(x, y, None);
            let mut book = FitBook::default();
            apply(
                &mut project,
                &mut book,
                &target(),
                Spec::new(m.clone(), Weights::None, None),
            )
            .unwrap_or_else(|e| panic!("{m:?}: {e}"));
            let o = book.records[0].outcome().expect("fitted");
            assert!(o.status.usable(), "{m:?}: {:?}", o.status);
            for (k, t) in truth.iter().enumerate() {
                let se = o.std_errors[k].expect("has an error");
                assert!(
                    (o.params[k] - t).abs() <= 5.0 * se + 1e-9 * t.abs(),
                    "{m:?} parameter {k}: {} +- {se}, truth {t}",
                    o.params[k]
                );
            }
            assert!(o.adj_r_squared.unwrap() > 0.99, "{m:?}");
        }
    }

    #[test]
    fn instrumental_weights_come_from_the_error_column() {
        let x = grid(40, 0.0, 10.0);
        let sigma: Vec<f64> = x.iter().map(|v| 0.01 + 0.002 * v).collect();
        let e = noise(40, 3);
        let y: Vec<f64> = x
            .iter()
            .zip(&sigma)
            .zip(e)
            .map(|((x, s), e)| 0.5 + 0.3 * x + s * e)
            .collect();
        let project = project_with(x.clone(), y.clone(), Some(sigma.clone()));
        let plot = &find_graph(&project, "Graph1").unwrap().layers[0].plots[0];
        let pts = points(&project, plot, None, Weights::Instrumental, (None, None)).unwrap();
        assert_eq!(pts.sigma.as_deref(), Some(sigma.as_slice()));
        let o = run(
            &Spec::new(ModelKind::Linear, Weights::Instrumental, None),
            &pts,
        )
        .unwrap();
        let w: Vec<f64> = sigma.iter().map(|s| 1.0 / (s * s)).collect();
        let direct = exodus_fit::polynomial_fit(
            &x,
            &y,
            1,
            &LinearOptions {
                weights: Some(w),
                ..LinearOptions::default()
            },
        )
        .unwrap();
        assert_eq!(o.params, direct.coefficients);
        assert_eq!(o.std_errors, direct.std_errors);
        assert!(o.weighted);
    }

    #[test]
    fn an_error_column_with_a_gap_is_refused_by_row() {
        let x = grid(6, 0.0, 5.0);
        let y = x.clone();
        let sigma = vec![0.1, 0.1, MISSING, 0.1, 0.0, 0.1];
        let project = project_with(x, y, Some(sigma));
        let plot = &find_graph(&project, "Graph1").unwrap().layers[0].plots[0];
        let e = points(&project, plot, None, Weights::Instrumental, (None, None)).unwrap_err();
        assert!(e.contains("row 3, 5"), "{e}");
        assert!(points(&project, plot, None, Weights::None, (None, None)).is_ok());
    }

    #[test]
    fn missing_points_are_left_out_and_rows_kept() {
        let x = vec![0.0, 1.0, 2.0, 3.0, 4.0];
        let y = vec![1.0, MISSING, 3.0, f64::NAN, 5.0];
        let project = project_with(x, y, None);
        let plot = &find_graph(&project, "Graph1").unwrap().layers[0].plots[0];
        let p = points(&project, plot, None, Weights::None, (None, None)).unwrap();
        assert_eq!(p.rows, vec![0, 2, 4]);
        let sel: BTreeSet<usize> = [2, 3, 4].into_iter().collect();
        let p = points(&project, plot, Some(&sel), Weights::None, (None, None)).unwrap();
        assert_eq!(p.rows, vec![2, 4]);
    }

    /// Masks `rows` in the y column of the first plot of `Graph1`.
    fn mask_y(project: &mut Project, rows: &[u32]) {
        let y = find_graph(project, "Graph1").unwrap().layers[0].plots[0]
            .y
            .column
            .clone();
        for w in &mut project.root.windows {
            if let exodus_model::Window::Workbook(b) = w {
                for c in b.sheets.iter_mut().flat_map(|s| s.columns.iter_mut()) {
                    if c.name == y {
                        c.mask = exodus_model::Mask::new(rows.to_vec());
                    }
                }
            }
        }
    }

    #[test]
    fn a_masked_point_is_left_out_of_the_fit_and_counted() {
        // A line y = 1 + 2x with one wild point at row 5 (x = 5, y = 90 instead of 11).
        let x = grid(10, 0.0, 9.0);
        let mut y: Vec<f64> = x.iter().map(|v| 1.0 + 2.0 * v).collect();
        y[5] = 90.0;
        let mut project = project_with(x, y, None);
        let spec = Spec::new(ModelKind::Linear, Weights::None, None);
        let fit = |project: &Project| {
            let plot = &find_graph(project, "Graph1").unwrap().layers[0].plots[0];
            let pts = points(project, plot, None, Weights::None, (None, None)).unwrap();
            (pts.clone(), run(&spec, &pts).unwrap())
        };
        let (pts, o) = fit(&project);
        assert_eq!((pts.rows.len(), pts.masked, o.masked), (10, 0, 0));
        assert!(
            (o.params[1] - 2.0).abs() > 0.4 && (o.params[0] - 1.0).abs() > 3.0,
            "the wild point pulls the line: {:?}",
            o.params
        );
        mask_y(&mut project, &[5]);
        let (pts, o) = fit(&project);
        assert_eq!(pts.rows.len(), 9);
        assert!(!pts.rows.contains(&5));
        assert_eq!((pts.masked, o.masked, o.n_obs), (1, 1, 9));
        assert!((o.params[0] - 1.0).abs() < 1e-9 && (o.params[1] - 2.0).abs() < 1e-9);
        // Through Levenberg-Marquardt (a lock forces it) the masked point is out too.
        let mut locked = spec.clone();
        locked.locked = vec![false, true];
        locked.starts = Some(vec![0.0, 2.0]);
        let plot = &find_graph(&project, "Graph1").unwrap().layers[0].plots[0];
        let pts = points(&project, plot, None, Weights::None, (None, None)).unwrap();
        let o = run(&locked, &pts).unwrap();
        assert!((o.params[0] - 1.0).abs() < 1e-6, "{:?}", o.params);
        assert_eq!(o.masked, 1);
        assert_eq!(masked_note(1), "1 point masked, excluded");
        assert_eq!(masked_note(3), "3 points masked, excluded");
    }

    #[test]
    fn every_row_masked_says_so() {
        let x = grid(3, 0.0, 2.0);
        let mut project = project_with(x.clone(), x, None);
        mask_y(&mut project, &[0, 1, 2]);
        let plot = &find_graph(&project, "Graph1").unwrap().layers[0].plots[0];
        let e = points(&project, plot, None, Weights::None, (None, None)).unwrap_err();
        assert!(e.contains("masked") && e.contains("3 masked"), "{e}");
    }

    #[test]
    fn an_exact_line_says_why_it_has_no_errors() {
        let x = grid(10, 0.0, 9.0);
        let y: Vec<f64> = x.iter().map(|v| 2.0 + 0.5 * v).collect();
        let project = project_with(x, y, None);
        let plot = &find_graph(&project, "Graph1").unwrap().layers[0].plots[0];
        let pts = points(&project, plot, None, Weights::None, (None, None)).unwrap();
        let o = run(&Spec::new(ModelKind::Linear, Weights::None, None), &pts).unwrap();
        assert!(o.std_errors.iter().all(Option::is_none));
        assert!(o.errors_absent.as_deref().unwrap().starts_with("Exact fit"));
        assert_eq!(crate::numfmt::value(o.params[1]), "0.5");
        // Through Levenberg-Marquardt (a lock forces it) the fit crate withholds them too.
        let mut spec = Spec::new(ModelKind::Linear, Weights::None, None);
        spec.locked = vec![true, false];
        spec.starts = Some(vec![2.0, 1.0]);
        let o = run(&spec, &pts).unwrap();
        assert!(o.status.usable());
        assert!(
            o.std_errors.iter().all(Option::is_none),
            "{:?}",
            o.std_errors
        );
        assert!(o.errors_absent.as_deref().unwrap().starts_with("Exact fit"));
    }

    #[test]
    fn as_many_points_as_parameters_has_no_errors_and_says_so() {
        let x = vec![0.0, 1.0, 2.0];
        let y = vec![1.0, 0.0, 4.0];
        let project = project_with(x, y, None);
        let plot = &find_graph(&project, "Graph1").unwrap().layers[0].plots[0];
        let pts = points(&project, plot, None, Weights::None, (None, None)).unwrap();
        let o = run(&Spec::new(ModelKind::Poly(2), Weights::None, None), &pts).unwrap();
        assert_eq!(o.dof, 0);
        assert!(
            o.errors_absent
                .as_deref()
                .unwrap()
                .contains("degrees of freedom")
        );
        let e = run(&Spec::new(ModelKind::ExpDecay2, Weights::None, None), &pts).unwrap_err();
        assert!(e.contains("3 points cannot determine 5"), "{e}");
    }

    /// Two lines with one slope, three points each: every line alone has one degree of freedom,
    /// the errors rest on three. Values by hand from the least-squares formulas.
    #[test]
    fn the_confidence_band_of_a_global_fit_rests_on_all_its_plots() {
        let pts: Vec<Points> = [[0.0, 1.1, 1.9], [1.0, 2.0, 3.2]]
            .iter()
            .map(|y| Points {
                rows: vec![0, 1, 2],
                x: vec![0.0, 1.0, 2.0],
                y: y.to_vec(),
                sigma: None,
                masked: 0,
            })
            .collect();
        let spec = Spec::new(ModelKind::Linear, Weights::None, None);
        let fits = run_global(&[spec.clone(), spec], &pts, &[false, true]).unwrap();
        let own: [f64; 2] = [0.02625, 0.017_916_666_666_666_67];
        let pooled = (own[0] + own[1]) / 3.0;
        for (o, rss) in fits.iter().zip(own) {
            assert_eq!((o.dof, o.error_dof), (1, 3));
            let b = band_limits(&ModelKind::Linear, o, false, 1.0);
            let near = |a: f64, b: f64| (a / b - 1.0).abs() < 1e-6;
            // t(0.975, 3) and t(0.975, 1); the mean of three points has a third of the variance.
            let confidence = 3.182_446_305_284_263 * (pooled / 3.0).sqrt();
            let prediction = 12.706_204_736_432_1 * (rss + pooled / 3.0).sqrt();
            assert!(near((b[1] - b[0]) / 2.0, confidence), "{b:?} {confidence}");
            assert!(near((b[3] - b[2]) / 2.0, prediction), "{b:?} {prediction}");
        }
    }

    #[test]
    fn a_locked_parameter_keeps_its_value_and_costs_no_freedom() {
        let x = grid(50, -2.0, 6.0);
        let truth = [2.0, 0.8, 3.0, 0.1];
        let y = synth(&ModelKind::Gauss, &truth, &x, 0.003, 11);
        let project = project_with(x, y, None);
        let plot = &find_graph(&project, "Graph1").unwrap().layers[0].plots[0];
        let pts = points(&project, plot, None, Weights::None, (None, None)).unwrap();
        let mut spec = Spec::new(ModelKind::Gauss, Weights::None, None);
        spec.starts = Some(vec![1.8, 1.0, 2.5, 0.1]);
        spec.locked = vec![false, false, false, true];
        let o = run(&spec, &pts).unwrap();
        assert!(o.status.usable());
        assert_eq!(o.params[3], 0.1);
        assert_eq!(o.std_errors[3], None);
        assert_eq!(o.dof, 50 - 3);
        assert!((o.params[0] - 2.0).abs() < 0.01);
    }

    #[test]
    fn a_fit_that_does_not_converge_is_not_a_result() {
        let r = FitReport {
            params: vec![1.0, 2.0],
            state: vec![ParamState::Free; 2],
            std_errors: vec![Some(0.1); 2],
            covariance: None,
            correlation: None,
            t_values: vec![None; 2],
            p_values: vec![None; 2],
            conf_int: vec![None; 2],
            n_obs: 10,
            n_fitted: 2,
            dof: 8,
            chi2: 1.0,
            reduced_chi2: Some(0.125),
            residual_std_dev: None,
            rss: 1.0,
            r_squared: Some(0.9),
            adj_r_squared: Some(0.88),
            residuals: vec![0.0; 10],
            iterations: 500,
            evaluations: 900,
            termination: Termination::MaxIterations,
            converged: false,
            errors_withheld: None,
        };
        let o = from_report(r, vec![0.5, 0.5], vec![false; 2], false);
        assert!(!o.status.usable());
        assert!(o.status.warns());
        assert_eq!(o.status.badge(), "Not converged");
        assert!(o.status.explain(500).contains("not a result"));
    }

    #[test]
    fn a_fit_leaves_its_windows_and_undoes_to_the_byte() {
        let x = grid(60, -2.0, 6.0);
        let y = synth(&ModelKind::Gauss, &[2.0, 0.8, 3.0, 0.1], &x, 0.003, 5);
        let original = project_with(x, y, None);
        let mut project = original.clone();
        let mut book = FitBook::default();
        let swap = apply(
            &mut project,
            &mut book,
            &target(),
            Spec::new(ModelKind::Gauss, Weights::None, None),
        )
        .unwrap();
        let fits = &project.root.folders[0];
        assert_eq!(fits.name, "Fits");
        assert_eq!(fits.windows.len(), 3);
        let layer = &find_graph(&project, "Graph1").unwrap().layers[0];
        assert_eq!(layer.plots.len(), 2);
        assert_eq!(layer.plots[1].style.color, FIT_COLOR);
        assert_eq!(
            layer.legend.as_ref().unwrap().text,
            "\\l(1) %(1)\n\\l(2) %(2)"
        );
        // The residual graph shares the source's frame and X axis.
        let res = find_graph(&project, "Residuals").unwrap();
        assert_eq!(res.layers[0].frame, layer.frame);
        assert_eq!(res.layers[0].x, layer.x);
        let fitted = project.clone();
        // Undo, then redo.
        swap.before.restore(&mut project, &mut book);
        assert_eq!(project, original);
        assert_eq!(book, FitBook::default());
        swap.after.restore(&mut project, &mut book);
        assert_eq!(project, fitted);

        // A refit with another model replaces in place: same windows, same names.
        let lorentz = book.records[0].spec.with_model(ModelKind::Lorentz);
        let swap2 = apply(&mut project, &mut book, &target(), lorentz).unwrap();
        assert_eq!(project.root.folders[0].windows.len(), 3);
        assert_eq!(book.records.len(), 1);
        assert_eq!(book.records[0].spec.model, ModelKind::Lorentz);
        swap2.before.restore(&mut project, &mut book);
        assert_eq!(project, fitted);

        // Removing takes the curve and the legend line away again.
        let rm = remove(&mut project, &mut book, &target()).unwrap();
        let layer = &find_graph(&project, "Graph1").unwrap().layers[0];
        assert_eq!(layer.plots.len(), 1);
        assert_eq!(layer.legend.as_ref().unwrap().text, "\\l(1) %(1)");
        assert!(project.root.folders[0].windows.is_empty());
        rm.before.restore(&mut project, &mut book);
        assert_eq!(project, fitted);
    }

    #[test]
    fn a_failed_refit_takes_the_curve_away() {
        let x = grid(40, 0.0, 12.0);
        let y = synth(&ModelKind::ExpDecay1, &[2.0, 1.6, 0.05], &x, 0.002, 9);
        let mut project = project_with(x, y, None);
        let mut book = FitBook::default();
        apply(
            &mut project,
            &mut book,
            &target(),
            Spec::new(ModelKind::ExpDecay1, Weights::None, None),
        )
        .unwrap();
        assert_eq!(
            find_graph(&project, "Graph1").unwrap().layers[0]
                .plots
                .len(),
            2
        );
        // Two selected points cannot carry three parameters: the record says why, no curve.
        let rows: BTreeSet<usize> = [3, 4].into_iter().collect();
        let spec = Spec {
            rows: Some(rows),
            ..book.records[0].spec.clone()
        };
        apply(&mut project, &mut book, &target(), spec).unwrap();
        assert!(book.records[0].result.is_err());
        assert_eq!(
            find_graph(&project, "Graph1").unwrap().layers[0]
                .plots
                .len(),
            1
        );
    }

    #[test]
    fn a_first_fit_that_cannot_start_changes_nothing() {
        let project0 = project_with(vec![0.0, 1.0], vec![1.0, 2.0], None);
        let mut project = project0.clone();
        let mut book = FitBook::default();
        let e = apply(
            &mut project,
            &mut book,
            &target(),
            Spec::new(ModelKind::Gauss, Weights::None, None),
        )
        .unwrap_err();
        assert!(e.contains("cannot determine"), "{e}");
        assert_eq!(project, project0);
        assert!(book.records.is_empty());
    }

    #[test]
    fn a_residual_graph_is_readable_whatever_the_source_hides() {
        let x = grid(30, -3.0, 3.0);
        let y = synth(&ModelKind::Gauss, &[0.2, 1.1, 2.0, 0.3], &x, 0.01, 4);
        let mut project = project_with(x, y, None);
        // A source layer with hidden tick labels and dots for symbols.
        let Some(Window::Graph(g)) = project
            .root
            .windows
            .iter_mut()
            .find(|w| matches!(w, Window::Graph(g) if g.name == "Graph1"))
        else {
            panic!("no Graph1");
        };
        let l = &mut g.layers[0];
        l.x.tick_labels_hidden = true;
        l.y.tick_labels_hidden = true;
        l.y.title_offset = Some(4.0);
        l.plots[0].style.symbol = Symbol::Square;
        l.plots[0].style.symbol_size = 1.0;
        // A narrow left margin, as a source without Y labels has.
        l.frame.width += l.frame.x - 20.0;
        l.frame.x = 20.0;
        let src = l.frame;
        let mut book = FitBook::default();
        apply(
            &mut project,
            &mut book,
            &target(),
            Spec::new(ModelKind::Gauss, Weights::None, None),
        )
        .unwrap();
        let res = find_graph(&project, "Residuals").unwrap();
        let l = &res.layers[0];
        assert!(!l.x.tick_labels_hidden && !l.y.tick_labels_hidden);
        assert_eq!(l.y.title_offset, None);
        // Room on the left for labels and title; the right edge stays with the source's.
        assert!(l.frame.x > 40.0, "{:?}", l.frame);
        assert!((l.frame.x + l.frame.width - (src.x + src.width)).abs() < 1e-9);
        // A zero line, then the points at 3 pt radius in the source's shape.
        assert_eq!(l.plots[0].kind, PlotKind::Line);
        assert_eq!(l.plots[1].style.symbol, Symbol::Square);
        assert_eq!(l.plots[1].style.symbol_size, 6.0);
    }

    #[test]
    fn residual_ranges_are_round() {
        assert_eq!(residual_range(&[0.04, -0.051]), 0.1);
        assert_eq!(residual_range(&[3.0]), 5.0);
        assert_eq!(residual_range(&[]), 1.0);
    }

    #[test]
    fn range_text_reads_naturally() {
        let x = grid(30, 0.0, 12.0);
        let y = synth(&ModelKind::ExpDecay1, &[2.0, 1.6, 0.05], &x, 0.002, 9);
        let mut project = project_with(x, y, None);
        let mut book = FitBook::default();
        let rows: BTreeSet<usize> = (4..17).collect();
        apply(
            &mut project,
            &mut book,
            &target(),
            Spec::new(ModelKind::ExpDecay1, Weights::None, Some(rows)),
        )
        .unwrap();
        assert_eq!(book.records[0].range_text(), "rows 5 to 17 (13 points)");
        assert!(report_text(&book.records[0]).contains("One-phase decay fit of B vs A"));
    }
    // -- poorly determined fits ------------------------------------------------------------------

    /// A converged Gaussian outcome with chosen errors, as the rule sees it.
    fn gauss_outcome(params: [f64; 4], se: [f64; 4], r: f64) -> Outcome {
        let mut data = vec![0.0; 16];
        for i in 0..4 {
            data[i * 4 + i] = 1.0;
        }
        data[1] = r;
        data[4] = r;
        Outcome {
            status: Status::Converged {
                termination: Termination::ConvergedChi2,
                iterations: 9,
            },
            params: params.to_vec(),
            starts: params.to_vec(),
            fixed: vec![false; 4],
            state: vec![ParamState::Free; 4],
            std_errors: se.iter().map(|e| Some(*e)).collect(),
            conf_int: vec![None; 4],
            t_values: vec![None; 4],
            p_values: vec![None; 4],
            covariance: None,
            correlation: Some(Matrix {
                n_rows: 4,
                n_cols: 4,
                data,
            }),
            n_obs: 50,
            masked: 0,
            dof: 46,
            error_dof: 46,
            chi2: 1.0,
            reduced_chi2: Some(0.02),
            r_squared: Some(0.99),
            adj_r_squared: Some(0.99),
            residuals: vec![0.0; 50],
            errors_absent: None,
            weighted: false,
            x_extent: Some(XExtent {
                min: 400.0,
                max: 450.0,
                min_dx: 0.5,
            }),
            poor: Vec::new(),
        }
    }

    const HEALTHY: [f64; 4] = [437.39, 8.2, 120.0, 3.0];
    const HEALTHY_SE: [f64; 4] = [0.16, 0.4, 5.0, 0.5];

    #[test]
    fn a_healthy_fit_is_not_flagged() {
        let o = gauss_outcome(HEALTHY, HEALTHY_SE, 0.6);
        assert!(poor_reasons(&ModelKind::Gauss, &o).is_empty());
        assert_eq!(o.badge(), "Converged \u{b7} 9 it.");
        assert!(!o.warns());
    }

    #[test]
    fn an_error_above_the_value_is_flagged() {
        let mut o = gauss_outcome(HEALTHY, [0.16, 9.0, 5.0, 0.5], 0.0);
        let why = poor_reasons(&ModelKind::Gauss, &o);
        assert_eq!(
            why,
            ["w is not determined: its error is larger than its value"]
        );
        o.poor = why;
        assert_eq!(o.badge(), "Converged, poorly determined");
        assert!(o.warns());
    }

    #[test]
    fn a_zero_value_counts_only_for_locations_and_widths() {
        // y0 = 0 with an error: an offset, nothing to say.
        let o = gauss_outcome([437.0, 8.0, 120.0, 0.0], [0.1, 0.4, 5.0, 2.0], 0.0);
        assert!(poor_reasons(&ModelKind::Gauss, &o).is_empty());
        // xc = 0 (inside a range around 0) with any error: flagged.
        let mut o = gauss_outcome([0.0, 8.0, 120.0, 3.0], [0.1, 0.4, 5.0, 0.5], 0.0);
        o.x_extent = Some(XExtent {
            min: -5.0,
            max: 5.0,
            min_dx: 0.1,
        });
        assert_eq!(poor_reasons(&ModelKind::Gauss, &o).len(), 1);
    }

    #[test]
    fn locked_parameters_and_missing_errors_are_not_flagged() {
        let mut o = gauss_outcome(HEALTHY, [0.16, 9.0, 5.0, 50.0], 0.9995);
        o.fixed = vec![false, true, false, true];
        assert!(poor_reasons(&ModelKind::Gauss, &o).is_empty());
        o.fixed = vec![false; 4];
        o.std_errors = vec![None; 4];
        o.correlation = None;
        assert!(poor_reasons(&ModelKind::Gauss, &o).is_empty());
    }

    #[test]
    fn a_near_perfect_correlation_is_flagged() {
        let o = gauss_outcome(HEALTHY, HEALTHY_SE, -0.999);
        assert_eq!(
            poor_reasons(&ModelKind::Gauss, &o),
            ["xc and w cannot be told apart: correlation -0.999"]
        );
        let o = gauss_outcome(HEALTHY, HEALTHY_SE, 0.9989);
        assert!(poor_reasons(&ModelKind::Gauss, &o).is_empty());
    }

    #[test]
    fn a_centre_outside_the_data_is_flagged() {
        let o = gauss_outcome([200.0, 8.0, 120.0, 3.0], HEALTHY_SE, 0.0);
        assert_eq!(
            poor_reasons(&ModelKind::Gauss, &o),
            ["xc lies outside the data (400 to 450)"]
        );
        // The same centre in a model that is no peak: no such check.
        assert!(poor_reasons(&ModelKind::Boltzmann, &o).is_empty());
    }

    #[test]
    fn a_width_below_the_point_spacing_is_flagged() {
        let o = gauss_outcome([437.0, 0.3, 120.0, 3.0], [0.1, 0.05, 5.0, 0.5], 0.0);
        assert_eq!(
            poor_reasons(&ModelKind::Gauss, &o),
            ["w is narrower than the point spacing (0.5)"]
        );
    }

    #[test]
    fn only_a_converged_fit_is_judged() {
        let mut o = gauss_outcome([200.0, 8.0, 120.0, 3.0], HEALTHY_SE, 0.0);
        o.status = Status::Failed {
            termination: Termination::MaxIterations,
            iterations: 500,
        };
        assert!(poor_reasons(&ModelKind::Gauss, &o).is_empty());
    }

    #[test]
    fn a_real_gaussian_fit_stays_plain_and_a_stuck_lorentzian_is_flagged() {
        let x = grid(200, 400.0, 450.0);
        let truth = [437.39, 8.2, 120.0, 3.0];
        let y = synth(&ModelKind::Gauss, &truth, &x, 0.05, 11);
        let pts = Points {
            rows: (0..x.len()).collect(),
            x: x.clone(),
            y: y.clone(),
            sigma: None,
            masked: 0,
        };
        let o = run(&Spec::new(ModelKind::Gauss, Weights::None, None), &pts).unwrap();
        assert!(o.poor.is_empty(), "{:?}", o.poor);
        assert!(o.badge().starts_with("Converged \u{b7}"));
        // A start width of 1e-7 gets nowhere useful: whatever it converges to is flagged or
        // fails, never a plain "Converged".
        let mut spec = Spec::new(ModelKind::Lorentz, Weights::None, None);
        spec.starts = Some(vec![200.0, 1e-7, 1.0, 0.0]);
        spec.locked = vec![false, false, false, true];
        if let Ok(o) = run(&spec, &pts)
            && matches!(o.status, Status::Converged { .. })
        {
            assert!(!o.poor.is_empty(), "{:?} {:?}", o.params, o.std_errors);
        }
    }

    fn custom(src: &str) -> ModelKind {
        ModelKind::Custom(std::sync::Arc::new(
            crate::customfit::CustomModel::new(src).unwrap(),
        ))
    }

    #[test]
    fn a_typed_model_fits_like_the_built_in_one_with_the_same_formula() {
        let x = grid(60, 0.0, 12.0);
        let y = synth(&ModelKind::ExpDecay1, &[2.0, 1.6, 0.05], &x, 0.002, 9);
        let pts = Points {
            rows: (0..x.len()).collect(),
            x: x.clone(),
            y,
            sigma: None,
            masked: 0,
        };
        let built = run(&Spec::new(ModelKind::ExpDecay1, Weights::None, None), &pts).unwrap();
        // The typed model's parameters follow its text: y0, A, t.
        let mut spec = Spec::new(custom("y = y0 + A*exp(-x/t)"), Weights::None, None);
        spec.starts = Some(vec![0.0, 2.0, 1.5]);
        let typed = run(&spec, &pts).unwrap();
        assert!(
            matches!(typed.status, Status::Converged { .. }),
            "{:?}",
            typed.status
        );
        // Built-in order is A, t, y0.
        let (a, t, y0) = (built.params[0], built.params[1], built.params[2]);
        for (got, want) in typed.params.iter().zip([y0, a, t]) {
            assert!(
                (got - want).abs() < 1e-6 * want.abs().max(1.0),
                "{got} {want}"
            );
        }
        assert_eq!(typed.params.len(), 3);
        assert!(typed.std_errors.iter().all(Option::is_some));
        assert_eq!(typed.n_obs, built.n_obs);
        assert_eq!(typed.dof, built.dof);
    }

    #[test]
    fn a_typed_model_without_start_values_starts_at_one() {
        let x = grid(40, 0.0, 4.0);
        let y: Vec<f64> = x.iter().map(|&v| 0.5 + 1.5 * v).collect();
        let pts = Points {
            rows: (0..x.len()).collect(),
            x,
            y,
            sigma: None,
            masked: 0,
        };
        let o = run(&Spec::new(custom("y = a + b*x"), Weights::None, None), &pts).unwrap();
        assert_eq!(o.starts, vec![1.0, 1.0]);
        assert!(o.status.usable());
        assert!((o.params[0] - 0.5).abs() < 1e-8 && (o.params[1] - 1.5).abs() < 1e-8);
    }

    #[test]
    fn rows_with_a_missing_x_or_y_are_left_out_of_a_typed_fit() {
        let mut x = grid(30, 0.0, 6.0);
        let mut y: Vec<f64> = x.iter().map(|&v| 3.0 * (-v / 2.0).exp()).collect();
        x[4] = MISSING;
        y[9] = MISSING;
        let mut project = project_with(x, y, None);
        let mut book = FitBook::default();
        let mut spec = Spec::new(custom("y = A*exp(-x/t)"), Weights::None, None);
        spec.starts = Some(vec![2.0, 1.0]);
        let swap = apply(&mut project, &mut book, &target(), spec).unwrap();
        let rec = &book.records[0];
        assert_eq!(rec.rows.len(), 28);
        assert!(!rec.rows.contains(&4) && !rec.rows.contains(&9));
        let o = rec.outcome().unwrap();
        assert!(o.status.usable(), "{:?}", o.status);
        assert!((o.params[0] - 3.0).abs() < 1e-6 && (o.params[1] - 2.0).abs() < 1e-6);
        // One undoable step takes the whole fit back, and forward again.
        swap.before.restore(&mut project, &mut book);
        assert!(book.records.is_empty());
        swap.after.restore(&mut project, &mut book);
        assert_eq!(book.records[0].spec.model.name(), "Custom model");
    }

    #[test]
    fn a_fit_whose_chi_square_overflows_is_failed_never_converged() {
        // exp(a*x)*1e300 squared is infinite: the statistics have no value.
        let x = grid(20, 0.0, 2.0);
        let y: Vec<f64> = x.iter().map(|&v| v + 1.0).collect();
        let pts = Points {
            rows: (0..x.len()).collect(),
            x,
            y,
            sigma: None,
            masked: 0,
        };
        let spec = Spec::new(custom("y = exp(a*x)*1e300"), Weights::None, None);
        match run(&spec, &pts) {
            Ok(o) => {
                assert!(!o.status.usable(), "{:?}", o.status);
                assert_eq!(o.badge(), "Not finite");
                assert!(o.status.explain(50).contains("NaN or infinity"));
            }
            Err(e) => assert!(!e.is_empty()),
        }
    }

    #[test]
    fn a_typed_model_that_cannot_fit_here_says_why() {
        // `1/(a - 5)` is infinite at the start value a = 5.
        let x = grid(20, 0.0, 2.0);
        let y: Vec<f64> = x.iter().map(|&v| v + 1.0).collect();
        let pts = Points {
            rows: (0..x.len()).collect(),
            x,
            y,
            sigma: None,
            masked: 0,
        };
        let mut spec = Spec::new(custom("y = 1/(a - 5) + b*x"), Weights::None, None);
        spec.starts = Some(vec![5.0, 1.0]);
        match run(&spec, &pts) {
            Ok(o) => assert!(!o.status.usable(), "{:?}", o.status),
            Err(e) => assert!(!e.is_empty()),
        }
    }

    #[test]
    fn a_division_by_zero_blames_the_formula_and_a_bad_start_the_start() {
        let x = grid(20, 0.5, 2.0);
        let y: Vec<f64> = x.iter().map(|&v| v + 1.0).collect();
        let pts = Points {
            rows: (0..x.len()).collect(),
            x,
            y,
            sigma: None,
            masked: 0,
        };
        let e = run(
            &Spec::new(custom("y = a*x + c*sin(x)/0"), Weights::None, None),
            &pts,
        )
        .unwrap_err();
        assert!(e.contains("formula") && e.contains("row 1"), "{e}");
        assert!(!e.contains("start value"), "{e}");
        let mut spec = Spec::new(custom("y = 1/(a - 5) + b*x"), Weights::None, None);
        spec.starts = Some(vec![5.0, 1.0]);
        let e = run(&spec, &pts).unwrap_err();
        assert!(e.contains("Change a start value"), "{e}");
    }

    #[test]
    fn more_free_parameters_than_points_are_refused_before_fitting() {
        let x = grid(5, 0.5, 2.0);
        let y: Vec<f64> = x.iter().map(|&v| v + 1.0).collect();
        let pts = Points {
            rows: (0..x.len()).collect(),
            x,
            y,
            sigma: None,
            masked: 0,
        };
        let model = custom("y = a + b*x + c*x^2 + d*x^3 + e*x^4 + f*x^5 + g*x^6");
        let e = run(&Spec::new(model.clone(), Weights::None, None), &pts).unwrap_err();
        assert!(
            e.contains("5 points cannot determine 7") && e.contains("Lock 2"),
            "{e}"
        );
        // Locking two leaves five: determined.
        let mut spec = Spec::new(model, Weights::None, None);
        spec.locked = vec![false, false, false, false, false, true, true];
        spec.starts = Some(vec![1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let r = run(&spec, &pts);
        assert!(r.is_ok(), "{r:?}");
    }

    #[test]
    fn the_fits_missing_value_refusal_is_a_plain_sentence() {
        let e = fit_error_text(&exodus_fit::FitError::MissingInput("x"));
        assert!(e.starts_with("Cannot fit: a x value is missing"), "{e}");
        assert!(e.contains("left out"), "{e}");
        assert!(!e.contains("MissingInput"));
        // Every other error keeps the fit crate's own words.
        let e = fit_error_text(&exodus_fit::FitError::EmptyData);
        assert_eq!(e, "Cannot fit: no data");
    }

    #[test]
    fn a_typed_model_reports_with_its_own_formula_and_parameter_names() {
        let m = custom("a*x + b");
        assert_eq!(m.formula(), "y = a*x + b");
        let names: Vec<String> = m.params().iter().map(|p| p.0.clone()).collect();
        assert_eq!(names, ["a", "b"]);
        assert!(m.params().iter().all(|p| p.1 == Unit::Typed));
        assert!(!m.is_linear());
    }
}
