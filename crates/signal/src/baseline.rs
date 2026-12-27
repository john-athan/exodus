//! Baselines and spectroscopic backgrounds. Each returns one baseline value per point of the
//! [`Curve`]; subtract it from [`Curve::y`].

use crate::calculus::{self, Sum};
use crate::error::parameter;
use crate::interp::{Interpolator, Method};
use crate::{Curve, Duplicates, Error, MISSING};

/// A baseline and how the iteration that made it ended.
#[derive(Clone, Debug)]
pub struct Baseline {
    /// One value per point, [`MISSING`] where the method does not define one.
    pub values: Vec<f64>,
    /// Passes made.
    pub iterations: usize,
    /// False when the iteration limit was reached first: do not trust `values` then.
    pub converged: bool,
    /// The change measured in the last pass (each method says of what).
    pub change: f64,
}

/// A curve through anchor points `(x, y)` chosen by the user. `method` is how they are
/// joined. Beyond the outermost anchors the baseline is [`MISSING`], or, with `extend`, the
/// straight line through the two outermost anchors on that side.
pub fn anchors(
    c: &Curve,
    anchors: &[(f64, f64)],
    method: Method,
    extend: bool,
) -> Result<Vec<f64>, Error> {
    let (ax, ay): (Vec<f64>, Vec<f64>) = anchors.iter().copied().unzip();
    let a = Curve::new(&ax, &ay, Duplicates::Refuse)?;
    a.require(2)?;
    let through = Interpolator::new(&a, method)?;
    let line = |i: usize, x: f64| {
        let (x0, x1, y0, y1) = (a.x()[i], a.x()[i + 1], a.y()[i], a.y()[i + 1]);
        y0 + (y1 - y0) * (x - x0) / (x1 - x0)
    };
    Ok(c.x()
        .iter()
        .map(|&x| match through.eval(x) {
            Some(v) => v,
            None if extend => line(if x < a.x()[0] { 0 } else { a.len() - 2 }, x),
            None => MISSING,
        })
        .collect())
}

/// Iterative polynomial baseline (Lieber and Mahadevan-Jansen, Appl. Spectrosc. 57 (2003)
/// 1363): fit a polynomial, replace every value above it by the fit, and fit again, until
/// the fitted curve changes by less than `tolerance` (relative 2-norm, reported in
/// `change`). Peaks upward; negate the data for dips.
pub fn polynomial(
    c: &Curve,
    degree: usize,
    tolerance: f64,
    max_iterations: usize,
) -> Result<Baseline, Error> {
    if degree > 15 {
        return parameter("polynomial degrees above 15 are numerically meaningless here");
    }
    c.require(degree + 2)?;
    let basis = orthogonal_basis(c.x(), degree)?;
    let project = |y: &[f64]| {
        let mut fit = vec![0.0; y.len()];
        // Modified Gram-Schmidt order: project what is left, not the data.
        let mut rest = y.to_vec();
        for p in &basis {
            let mut dot = Sum::default();
            p.iter().zip(&rest).for_each(|(p, r)| dot.add(p * r));
            let k = dot.value();
            for i in 0..y.len() {
                rest[i] -= k * p[i];
                fit[i] += k * p[i];
            }
        }
        fit
    };
    let mut work = c.y().to_vec();
    let mut fit = project(&work);
    let mut change = f64::INFINITY;
    let mut iterations = 0;
    while iterations < max_iterations && change > tolerance {
        for (w, f) in work.iter_mut().zip(&fit) {
            *w = w.min(*f);
        }
        let next = project(&work);
        change = relative_change(&fit, &next);
        fit = next;
        iterations += 1;
    }
    Ok(Baseline {
        values: fit,
        iterations,
        converged: change <= tolerance,
        change,
    })
}

