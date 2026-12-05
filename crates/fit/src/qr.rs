//! Householder QR with column pivoting, in the MINPACK `qrfac` form.
//!
//! Column-major storage. On return the upper triangle of `a` holds `R`
//! (diagonal in `rdiag`), the Householder vectors sit below the diagonal.

use crate::real::Real;

/// Euclidean norm without overflow or underflow of the squares.
pub(crate) fn norm2<T: Real>(v: &[T]) -> T {
    let mut scale = T::zero();
    for &x in v {
        let a = x.abs();
        if a > scale {
            scale = a;
        }
    }
    if scale == T::zero() {
        return T::zero();
    }
    let mut s = T::zero();
    for &x in v {
        let t = x / scale;
        s = s + t * t;
    }
    scale * s.sqrt()
}

pub(crate) struct Qr<T: Real> {
    pub m: usize,
    pub n: usize,
    /// Column-major, `m * n`.
    pub a: Vec<T>,
    /// Permutation: column `j` of the factorisation is original column `perm[j]`.
    pub perm: Vec<usize>,
    /// Diagonal of `R` (signed).
    pub rdiag: Vec<T>,
    /// Norms of the original columns.
    pub colnorm: Vec<T>,
}

impl<T: Real> Qr<T> {
    pub fn factor(m: usize, n: usize, mut a: Vec<T>) -> Qr<T> {
        debug_assert_eq!(a.len(), m * n);
        let zero = T::zero();
        let one = T::from_f64(1.0);
        let mut colnorm = vec![zero; n];
        let mut rdiag = vec![zero; n];
        let mut wa = vec![zero; n];
        let mut perm: Vec<usize> = (0..n).collect();
        for j in 0..n {
            colnorm[j] = norm2(&a[j * m..(j + 1) * m]);
            rdiag[j] = colnorm[j];
            wa[j] = colnorm[j];
        }
        for j in 0..m.min(n) {
            let mut kmax = j;
            for k in j..n {
                if rdiag[k] > rdiag[kmax] {
                    kmax = k;
                }
            }
            if kmax != j {
                for i in 0..m {
                    a.swap(i + j * m, i + kmax * m);
                }
                rdiag[kmax] = rdiag[j];
                wa[kmax] = wa[j];
                perm.swap(j, kmax);
            }
            let mut ajnorm = norm2(&a[j + j * m..(j + 1) * m]);
            if ajnorm != zero {
                if a[j + j * m] < zero {
                    ajnorm = -ajnorm;
                }
                for i in j..m {
                    a[i + j * m] = a[i + j * m] / ajnorm;
                }
                a[j + j * m] = a[j + j * m] + one;
                for k in j + 1..n {
                    let mut sum = zero;
                    for i in j..m {
                        sum = sum + a[i + j * m] * a[i + k * m];
                    }
                    let temp = sum / a[j + j * m];
                    for i in j..m {
                        a[i + k * m] = a[i + k * m] - temp * a[i + j * m];
                    }
                    if rdiag[k] != zero {
                        let t = a[j + k * m] / rdiag[k];
                        let f = one - t * t;
                        let f = if f > zero { f } else { zero };
                        rdiag[k] = rdiag[k] * f.sqrt();
                        let r = rdiag[k] / wa[k];
                        if T::from_f64(0.05) * r * r <= T::from_f64(T::EPS) {
                            rdiag[k] = norm2(&a[j + 1 + k * m..(k + 1) * m]);
                            wa[k] = rdiag[k];
                        }
                    }
                }
            }
            rdiag[j] = -ajnorm;
        }
        Qr {
            m,
            n,
            a,
            perm,
            rdiag,
            colnorm,
        }
    }

    /// Overwrite `b` (length `m`) with `Qᵀ b`.
    pub fn apply_qt(&self, b: &mut [T]) {
        let m = self.m;
        let zero = T::zero();
        for j in 0..m.min(self.n) {
            let d = self.a[j + j * m];
            if d != zero {
                let mut sum = zero;
                for i in j..m {
                    sum = sum + self.a[i + j * m] * b[i];
                }
                let temp = -sum / d;
                for i in j..m {
                    b[i] = b[i] + self.a[i + j * m] * temp;
                }
            }
        }
    }

    /// `R[i][j]` for `i <= j`.
    pub fn r(&self, i: usize, j: usize) -> T {
        if i == j {
            self.rdiag[j]
        } else {
            self.a[i + j * self.m]
        }
    }

    /// Number of diagonal entries of `R` above `tol * |R00|`.
    pub fn rank(&self, tol: f64) -> usize {
        let k = self.m.min(self.n);
        if k == 0 {
            return 0;
        }
        let top = self.rdiag[0].abs();
        let cut = top * T::from_f64(tol);
        (0..k).take_while(|&i| self.rdiag[i].abs() > cut).count()
    }

    /// Reciprocal 1-norm condition number of `R` (equal to that of the
    /// factored matrix up to a factor of `n`), 0 if `R` is singular.
    pub fn rcond(&self) -> f64 {
        let k = self.m.min(self.n);
        if k == 0 || k < self.n {
            return 0.0;
        }
        let zero = T::zero();
        if (0..k).any(|i| self.rdiag[i] == zero) {
            return 0.0;
        }
        let one = T::from_f64(1.0);
        let mut rinv = vec![zero; k * k];
        for j in 0..k {
            rinv[j * k + j] = one / self.rdiag[j];
            for i in (0..j).rev() {
                let mut s = zero;
                for l in i + 1..=j {
                    s = s + self.r(i, l) * rinv[l * k + j];
                }
                rinv[i * k + j] = -s / self.rdiag[i];
            }
        }
        let (mut nr, mut ni) = (0.0_f64, 0.0_f64);
        for j in 0..k {
            let mut cr = zero;
            let mut ci = zero;
            for i in 0..=j {
                cr = cr + self.r(i, j).abs();
                ci = ci + rinv[i * k + j].abs();
            }
            nr = nr.max(cr.to_f64());
            ni = ni.max(ci.to_f64());
        }
        1.0 / (nr * ni)
    }

    /// Solve `R[0..k,0..k] z = rhs[0..k]` by back substitution.
    pub fn solve_r(&self, k: usize, rhs: &[T]) -> Vec<T> {
        let mut z = rhs[..k].to_vec();
        for j in (0..k).rev() {
            z[j] = z[j] / self.rdiag[j];
            for i in 0..j {
                z[i] = z[i] - self.r(i, j) * z[j];
            }
        }
        z
    }

    /// `(RᵀR)⁻¹` restricted to the leading `k x k` block, in pivoted order
    /// (row-major `k*k`).
    pub fn inv_rtr(&self, k: usize) -> Vec<T> {
        let zero = T::zero();
        let one = T::from_f64(1.0);
        // Rinv, upper triangular, row-major.
        let mut rinv = vec![zero; k * k];
        for j in 0..k {
            rinv[j * k + j] = one / self.rdiag[j];
            for i in (0..j).rev() {
                let mut s = zero;
                for l in i + 1..=j {
                    s = s + self.r(i, l) * rinv[l * k + j];
                }
                rinv[i * k + j] = -s / self.rdiag[i];
            }
        }
        let mut c = vec![zero; k * k];
        for i in 0..k {
            for j in i..k {
                let mut s = zero;
                for l in j..k {
                    s = s + rinv[i * k + l] * rinv[j * k + l];
                }
                c[i * k + j] = s;
                c[j * k + i] = s;
            }
        }
        c
    }
}
