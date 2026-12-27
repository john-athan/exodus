//! Numbers read from a picture: a region's statistics, a histogram, a line profile, a
//! threshold.

use crate::{Error, Image, MISSING, present};

/// A rectangle of pixels: columns `left..right`, rows `top..bottom`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}

impl Region {
    pub fn all(img: &Image) -> Region {
        Region {
            left: 0,
            top: 0,
            right: img.width,
            bottom: img.height,
        }
    }

    pub fn width(&self) -> usize {
        self.right.saturating_sub(self.left)
    }

    pub fn height(&self) -> usize {
        self.bottom.saturating_sub(self.top)
    }

    /// The part of the region that lies on the picture.
    pub(crate) fn within(self, img: &Image) -> Result<Region, Error> {
        let r = Region {
            left: self.left.min(img.width),
            top: self.top.min(img.height),
            right: self.right.min(img.width),
            bottom: self.bottom.min(img.height),
        };
        if r.width() == 0 || r.height() == 0 {
            return Err(Error::Empty);
        }
        Ok(r)
    }
}

/// What the pixels of a region say. `count` pixels have a value and `missing` have none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Statistics {
    pub count: usize,
    pub missing: usize,
    pub sum: f64,
    pub mean: f64,
    /// The sample standard deviation (`n - 1`); `MISSING` for one value.
    pub sd: f64,
    pub min: f64,
    pub max: f64,
    /// The area of the `count` pixels in axis units (x unit times y unit).
    pub area: f64,
}

pub fn statistics(img: &Image, region: Region) -> Result<Statistics, Error> {
    let r = region.within(img)?;
    let (mut count, mut missing) = (0usize, 0usize);
    let (mut sum, mut mean, mut m2) = (0.0, 0.0, 0.0);
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    for y in r.top..r.bottom {
        for &v in &img.data[y * img.width + r.left..y * img.width + r.right] {
            if !present(v) {
                missing += 1;
                continue;
            }
            count += 1;
            sum += v;
            // Welford: the variance without the difference of two large sums.
            let d = v - mean;
            mean += d / count as f64;
            m2 += d * (v - mean);
            min = min.min(v);
            max = max.max(v);
        }
    }
    if count == 0 {
        return Err(Error::NoValues);
    }
    Ok(Statistics {
        count,
        missing,
        sum,
        mean,
        sd: if count > 1 {
            (m2 / (count - 1) as f64).sqrt()
        } else {
            MISSING
        },
        min,
        max,
        area: count as f64 * (img.step_x() * img.step_y()).abs(),
    })
}

/// Counts of values in bins of equal width. Bin `i` holds `edges[i] <= v < edges[i + 1]`, the
/// last one also its upper edge.
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    pub edges: Vec<f64>,
    pub counts: Vec<u64>,
}

impl Histogram {
    pub fn centres(&self) -> Vec<f64> {
        self.edges.windows(2).map(|e| (e[0] + e[1]) / 2.0).collect()
    }
}

pub fn histogram(img: &Image, region: Region, bins: usize) -> Result<Histogram, Error> {
    if bins == 0 || bins > 65_536 {
        return Err(Error::Parameter("a histogram has 1 to 65536 bins"));
    }
    let r = region.within(img)?;
    let rows = || {
        (r.top..r.bottom)
            .flat_map(move |y| &img.data[y * img.width + r.left..y * img.width + r.right])
            .copied()
            .filter(|&v| present(v))
    };
    let (mut lo, mut hi) = rows().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
        (a.min(v), b.max(v))
    });
    if lo > hi {
        return Err(Error::NoValues);
    }
    if lo == hi {
        (lo, hi) = (lo - 0.5, hi + 0.5);
    }
    let width = (hi - lo) / bins as f64;
    let mut counts = vec![0u64; bins];
    for v in rows() {
        let i = (((v - lo) / width) as usize).min(bins - 1);
        counts[i] += 1;
    }
    let mut edges: Vec<f64> = (0..bins).map(|i| lo + width * i as f64).collect();
    edges.push(hi);
    Ok(Histogram { edges, counts })
}