/// Orthonormal polynomials up to `degree` on the points `x` (Forsythe, J. SIAM 5 (1957) 74).
fn orthogonal_basis(x: &[f64], degree: usize) -> Result<Vec<Vec<f64>>, Error> {
    let n = x.len();
    let (first, last) = (x[0], x[n - 1]);
    let t: Vec<f64> = x
        .iter()
        .map(|v| (2.0 * v - first - last) / (last - first))
        .collect();
    let mut basis: Vec<Vec<f64>> = Vec::new();
    let mut next = vec![1.0; n];
    for k in 0..=degree {
        // Two Gram-Schmidt passes keep the basis orthogonal to rounding.
        for _ in 0..2 {
            for p in &basis {
                let dot: f64 = p.iter().zip(&next).map(|(a, b)| a * b).sum();
                next.iter_mut().zip(p).for_each(|(v, p)| *v -= dot * p);
            }
        }
        let norm = next.iter().map(|v| v * v).sum::<f64>().sqrt();
        if norm.is_nan() || norm <= 1e-10 {
            return Err(Error::Undetermined(format!(
                "too few distinct X values for a polynomial of degree {degree}"
            )));
        }
        next.iter_mut().for_each(|v| *v /= norm);
        basis.push(next.clone());
        if k < degree {
            next.iter_mut().zip(&t).for_each(|(v, t)| *v *= t);
        }
    }
    Ok(basis)
}

fn relative_change(old: &[f64], new: &[f64]) -> f64 {
    let d: f64 = old.iter().zip(new).map(|(a, b)| (a - b) * (a - b)).sum();
    let n: f64 = old.iter().map(|a| a * a).sum();
    if d == 0.0 {
        0.0
    } else {
        (d / n.max(f64::MIN_POSITIVE)).sqrt()
    }
}

/// The penalized least squares smoother of Eilers (Anal. Chem. 75 (2003) 3631): minimises
/// `sum w (y - z)^2 + lambda sum (D z)^2`, `D` the second difference.
///
/// For uneven X, `D` is the second divided difference scaled by the squared mean step, so
/// that on even X it is exactly `1, -2, 1`. Solved as the least squares problem itself by
/// Givens rotations on the band (never through the normal equations, whose condition number
/// is the square), in time linear in the number of points.
struct Penalized {
    /// Rows of `sqrt(lambda) D`, each starting at its row index.
    d: Vec<[f64; 3]>,
    /// The least squares line of y; `D` ignores lines, so solving for the rest keeps digits.
    line: Vec<f64>,
    rest: Vec<f64>,
}

impl Penalized {
    fn new(c: &Curve, lambda: f64) -> Result<Penalized, Error> {
        c.require(3)?;
        c.require_strict()?;
        if !(lambda > 0.0 && lambda.is_finite()) {
            return parameter("the smoothness lambda must be above zero");
        }
        let (x, y, n) = (c.x(), c.y(), c.len());
        let mean = (x[n - 1] - x[0]) / (n - 1) as f64;
        let s = lambda.sqrt();
        let d = (0..n - 2)
            .map(|i| {
                let (h, k) = (x[i + 1] - x[i], x[i + 2] - x[i + 1]);
                let f = s * 2.0 * mean * mean / (h + k);
                [f / h, -(f / h + f / k), f / k]
            })
            .collect();
        let mx = x.iter().sum::<f64>() / n as f64;
        let my = y.iter().sum::<f64>() / n as f64;
        let sxy: f64 = x.iter().zip(y).map(|(x, y)| (x - mx) * (y - my)).sum();
        let sxx: f64 = x.iter().map(|x| (x - mx) * (x - mx)).sum();
        let slope = sxy / sxx;
        let line: Vec<f64> = x.iter().map(|x| my + slope * (x - mx)).collect();
        let rest = y.iter().zip(&line).map(|(y, l)| y - l).collect();
        Ok(Penalized { d, line, rest })
    }

