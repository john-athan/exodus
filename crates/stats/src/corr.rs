//! Correlation: Pearson, Spearman, Kendall and the correlation matrix.

use crate::dist::{norm_quantile, norm_two_sided_p, t_two_sided_p};
use crate::normality::normality_check;
use crate::util::{Moments, check_level, complete, need, ranks, sum, tie_sum};
use crate::{Alternative, Df, Error, Estimate, Interval, Method, Result, Test};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Correlation {
    Pearson,
    Spearman,
    /// Tau-b.
    Kendall,
}

fn pearson_r(x: &[f64], y: &[f64]) -> Result<f64> {
    let (mx, my) = (Moments::of(x), Moments::of(y));
    if mx.ss == 0.0 {
        return Err(Error::NoSpread("The x values"));
    }
    if my.ss == 0.0 {
        return Err(Error::NoSpread("The y values"));
    }
    let sxy = sum(x.iter().zip(y).map(|(a, b)| (a - mx.mean) * (b - my.mean)));
    Ok((sxy / (mx.ss.sqrt() * my.ss.sqrt())).clamp(-1.0, 1.0))
}

/// Interval on Fisher's z scale with standard error `se`.
fn fisher_ci(r: f64, se: f64, level: f64) -> Interval {
    let z = r.atanh();
    let h = norm_quantile(0.5 + 0.5 * level) * se;
    if z.is_infinite() {
        return Interval {
            lo: r,
            hi: r,
            level,
        };
    }
    Interval {
        lo: (z - h).tanh(),
        hi: (z + h).tanh(),
        level,
    }
}

/// Number of exchanges a merge sort needs to order `v`.
fn swaps(v: &mut [f64], buf: &mut Vec<f64>) -> u64 {
    let n = v.len();
    if n < 2 {
        return 0;
    }
    let mid = n / 2;
    let mut count = swaps(&mut v[..mid], buf) + swaps(&mut v[mid..], buf);
    buf.clear();
    let (mut i, mut j) = (0, mid);
    while i < mid && j < n {
        if v[j] < v[i] {
            count += (mid - i) as u64;
            buf.push(v[j]);
            j += 1;
        } else {
            buf.push(v[i]);
            i += 1;
        }
    }
    buf.extend_from_slice(&v[i..mid]);
    buf.extend_from_slice(&v[j..n]);
    v.copy_from_slice(buf);
    count
}

/// Exact two-sided p of Kendall's test without ties, from the distribution of
/// the number of inversions of a random permutation.
fn kendall_exact_p(n: usize, discordant: u64) -> f64 {
    let max = n * (n - 1) / 2;
    let mut dist = vec![0.0f64; max + 1];
    dist[0] = 1.0;
    for i in 2..=n {
        let mut next = vec![0.0; max + 1];
        let mut window = 0.0;
        for k in 0..=max {
            window += dist[k];
            if k >= i {
                window -= dist[k - i];
            }
            next[k] = window / i as f64;
        }
        dist = next;
    }
    let d = (discordant as usize).min(max - discordant as usize);
    (2.0 * sum(dist[..=d].iter().copied())).min(1.0)
}

/// Two-sided p of Spearman's rho over every pairing of the two sets of
/// (mid)ranks.
fn spearman_exact_p(x: &[f64], y: &[f64]) -> f64 {
    let n = x.len();
    let mid = (n as f64 + 1.0) / 2.0;
    let score = |y: &[f64]| sum(x.iter().zip(y).map(|(a, b)| (a - mid) * (b - mid)));
    let observed = score(y).abs() - 1e-9;
    // Heap's algorithm over the orderings of y.
    let mut y = y.to_vec();
    let mut c = vec![0; n];
    let (mut hits, mut total) = (u64::from(score(&y).abs() >= observed), 1u64);
    let mut i = 1;
    while i < n {
        if c[i] < i {
            y.swap(if i % 2 == 0 { 0 } else { c[i] }, i);
            total += 1;
            hits += u64::from(score(&y).abs() >= observed);
            c[i] += 1;
            i = 1;
        } else {
            c[i] = 0;
            i += 1;
        }
    }
    hits as f64 / total as f64
}

struct Kendall {
    tau: f64,
    p: f64,
    method: Method,
    z: f64,
}

