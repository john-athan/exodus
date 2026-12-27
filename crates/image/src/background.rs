//! Slowly varying background: a fitted plane, or a surface rolled under the data.

use crate::par;
use crate::{Error, Image, MISSING, present};

/// `z = offset + per_column * column + per_row * row`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub offset: f64,
    pub per_column: f64,
    pub per_row: f64,
}

impl Plane {
    pub fn at(&self, column: usize, row: usize) -> f64 {
        self.offset + self.per_column * column as f64 + self.per_row * row as f64
    }
}

/// The least-squares plane through every present pixel.
pub fn fit_plane(img: &Image) -> Result<Plane, Error> {
    let (mut n, mut mc, mut mr, mut mz) = (0.0, 0.0, 0.0, 0.0);
    let pixels = || {
        img.data
            .iter()
            .enumerate()
            .filter(|p| present(*p.1))
            .map(|(i, &v)| ((i % img.width) as f64, (i / img.width) as f64, v))
    };
    for (c, r, z) in pixels() {
        n += 1.0;
        mc += c;
        mr += r;
        mz += z;
    }
    if n == 0.0 {
        return Err(Error::NoValues);
    }
    (mc, mr, mz) = (mc / n, mr / n, mz / n);
    let (mut cc, mut rr, mut cr, mut cz, mut rz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (c, r, z) in pixels() {
        let (c, r, z) = (c - mc, r - mr, z - mz);
        cc += c * c;
        rr += r * r;
        cr += c * r;
        cz += c * z;
        rz += r * z;
    }
    let det = cc * rr - cr * cr;
    // One row or one column of pixels tilts in one direction only.
    let (a, b) = if det > 1e-9 * cc.max(1.0) * rr.max(1.0) {
        ((cz * rr - rz * cr) / det, (rz * cc - cz * cr) / det)
    } else if cc >= rr && cc > 0.0 {
        (cz / cc, 0.0)
    } else if rr > 0.0 {
        (0.0, rz / rr)
    } else {
        (0.0, 0.0)
    };
    Ok(Plane {
        offset: mz - a * mc - b * mr,
        per_column: a,
        per_row: b,
    })
}

/// The fitted plane as a picture, to subtract or to look at.
pub fn plane_background(img: &Image) -> Result<Image, Error> {
    let p = fit_plane(img)?;
    let data = (0..img.data.len())
        .map(|i| p.at(i % img.width, i / img.width))
        .collect();
    Ok(img.with_data(data))
}

/// The value of one step of height in [`rolling_ball`] when none is given: a 255th of the
/// picture's range, so that the background does not depend on the unit or the zero of the data.
/// For 8-bit data that spans 0 to 255 it is one grey level, as in ImageJ.
pub fn rolling_ball_unit(img: &Image) -> f64 {
    match img.range() {
        Some((a, b)) if b > a => (b - a) / 255.0,
        _ => 1.0,
    }
}

/// The background a ball of `radius` pixels traces rolling under the data, taken as the
/// paraboloid that fits the ball at its apex: `height = distance^2 / (2 radius)` in steps of
/// `unit` (a grayscale opening with that shape, exact and as fast for any radius). A missing
/// pixel does not hold the surface down, and stays missing. With `dark_on_light` the ball rolls
/// over the data instead.
pub fn rolling_ball(
    img: &Image,
    radius: f64,
    unit: f64,
    dark_on_light: bool,
) -> Result<Image, Error> {
    if !(1.0..=1e5).contains(&radius) {
        return Err(Error::Parameter(
            "the ball radius must be 1 to 100000 pixels",
        ));
    }
    if !(unit > 0.0 && unit.is_finite()) {
        return Err(Error::Parameter("the height step must be above 0"));
    }
    if !img.data.iter().any(|&v| present(v)) {
        return Err(Error::NoValues);
    }
    let a = unit / (2.0 * radius);
    let sign = if dark_on_light { -1.0 } else { 1.0 };
    let f: Vec<f64> = img
        .data
        .iter()
        .map(|&v| if present(v) { sign * v } else { f64::INFINITY })
        .collect();
    // Erosion: the highest the ball's apex may stand. Dilation: the surface the ball reaches,
    // the same transform of the negated erosion.
    let mut low = transform(&f, img.width, img.height, a);
    for v in &mut low {
        *v = if v.is_finite() { -*v } else { f64::INFINITY };
    }
    let high = transform(&low, img.width, img.height, a);
    let data = img
        .data
        .iter()
        .zip(high)
        .map(|(&v, b)| if present(v) { sign * -b } else { MISSING })
        .collect();
    Ok(img.with_data(data))
}

/// `min over q of f(q) + a |p - q|^2` for every pixel `p`: rows, then columns.
fn transform(f: &[f64], width: usize, height: usize, a: f64) -> Vec<f64> {
    let pass = |data: &[f64], width: usize| {
        let mut out = vec![0.0; data.len()];
        par::rows(&mut out, width, |y, row| {
            lower_envelope(&data[y * width..(y + 1) * width], a, row);
        });
        out
    };
    let across = pass(f, width);
    let down = pass(&par::transpose(&across, width, height), height);
    par::transpose(&down, height, width)
}

/// The one-dimensional transform as the lower envelope of parabolas (Felzenszwalb and
/// Huttenlocher, "Distance transforms of sampled functions", 2012). Infinite `f` hold nothing.
fn lower_envelope(f: &[f64], a: f64, out: &mut [f64]) {
    // The parabolas of the envelope and where each one starts to be the lowest.
    let mut at: Vec<(usize, f64)> = Vec::new();
    for (q, &fq) in f.iter().enumerate() {
        if !fq.is_finite() {
            continue;
        }
        let mut from = f64::NEG_INFINITY;
        while let Some(&(v, start)) = at.last() {
            let (qf, vf) = (q as f64, v as f64);
            from = ((fq - f[v]) / a + qf * qf - vf * vf) / (2.0 * (qf - vf));
            if from > start {
                break;
            }
            at.pop();
            from = f64::NEG_INFINITY;
        }
        at.push((q, from));
    }
    let mut k = 0;
    for (p, o) in out.iter_mut().enumerate() {
        while at.get(k + 1).is_some_and(|n| n.1 <= p as f64) {
            k += 1;
        }
        *o = match at.get(k) {
            Some(&(q, _)) => f[q] + a * (p as f64 - q as f64).powi(2),
            None => f64::INFINITY,
        };
    }
}