    /// The minimiser for the weights `w`.
    fn solve(&self, w: &[f64]) -> Result<Vec<f64>, Error> {
        let n = w.len();
        // Upper triangular band R (diagonal and two above) with the rotated right side.
        let mut r = vec![[0.0f64; 4]; n];
        let insert = |r: &mut Vec<[f64; 4]>, mut at: usize, mut row: [f64; 3], mut b: f64| {
            while at < n {
                if row[0] != 0.0 {
                    let top = r[at];
                    if top[0] == 0.0 {
                        r[at] = [row[0], row[1], row[2], b];
                        return;
                    }
                    let h = (top[0] * top[0] + row[0] * row[0]).sqrt();
                    let (cos, sin) = (top[0] / h, row[0] / h);
                    r[at] = [
                        h,
                        cos * top[1] + sin * row[1],
                        cos * top[2] + sin * row[2],
                        cos * top[3] + sin * b,
                    ];
                    row = [
                        cos * row[1] - sin * top[1],
                        cos * row[2] - sin * top[2],
                        0.0,
                    ];
                    b = cos * b - sin * top[3];
                } else {
                    row = [row[1], row[2], 0.0];
                }
                if row == [0.0; 3] {
                    return;
                }
                at += 1;
            }
        };
        for i in 0..n {
            let s = w[i].sqrt();
            insert(&mut r, i, [s, 0.0, 0.0], s * self.rest[i]);
            if let Some(&d) = self.d.get(i) {
                insert(&mut r, i, d, 0.0);
            }
        }
        let mut z = vec![0.0; n];
        for i in (0..n).rev() {
            let [d, a, b, rhs] = r[i];
            if d.is_nan() || d.abs() <= 1e-150 {
                return Err(Error::Undetermined(
                    "the weights leave the baseline undetermined".into(),
                ));
            }
            let next = z.get(i + 1).copied().unwrap_or(0.0);
            let after = z.get(i + 2).copied().unwrap_or(0.0);
            z[i] = (rhs - a * next - b * after) / d;
        }
        Ok(z)
    }

    fn baseline(&self, z: Vec<f64>, iterations: usize, converged: bool, change: f64) -> Baseline {
        Baseline {
            values: z.iter().zip(&self.line).map(|(z, l)| z + l).collect(),
            iterations,
            converged,
            change,
        }
    }
}

/// Asymmetric least squares (Eilers and Boelens, "Baseline correction with asymmetric least
/// squares smoothing", 2005): points above the baseline get the weight `p` (small, 0.001 to
/// 0.1 for upward peaks), points below `1 - p`, until no weight changes. `lambda` (1e2 to
/// 1e9) sets the stiffness, in units of points: doubling the sampling needs 16 times it.
/// `change` is the share of points that switched sides in the last pass.
pub fn als(c: &Curve, lambda: f64, p: f64, max_iterations: usize) -> Result<Baseline, Error> {
    if !(p > 0.0 && p < 1.0) {
        return parameter("the asymmetry p must lie between 0 and 1");
    }
    let system = Penalized::new(c, lambda)?;
    let n = c.len();
    let mut w = vec![1.0; n];
    let mut z = Vec::new();
    let mut change = 1.0;
    let mut iterations = 0;
    while iterations < max_iterations.max(1) && change > 0.0 {
        z = system.solve(&w)?;
        iterations += 1;
        let mut moved = 0usize;
        for i in 0..n {
            let new = if system.rest[i] > z[i] { p } else { 1.0 - p };
            moved += usize::from(new != w[i]);
            w[i] = new;
        }
        change = moved as f64 / n as f64;
    }
    Ok(system.baseline(z, iterations, change == 0.0, change))
}

/// Asymmetrically reweighted penalized least squares (Baek, Park, Ahn and Choo, Analyst 140
/// (2015) 250): weights `1 / (1 + exp(2 (d - (2s - m)) / s))` with `d = y - z` and `m`, `s`
/// the mean and standard deviation of the negative `d`, so the noise level is estimated from
/// the data. Stops when the weights change by less than `tolerance` (relative 2-norm).
pub fn arpls(
    c: &Curve,
    lambda: f64,
    tolerance: f64,
    max_iterations: usize,
) -> Result<Baseline, Error> {
    let system = Penalized::new(c, lambda)?;
    let n = c.len();
    let mut w = vec![1.0; n];
    let mut z;
    let mut iterations = 0;
    loop {
        z = system.solve(&w)?;
        iterations += 1;
        let d: Vec<f64> = system.rest.iter().zip(&z).map(|(y, z)| y - z).collect();
        let negative: Vec<f64> = d.iter().copied().filter(|&v| v < 0.0).collect();
        // Fewer than two points below: the baseline follows the data, nothing to weigh.
        let spread = exodus_fit::summarize(&negative)
            .ok()
            .and_then(|s| s.std_dev.map(|sd| (s.mean, sd)));
        let Some((mean, sd)) = spread.filter(|&(_, sd)| sd > 0.0) else {
            return Ok(system.baseline(z, iterations, true, 0.0));
        };
        let next: Vec<f64> = d
            .iter()
            .map(|d| 1.0 / (1.0 + (2.0 * (d - (2.0 * sd - mean)) / sd).exp()))
            .collect();
        let change = relative_change(&w, &next);
        if change < tolerance || iterations >= max_iterations {
            return Ok(system.baseline(z, iterations, change < tolerance, change));
        }
        w = next;
    }
}