fn kendall(x: &[f64], y: &[f64]) -> Result<Kendall> {
    let n = x.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_unstable_by(|&a, &b| x[a].total_cmp(&x[b]).then(y[a].total_cmp(&y[b])));
    let pairs = |t: u64| t * (t - 1) / 2;
    // Pairs tied in x, and tied in both.
    let (mut tx, mut txy) = (0u64, 0u64);
    let mut x_runs = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n {
        while j < n && x[order[j]] == x[order[i]] {
            j += 1;
        }
        tx += pairs((j - i) as u64);
        if j - i > 1 {
            x_runs.push(j - i);
        }
        let mut a = i;
        while a < j {
            let mut b = a + 1;
            while b < j && y[order[b]] == y[order[a]] {
                b += 1;
            }
            txy += pairs((b - a) as u64);
            a = b;
        }
        i = j;
    }
    let mut ys: Vec<f64> = order.iter().map(|&i| y[i]).collect();
    let discordant = swaps(&mut ys, &mut Vec::with_capacity(n));
    let (_, y_runs) = ranks(y);
    let ty: u64 = y_runs.iter().map(|&t| pairs(t as u64)).sum();
    let n0 = pairs(n as u64);
    if tx == n0 {
        return Err(Error::NoSpread("The x values"));
    }
    if ty == n0 {
        return Err(Error::NoSpread("The y values"));
    }
    // Concordant minus discordant.
    let s = (n0 - tx - ty + txy) as f64 - 2.0 * discordant as f64;
    let tau = (s / (((n0 - tx) as f64).sqrt() * ((n0 - ty) as f64).sqrt())).clamp(-1.0, 1.0);
    let nf = n as f64;
    let v =
        |runs: &[usize], f: &dyn Fn(f64) -> f64| -> f64 { runs.iter().map(|&t| f(t as f64)).sum() };
    let v0 = nf * (nf - 1.0) * (2.0 * nf + 5.0);
    let vt = v(&x_runs, &|t| t * (t - 1.0) * (2.0 * t + 5.0));
    let vu = v(&y_runs, &|t| t * (t - 1.0) * (2.0 * t + 5.0));
    let v1 =
        v(&x_runs, &|t| t * (t - 1.0)) * v(&y_runs, &|t| t * (t - 1.0)) / (2.0 * nf * (nf - 1.0));
    let v2 = if n > 2 {
        v(&x_runs, &|t| t * (t - 1.0) * (t - 2.0)) * v(&y_runs, &|t| t * (t - 1.0) * (t - 2.0))
            / (9.0 * nf * (nf - 1.0) * (nf - 2.0))
    } else {
        0.0
    };
    let var = (v0 - vt - vu) / 18.0 + v1 + v2;
    let z = s / var.sqrt();
    let exact = x_runs.is_empty() && tie_sum(&y_runs) == 0.0 && n <= 50;
    let (p, method) = if exact {
        (kendall_exact_p(n, discordant), Method::Exact)
    } else {
        (norm_two_sided_p(z), Method::NormalApproximation)
    };
    Ok(Kendall { tau, p, method, z })
}

/// Correlation of two columns, pairwise complete. Needs 3 pairs. The interval
/// is Fisher's for Pearson (from 4 pairs), Bonett and Wright's for Spearman and
/// Fieller's for Kendall (from 5 pairs).
pub fn correlation(x: &[f64], y: &[f64], kind: Correlation, level: f64) -> Result<Test> {
    check_level(level)?;
    let (cols, missing) = complete(&[x, y])?;
    let (x, y) = (&cols[0], &cols[1]);
    let n = x.len();
    need("complete pairs", 3, n)?;
    let nf = n as f64;
    let df = nf - 2.0;
    let t_of = |r: f64| r * (df / ((1.0 - r) * (1.0 + r))).sqrt();
    let test = |name, method, statistic_name, statistic, dfs, p, effect: Estimate| Test {
        name,
        method,
        statistic_name,
        statistic,
        df: dfs,
        p,
        alternative: Alternative::TwoSided,
        estimate: Some(effect.clone()),
        effect: Some(effect),
        n: vec![n],
        missing,
        checks: Vec::new(),
    };
    Ok(match kind {
        Correlation::Pearson => {
            let r = pearson_r(x, y)?;
            let t = t_of(r);
            let mut e = Estimate::new("Pearson r", r);
            if n >= 4 {
                e.ci = Some(fisher_ci(r, 1.0 / (nf - 3.0).sqrt(), level));
            }
            let mut out = test(
                "Pearson correlation",
                Method::Distribution,
                "t",
                t,
                Df::One(df),
                t_two_sided_p(t, df),
                e,
            );
            out.checks = vec![normality_check(x, Some(0)), normality_check(y, Some(1))];
            out
        }
        Correlation::Spearman => {
            let (rx, ry) = (ranks(x).0, ranks(y).0);
            let r = pearson_r(&rx, &ry)?;
            let t = t_of(r);
            let mut e = Estimate::new("Spearman rho", r);
            if n >= 4 {
                e.ci = Some(fisher_ci(
                    r,
                    ((1.0 + 0.5 * r * r) / (nf - 3.0)).sqrt(),
                    level,
                ));
            }
            let (p, method) = if n <= 9 {
                (spearman_exact_p(&rx, &ry), Method::Exact)
            } else {
                (t_two_sided_p(t, df), Method::Approximation)
            };
            test(
                "Spearman rank correlation",
                method,
                "t",
                t,
                Df::One(df),
                p,
                e,
            )
        }
        Correlation::Kendall => {
            let k = kendall(x, y)?;
            let mut e = Estimate::new("Kendall tau-b", k.tau);
            if n >= 5 {
                e.ci = Some(fisher_ci(k.tau, (0.437 / (nf - 4.0)).sqrt(), level));
            }
            test(
                "Kendall rank correlation",
                k.method,
                "z",
                k.z,
                Df::None,
                k.p,
                e,
            )
        }
    })
}

/// Every pair of columns, each pairwise complete. `cells[i][j]` for `i != j`;
/// the diagonal is `None`.
pub fn correlation_matrix(
    columns: &[&[f64]],
    kind: Correlation,
    level: f64,
) -> Result<Vec<Vec<Option<Result<Test>>>>> {
    let k = columns.len();
    need("columns", 2, k)?;
    if k > 200 {
        return crate::undefined("More than 200 columns.");
    }
    let mut cells: Vec<Vec<Option<Result<Test>>>> = vec![vec![None; k]; k];
    for i in 0..k {
        for j in i + 1..k {
            let r = correlation(columns[i], columns[j], kind, level);
            cells[j][i] = Some(r.clone());
            cells[i][j] = Some(r);
        }
    }
    Ok(cells)
}