/// Otsu's threshold: the split into two classes with the largest variance between them. The
/// values are counted in 65536 bins over their range (every level of integer data with a range
/// below 65536 has its own). The result is the largest value of the lower class, so that
/// `value > threshold` picks the upper class.
pub fn otsu_threshold(img: &Image) -> Result<f64, Error> {
    let (lo, hi) = img.range().ok_or(Error::NoValues)?;
    if lo == hi {
        return Err(Error::Parameter("every pixel has the same value"));
    }
    let integers = hi - lo < 65_536.0 && img.data.iter().all(|&v| !present(v) || v.fract() == 0.0);
    let bins = if integers {
        (hi - lo) as usize + 1
    } else {
        65_536
    };
    let scale = if integers {
        1.0
    } else {
        bins as f64 / (hi - lo)
    };
    // Per bin: how many, their sum, the largest.
    let mut h = vec![(0u64, 0.0f64, f64::NEG_INFINITY); bins];
    for &v in img.data.iter().filter(|&&v| present(v)) {
        let b = &mut h[(((v - lo) * scale) as usize).min(bins - 1)];
        b.0 += 1;
        b.1 += v - lo;
        b.2 = b.2.max(v);
    }
    let (n, total) = h.iter().fold((0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
    let (mut below, mut sum) = (0u64, 0.0);
    // The best split so far: its variance between the classes, and the value below it.
    let mut best = (0.0, lo);
    for &(count, s, max) in &h {
        if count == 0 {
            continue;
        }
        below += count;
        sum += s;
        let above = n - below;
        if above == 0 {
            break;
        }
        let d = sum / below as f64 - (total - sum) / above as f64;
        let between = below as f64 * above as f64 * d * d;
        if between > best.0 {
            best = (between, max);
        }
    }
    Ok(best.1)
}

/// 1 where the value is above `above`, 0 elsewhere, missing where the pixel is.
pub fn threshold(img: &Image, above: f64) -> Result<Image, Error> {
    if !above.is_finite() {
        return Err(Error::Parameter("the threshold must be a number"));
    }
    let mask = |&v: &f64| match present(v) {
        true => f64::from(u8::from(v > above)),
        false => MISSING,
    };
    Ok(img.with_data(img.data.iter().map(mask).collect()))
}

/// One point of a line profile: how far along the line in axis units, the place in pixels, and
/// the value there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfilePoint {
    pub distance: f64,
    pub column: f64,
    pub row: f64,
    pub value: f64,
}

/// The values along the line from `from` to `to`, given as `(column, row)` with pixel centres at
/// whole numbers. Points are one pixel apart or less, the two ends included. Between pixels the
/// value is bilinear; it is missing when a pixel it needs is. With `width` above 1 each point is
/// the mean of that many samples one pixel apart across the line, of those that have a value.
pub fn line_profile(
    img: &Image,
    from: (f64, f64),
    to: (f64, f64),
    width: usize,
) -> Result<Vec<ProfilePoint>, Error> {
    let (dc, dr) = (to.0 - from.0, to.1 - from.1);
    let length = dc.hypot(dr);
    if !(length > 0.0 && length <= 1e7) {
        return Err(Error::Parameter("a profile needs two different points"));
    }
    if width == 0 || width > 1000 {
        return Err(Error::Parameter("the width must be 1 to 1000 pixels"));
    }
    let steps = length.ceil() as usize;
    let normal = (-dr / length, dc / length);
    let units = (dc * img.step_x()).hypot(dr * img.step_y());
    let points = (0..=steps).map(|i| {
        let t = i as f64 / steps as f64;
        let (c, r) = (from.0 + dc * t, from.1 + dr * t);
        let (mut sum, mut n) = (0.0, 0);
        for k in 0..width {
            let off = k as f64 - (width - 1) as f64 / 2.0;
            if let Some(v) = sample(img, c + normal.0 * off, r + normal.1 * off) {
                sum += v;
                n += 1;
            }
        }
        ProfilePoint {
            distance: units * t,
            column: c,
            row: r,
            value: if n > 0 { sum / n as f64 } else { MISSING },
        }
    });
    Ok(points.collect())
}

/// Bilinear value at a place in pixels; `None` outside the outermost pixel centres or next to a
/// missing pixel that would count.
fn sample(img: &Image, c: f64, r: f64) -> Option<f64> {
    // A rounding error at the last centre must not drop the point.
    let inside = |v: f64, n: usize| {
        (-1e-9..=(n - 1) as f64 + 1e-9)
            .contains(&v)
            .then(|| v.clamp(0.0, (n - 1) as f64))
    };
    let (c, r) = (inside(c, img.width)?, inside(r, img.height)?);
    let (c0, r0) = (c.floor() as usize, r.floor() as usize);
    let (fc, fr) = (c - c0 as f64, r - r0 as f64);
    let mut sum = 0.0;
    for (cc, rr, w) in [
        (c0, r0, (1.0 - fc) * (1.0 - fr)),
        (c0 + 1, r0, fc * (1.0 - fr)),
        (c0, r0 + 1, (1.0 - fc) * fr),
        (c0 + 1, r0 + 1, fc * fr),
    ] {
        if w > 1e-12 {
            let v = img.at(cc, rr);
            if !present(v) {
                return None;
            }
            sum += w * v;
        }
    }
    Some(sum)
}