/// The lower convex hull of the points, joined by straight lines ("rubber band"): the
/// baseline never rises above the data and needs no setting. Kept duplicates are allowed.
pub fn rubber_band(c: &Curve) -> Result<Vec<f64>, Error> {
    c.require(2)?;
    let (x, y) = (c.x(), c.y());
    let mut hull: Vec<usize> = Vec::new();
    for i in 0..c.len() {
        while hull.len() > 1 {
            let (a, b) = (hull[hull.len() - 2], hull[hull.len() - 1]);
            // Drop b unless the path a, b, i turns upward.
            if (x[b] - x[a]) * (y[i] - y[a]) - (y[b] - y[a]) * (x[i] - x[a]) > 0.0 {
                break;
            }
            hull.pop();
        }
        // Of several points at one X only the lowest can be on the hull.
        match hull.last() {
            Some(&last) if x[last] == x[i] => {
                if y[i] < y[last] {
                    *hull.last_mut().expect("not empty") = i;
                }
            }
            _ => hull.push(i),
        }
    }
    let mut out = Vec::with_capacity(c.len());
    let mut s = 0;
    for &at in x {
        while s + 1 < hull.len() && x[hull[s + 1]] < at {
            s += 1;
        }
        let a = hull[s];
        out.push(match hull.get(s + 1) {
            Some(&b) => y[a] + (y[b] - y[a]) * (at - x[a]) / (x[b] - x[a]),
            None => y[a],
        });
    }
    Ok(out)
}

/// The points of a curve from `from` to `to`, as an index range.
fn region(c: &Curve, from: f64, to: f64) -> Result<std::ops::Range<usize>, Error> {
    if from.is_nan() || to.is_nan() || from >= to {
        return parameter("the lower limit must be below the upper limit");
    }
    let r = c.x().partition_point(|&x| x < from)..c.x().partition_point(|&x| x <= to);
    if r.len() < 3 {
        return Err(Error::TooFew {
            need: 3,
            have: r.len(),
        });
    }
    Ok(r)
}

/// A Shirley background.
#[derive(Clone, Debug)]
pub struct Shirley {
    /// `change` is the largest change of the last pass, relative to the step height.
    pub baseline: Baseline,
    /// Points of the region where the data lie below the background: more than a few means
    /// the limits are badly placed.
    pub n_below: usize,
}

/// The iterative Shirley background (Shirley, Phys. Rev. B 5 (1972) 4709; in the form of
/// Proctor and Sherwood, Anal. Chem. 54 (1982) 13) between `from` and `to`:
///
/// `B(x) = I(from) + (I(to) - I(from)) * Q(x) / Q(to)`, `Q(x) = integral_from^x (I - B)`
///
/// The formula is the same for a binding and a kinetic energy axis. The end intensities are
/// the means of `end_points` points at each limit (1 for the values at the limits).
/// Outside the limits the background is [`MISSING`].
pub fn shirley(
    c: &Curve,
    from: f64,
    to: f64,
    end_points: usize,
    tolerance: f64,
    max_iterations: usize,
) -> Result<Shirley, Error> {
    c.require_strict()?;
    let r = region(c, from, to)?;
    let (x, y) = (&c.x()[r.clone()], &c.y()[r.clone()]);
    let n = y.len();
    let k = end_points.clamp(1, n / 2);
    let left = y[..k].iter().sum::<f64>() / k as f64;
    let right = y[n - k..].iter().sum::<f64>() / k as f64;
    let mut b = vec![left.min(right); n];
    let mut q = vec![0.0; n];
    let mut change = f64::INFINITY;
    let mut iterations = 0;
    let height = (right - left).abs().max(f64::MIN_POSITIVE);
    while iterations < max_iterations && change > tolerance {
        for i in 1..n {
            q[i] = q[i - 1] + 0.5 * (x[i] - x[i - 1]) * (y[i] - b[i] + y[i - 1] - b[i - 1]);
        }
        let total = q[n - 1];
        if total.is_nan() || total <= 0.0 {
            return Err(Error::Undetermined(
                "no net intensity above the background between the limits: move them to the \
                 flat regions beside the peak"
                    .into(),
            ));
        }
        change = 0.0;
        for i in 0..n {
            let new = left + (right - left) * q[i] / total;
            change = f64::max(change, (new - b[i]).abs() / height);
            b[i] = new;
        }
        iterations += 1;
    }
    let slack = 1e-9 * height;
    let n_below = y.iter().zip(&b).filter(|(y, b)| **y < **b - slack).count();
    let mut values = vec![MISSING; c.len()];
    values[r].copy_from_slice(&b);
    Ok(Shirley {
        baseline: Baseline {
            values,
            iterations,
            converged: change <= tolerance,
            change,
        },
        n_below,
    })
}

