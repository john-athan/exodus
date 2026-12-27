//! Smoothing filters. A missing pixel stays missing; around it and at the edges the window holds
//! only the pixels that are there, and the weights are renormalized.

use crate::par;
use crate::{Error, Image, MAX_MEDIAN_RADIUS, MAX_RADIUS, MAX_SIGMA, MISSING, present};

/// The values with a zero at each missing pixel, and 1 for each present one, so that a weighted
/// sum of the two gives the weighted mean of the present pixels.
fn split(img: &Image) -> (Vec<f64>, Vec<f64>) {
    let v = |&v: &f64| if present(v) { v } else { 0.0 };
    let w = |&v: &f64| if present(v) { 1.0 } else { 0.0 };
    (
        img.data.iter().map(v).collect(),
        img.data.iter().map(w).collect(),
    )
}

/// `sum / weight` where the centre pixel has a value, else the pixel as it was.
fn quotient(img: &Image, sum: &[f64], weight: &[f64]) -> Image {
    let data = img
        .data
        .iter()
        .zip(sum.iter().zip(weight))
        .map(|(&v, (&s, &w))| if present(v) { s / w } else { v })
        .collect();
    img.with_data(data)
}

/// Gaussian smoothing with standard deviation `sigma` pixels, the kernel cut at `4 sigma`.
/// It is the exact two-dimensional normalized convolution, computed as two passes.
pub fn gaussian(img: &Image, sigma: f64) -> Result<Image, Error> {
    if !(sigma > 0.0 && sigma <= MAX_SIGMA) {
        return Err(Error::Parameter(
            "sigma must be above 0 and at most 100 pixels",
        ));
    }
    let r = (4.0 * sigma).ceil() as usize;
    let kernel: Vec<f64> = (0..=r)
        .map(|i| (-0.5 * (i as f64 / sigma).powi(2)).exp())
        .collect();
    let (w, h) = (img.width, img.height);
    // Each pass adds shifted copies of whole runs, which the compiler turns into vector code.
    let both = |data: &[f64]| {
        let mut across = vec![0.0; data.len()];
        par::rows(&mut across, w, |y, row| {
            let line = &data[y * w..(y + 1) * w];
            for d in 0..=r.min(w - 1) {
                add(&mut row[d..], &line[..w - d], kernel[d]);
                if d > 0 {
                    add(&mut row[..w - d], &line[d..], kernel[d]);
                }
            }
        });
        let mut down = vec![0.0; data.len()];
        par::rows(&mut down, w, |y, row| {
            for yy in y.saturating_sub(r)..(y + r + 1).min(h) {
                add(row, &across[yy * w..(yy + 1) * w], kernel[yy.abs_diff(y)]);
            }
        });
        down
    };
    let (values, weights) = split(img);
    Ok(quotient(img, &both(&values), &both(&weights)))
}

/// `out += k * line`.
fn add(out: &mut [f64], line: &[f64], k: f64) {
    for (o, v) in out.iter_mut().zip(line) {
        *o += k * v;
    }
}

/// The sum of the window `i - r ..= i + r`, cut at the ends, for every `i`. It adds a suffix of
/// one block of `2r + 1` to a prefix of the next and never subtracts, so no error builds up.
fn window_sums(
    line: &[f64],
    r: usize,
    out: &mut [f64],
    prefix: &mut Vec<f64>,
    suffix: &mut Vec<f64>,
) {
    let n = line.len();
    let block = 2 * r + 1;
    prefix.clear();
    suffix.clear();
    suffix.resize(n, 0.0);
    let mut run = 0.0;
    for (i, &v) in line.iter().enumerate() {
        run = if i % block == 0 { v } else { run + v };
        prefix.push(run);
    }
    for i in (0..n).rev() {
        run = if i % block == block - 1 || i == n - 1 {
            line[i]
        } else {
            run + line[i]
        };
        suffix[i] = run;
    }
    for (i, o) in out.iter_mut().enumerate().take(n) {
        let (a, b) = (i.saturating_sub(r), (i + r).min(n - 1));
        *o = if a / block == b / block {
            // Within one block: the block's start (cut window at the left) or its end.
            if a % block == 0 { prefix[b] } else { suffix[a] }
        } else {
            suffix[a] + prefix[b]
        };
    }
}

/// The mean of the square window of side `2 radius + 1`.
pub fn mean(img: &Image, radius: usize) -> Result<Image, Error> {
    if radius == 0 || radius > MAX_RADIUS {
        return Err(Error::Parameter("the radius must be 1 to 100 pixels"));
    }
    let (w, h) = (img.width, img.height);
    let pass = |data: &[f64], width: usize| {
        let mut out = vec![0.0; data.len()];
        par::rows(&mut out, width, |y, row| {
            let (mut p, mut s) = (Vec::new(), Vec::new());
            window_sums(
                &data[y * width..(y + 1) * width],
                radius,
                row,
                &mut p,
                &mut s,
            );
        });
        out
    };
    let both = |data: Vec<f64>| {
        let across = pass(&data, w);
        let down = pass(&par::transpose(&across, w, h), h);
        par::transpose(&down, h, w)
    };
    let (values, weights) = split(img);
    Ok(quotient(img, &both(values), &both(weights)))
}

/// The median of the square window of side `2 radius + 1`; of an even number of values, the mean
/// of the two middle ones.
pub fn median(img: &Image, radius: usize) -> Result<Image, Error> {
    if radius == 0 || radius > MAX_MEDIAN_RADIUS {
        return Err(Error::Parameter("the median radius must be 1 to 15 pixels"));
    }
    let (w, h) = (img.width, img.height);
    let mut out = vec![MISSING; img.data.len()];
    par::rows(&mut out, w, |y, row| {
        let side = 2 * radius + 1;
        let mut window = Vec::with_capacity(side * side);
        for (x, v) in row.iter_mut().enumerate() {
            let centre = img.at(x, y);
            if !present(centre) {
                *v = centre;
                continue;
            }
            window.clear();
            for yy in y.saturating_sub(radius)..(y + radius + 1).min(h) {
                let from = yy * w + x.saturating_sub(radius);
                let to = yy * w + (x + radius + 1).min(w);
                window.extend(img.data[from..to].iter().copied().filter(|&v| present(v)));
            }
            *v = median_of(&mut window);
        }
    });
    Ok(img.with_data(out))
}

fn median_of(v: &mut [f64]) -> f64 {
    let n = v.len();
    let (below, &mut upper, _) = v.select_nth_unstable_by(n / 2, f64::total_cmp);
    if n % 2 == 1 {
        return upper;
    }
    let lower = below.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (lower + upper) / 2.0
}
