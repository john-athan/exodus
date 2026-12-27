//! Principal component analysis and k-means clustering.

use crate::util::{Moments, complete, need, sum};
use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcaMatrix {
    Covariance,
    /// Standardized columns.
    Correlation,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pca {
    /// Variance of each component, largest first.
    pub eigenvalues: Vec<f64>,
    /// Share of the total variance.
    pub explained: Vec<f64>,
    /// `loadings[c][v]`: the unit eigenvector of component `c`; its largest
    /// entry in size is positive.
    pub loadings: Vec<Vec<f64>>,
    /// `scores[c][row]` over the complete rows.
    pub scores: Vec<Vec<f64>>,
    pub means: Vec<f64>,
    /// Column SDs when standardized, else ones.
    pub scales: Vec<f64>,
    /// Input rows the scores belong to.
    pub rows: Vec<usize>,
    pub missing: usize,
}

/// Eigenvalues and eigenvectors of a symmetric matrix (cyclic Jacobi).
/// Returns `(values, vectors)` with `vectors[i]` for `values[i]`.
fn jacobi(mut a: Vec<f64>, n: usize) -> (Vec<f64>, Vec<Vec<f64>>) {
    let mut v = vec![0.0; n * n];
    for i in 0..n {
        v[i * n + i] = 1.0;
    }
    let norm: f64 = a.iter().map(|x| x * x).sum::<f64>().sqrt();
    for _ in 0..100 {
        let off: f64 = (0..n)
            .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
            .map(|(i, j)| a[i * n + j].powi(2))
            .sum::<f64>()
            .sqrt();
        if off <= 1e-15 * norm {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let apq = a[p * n + q];
                if apq == 0.0 {
                    continue;
                }
                let theta = (a[q * n + q] - a[p * n + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + theta.hypot(1.0));
                let c = 1.0 / t.hypot(1.0);
                let s = t * c;
                for k in 0..n {
                    let (x, y) = (a[k * n + p], a[k * n + q]);
                    a[k * n + p] = c * x - s * y;
                    a[k * n + q] = s * x + c * y;
                }
                for k in 0..n {
                    let (x, y) = (a[p * n + k], a[q * n + k]);
                    a[p * n + k] = c * x - s * y;
                    a[q * n + k] = s * x + c * y;
                    let (x, y) = (v[k * n + p], v[k * n + q]);
                    v[k * n + p] = c * x - s * y;
                    v[k * n + q] = s * x + c * y;
                }
            }
        }
    }
    let values = (0..n).map(|i| a[i * n + i]).collect();
    let vectors = (0..n)
        .map(|i| (0..n).map(|k| v[k * n + i]).collect())
        .collect();
    (values, vectors)
}

/// Principal components of the columns; a row with a missing value is left out.
pub fn pca(columns: &[&[f64]], matrix: PcaMatrix) -> Result<Pca> {
    let p = columns.len();
    need("columns", 2, p)?;
    if p > 200 {
        return crate::undefined("More than 200 columns.");
    }
    let (cols, missing) = complete(columns)?;
    let n = cols[0].len();
    need("complete rows", 2, n)?;
    let rows: Vec<usize> = (0..columns[0].len())
        .filter(|&i| !columns.iter().any(|c| crate::is_missing(c[i])))
        .collect();
    let mut means = Vec::new();
    let mut scales = Vec::new();
    let mut z = Vec::new();
    for c in &cols {
        let m = Moments::of(c);
        let scale = match matrix {
            PcaMatrix::Covariance => 1.0,
            PcaMatrix::Correlation => {
                if m.ss == 0.0 {
                    return Err(Error::NoSpread("The values of a column"));
                }
                m.sd()
            }
        };
        z.push(c.iter().map(|v| (v - m.mean) / scale).collect::<Vec<_>>());
        means.push(m.mean);
        scales.push(scale);
    }
    let mut cov = vec![0.0; p * p];
    for i in 0..p {
        for j in 0..=i {
            let v = sum(z[i].iter().zip(&z[j]).map(|(a, b)| a * b)) / (n - 1) as f64;
            cov[i * p + j] = v;
            cov[j * p + i] = v;
        }
    }
    let (values, vectors) = jacobi(cov, p);
    let mut order: Vec<usize> = (0..p).collect();
    order.sort_by(|&a, &b| values[b].total_cmp(&values[a]));
    let total: f64 = values.iter().sum();
    if !(total > 0.0) {
        return Err(Error::NoSpread("The values of every column"));
    }
    let eigenvalues: Vec<f64> = order.iter().map(|&i| values[i].max(0.0)).collect();
    let loadings: Vec<Vec<f64>> = order
        .iter()
        .map(|&i| {
            let v = &vectors[i];
            let big = v
                .iter()
                .fold(0.0f64, |m, &x| if x.abs() > m.abs() { x } else { m });
            v.iter().map(|x| x * big.signum()).collect()
        })
        .collect();
    let scores = loadings
        .iter()
        .map(|l| {
            (0..n)
                .map(|r| (0..p).map(|c| l[c] * z[c][r]).sum())
                .collect()
        })
        .collect();
    Ok(Pca {
        explained: eigenvalues.iter().map(|v| v / total).collect(),
        eigenvalues,
        loadings,
        scores,
        means,
        scales,
        rows,
        missing,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct KMeans {
    /// Cluster of each complete row, numbered by first appearance.
    pub labels: Vec<usize>,
    /// `centres[cluster][column]`.
    pub centres: Vec<Vec<f64>>,
    pub sizes: Vec<usize>,
    /// Sum of squared distances to the centres.
    pub within_ss: f64,
    pub total_ss: f64,
    /// False if the best run still moved after 300 rounds.
    pub converged: bool,
    pub rows: Vec<usize>,
    pub missing: usize,
}

/// The outcome of one start.
struct Run {
    ss: f64,
    labels: Vec<usize>,
    centres: Vec<Vec<f64>>,
    converged: bool,
}

/// SplitMix64: small, seeded, the same on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn dist2(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}

/// k-means by Lloyd's method: the best of 10 k-means++ starts from `seed`.
/// The columns are used as they are; standardize them first if their units
/// differ.
pub fn kmeans(columns: &[&[f64]], k: usize, seed: u64) -> Result<KMeans> {
    need("columns", 1, columns.len())?;
    need("clusters", 1, k)?;
    if k > 1000 {
        return crate::undefined("More than 1000 clusters.");
    }
    let (cols, missing) = complete(columns)?;
    let n = cols[0].len();
    need("complete rows", k, n)?;
    let rows: Vec<usize> = (0..columns[0].len())
        .filter(|&i| !columns.iter().any(|c| crate::is_missing(c[i])))
        .collect();
    let points: Vec<Vec<f64>> = (0..n)
        .map(|i| cols.iter().map(|c| c[i]).collect())
        .collect();
    let mut rng = Rng(seed);
    let mut best: Option<Run> = None;
    for _ in 0..10 {
        let mut centres = vec![points[(rng.next() * n as f64) as usize % n].clone()];
        let mut d: Vec<f64> = points.iter().map(|p| dist2(p, &centres[0])).collect();
        while centres.len() < k {
            let total: f64 = d.iter().sum();
            if !(total > 0.0) {
                return crate::undefined("There are fewer distinct points than clusters.");
            }
            let mut at = rng.next() * total;
            let mut pick = 0;
            for (i, &v) in d.iter().enumerate() {
                if v > 0.0 {
                    pick = i;
                    at -= v;
                    if at <= 0.0 {
                        break;
                    }
                }
            }
            centres.push(points[pick].clone());
            for (i, p) in points.iter().enumerate() {
                d[i] = d[i].min(dist2(p, &centres[centres.len() - 1]));
            }
        }
        let mut labels = vec![usize::MAX; n];
        let mut converged = false;
        for _ in 0..300 {
            let mut moved = false;
            for (i, p) in points.iter().enumerate() {
                let mut near = (f64::INFINITY, 0);
                for (c, centre) in centres.iter().enumerate() {
                    let v = dist2(p, centre);
                    if v < near.0 {
                        near = (v, c);
                    }
                }
                moved |= labels[i] != near.1;
                labels[i] = near.1;
            }
            if !moved {
                converged = true;
                break;
            }
            let mut sums = vec![vec![0.0; cols.len()]; k];
            let mut count = vec![0usize; k];
            for (p, &l) in points.iter().zip(&labels) {
                count[l] += 1;
                for (s, v) in sums[l].iter_mut().zip(p) {
                    *s += v;
                }
            }
            for c in 0..k {
                // An emptied cluster keeps its centre.
                if count[c] > 0 {
                    centres[c] = sums[c].iter().map(|s| s / count[c] as f64).collect();
                }
            }
        }
        let ss = sum(points
            .iter()
            .zip(&labels)
            .map(|(p, &l)| dist2(p, &centres[l])));
        if best.as_ref().is_none_or(|b| ss < b.ss * (1.0 - 1e-12)) {
            best = Some(Run {
                ss,
                labels,
                centres,
                converged,
            });
        }
    }
    let Some(Run {
        ss: within_ss,
        labels,
        centres,
        converged,
    }) = best
    else {
        return crate::undefined("No clustering was found.");
    };
    // Number the clusters in the order of their first row.
    let mut new = vec![usize::MAX; k];
    let mut order = Vec::new();
    for &l in &labels {
        if new[l] == usize::MAX {
            new[l] = order.len();
            order.push(l);
        }
    }
    if order.len() < k {
        return crate::undefined("A cluster stayed empty; try fewer clusters.");
    }
    let labels: Vec<usize> = labels.iter().map(|&l| new[l]).collect();
    let mut sizes = vec![0; k];
    labels.iter().for_each(|&l| sizes[l] += 1);
    Ok(KMeans {
        centres: order.iter().map(|&l| centres[l].clone()).collect(),
        labels,
        sizes,
        within_ss,
        total_ss: cols.iter().map(|c| Moments::of(c).ss).sum(),
        converged,
        rows,
        missing,
    })
}