/// Which way the energy axis runs, for [`tougaard`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnergyAxis {
    /// Binding energy: inelastic electrons appear at higher X.
    Binding,
    /// Kinetic energy: inelastic electrons appear at lower X.
    Kinetic,
}

/// How large the Tougaard cross section is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TougaardScale {
    /// A fixed `B` in eV squared (2866 for the universal cross section).
    Fixed(f64),
    /// `B` chosen so that the background meets the data at the high loss end of the region.
    MatchEnd,
}

/// The constant `C` of the universal cross section, in eV squared.
pub const TOUGAARD_C: f64 = 1643.0;

/// A Tougaard background and the `B` it used.
#[derive(Clone, Debug)]
pub struct Tougaard {
    pub values: Vec<f64>,
    pub b: f64,
}

/// The Tougaard background with the universal cross section (Tougaard, Surf. Interface Anal.
/// 11 (1988) 453), between `from` and `to` in eV:
///
/// `bg(E) = sum over lower loss energies E' of K(|E - E'|) J(E') dE'`, `K(T) = B T / (C + T^2)^2`
///
/// `J` is the data minus their value at the low loss limit, which is added back. The
/// integral is the trapezoid rule, quadratic in the number of points: regions over 30 000
/// points are refused. Outside the limits the background is [`MISSING`].
pub fn tougaard(
    c: &Curve,
    from: f64,
    to: f64,
    axis: EnergyAxis,
    scale: TougaardScale,
) -> Result<Tougaard, Error> {
    c.require_strict()?;
    let r = region(c, from, to)?;
    if r.len() > 30_000 {
        return parameter("a Tougaard region may hold at most 30 000 points");
    }
    let mut x = c.x()[r.clone()].to_vec();
    let mut y = c.y()[r.clone()].to_vec();
    // Work from the low loss end upward.
    if axis == EnergyAxis::Kinetic {
        x.reverse();
        y.reverse();
    }
    let n = x.len();
    let offset = y[0];
    let mut bg = vec![0.0; n];
    for i in 1..n {
        let k = |j: usize| {
            let t = (x[i] - x[j]).abs();
            let d = TOUGAARD_C + t * t;
            t / (d * d) * (y[j] - offset)
        };
        let mut sum = 0.0;
        let mut previous = k(0);
        for j in 1..=i {
            let here = k(j);
            sum += 0.5 * (x[j] - x[j - 1]).abs() * (previous + here);
            previous = here;
        }
        bg[i] = sum;
    }
    let b = match scale {
        TougaardScale::Fixed(b) => b,
        TougaardScale::MatchEnd => {
            if bg[n - 1].is_nan() || bg[n - 1] <= 0.0 {
                return Err(Error::Undetermined(
                    "no intensity above the low loss end to scale the background with".into(),
                ));
            }
            (y[n - 1] - offset) / bg[n - 1]
        }
    };
    let mut part: Vec<f64> = bg.iter().map(|v| offset + b * v).collect();
    if axis == EnergyAxis::Kinetic {
        part.reverse();
    }
    let mut values = vec![MISSING; c.len()];
    values[r].copy_from_slice(&part);
    Ok(Tougaard { values, b })
}

/// The area of a curve above a baseline, over the points where the baseline exists.
pub fn net_area(c: &Curve, baseline: &[f64]) -> Result<f64, Error> {
    if baseline.len() != c.len() {
        return Err(Error::Length {
            expected: c.len(),
            found: baseline.len(),
        });
    }
    let y: Vec<f64> = c
        .y()
        .iter()
        .zip(baseline)
        .map(|(y, b)| if *b == MISSING { MISSING } else { y - b })
        .collect();
    Ok(calculus::trapezoid(&Curve::new(
        c.x(),
        &y,
        Duplicates::Keep,
    )?))
}
