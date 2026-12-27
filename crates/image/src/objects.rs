//! Connected objects of a mask, and what each one measures.

use crate::{Error, Image, present};

/// One connected object.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Object {
    /// Pixels of the object.
    pub pixels: usize,
    /// `pixels` in axis units (x unit times y unit).
    pub area: f64,
    /// The centre of its pixels, as `(column, row)` and in axis units.
    pub centre: (f64, f64),
    pub position: (f64, f64),
    /// The diameter of the circle of the same area, in the axis unit (for pixels of equal x and
    /// y step).
    pub diameter: f64,
    /// Mean and sum of the measured picture over the object's pixels that have a value.
    pub mean: f64,
    pub sum: f64,
    /// Whether it reaches the edge of the picture, so that part of it may be cut off.
    pub touches_edge: bool,
}

/// The connected objects of `mask` (pixels with a value other than 0), measured on `of`, in the
/// order of their first pixel reading row by row. Pixels that touch at a corner belong together
/// when `corners` is set. Objects below `min_pixels` are left out.
pub fn objects(
    mask: &Image,
    of: &Image,
    corners: bool,
    min_pixels: usize,
) -> Result<Vec<Object>, Error> {
    mask.check_same_size(of)?;
    let (w, h) = (mask.width, mask.height);
    if w.checked_mul(h).is_none_or(|n| n >= u32::MAX as usize) {
        return Err(Error::Parameter("the picture is too large"));
    }
    let on = |i: usize| present(mask.data[i]) && mask.data[i] != 0.0;
    // Union-find over the pixels; the root of a set is its first pixel.
    let mut parent: Vec<u32> = (0..(w * h) as u32).collect();
    fn root(p: &mut [u32], mut i: u32) -> u32 {
        while p[i as usize] != i {
            p[i as usize] = p[p[i as usize] as usize];
            i = p[i as usize];
        }
        i
    }
    for r in 0..h {
        for c in 0..w {
            let i = r * w + c;
            if !on(i) {
                continue;
            }
            let mut join = |j: usize| {
                if on(j) {
                    let (a, b) = (root(&mut parent, i as u32), root(&mut parent, j as u32));
                    parent[a.max(b) as usize] = a.min(b);
                }
            };
            if c > 0 {
                join(i - 1);
            }
            if r > 0 {
                join(i - w);
                if corners && c > 0 {
                    join(i - w - 1);
                }
                if corners && c + 1 < w {
                    join(i - w + 1);
                }
            }
        }
    }
    struct Sum {
        pixels: usize,
        c: f64,
        r: f64,
        values: usize,
        sum: f64,
        edge: bool,
    }
    let mut index = vec![u32::MAX; w * h];
    let mut sums: Vec<Sum> = Vec::new();
    for i in (0..w * h).filter(|&i| on(i)) {
        let top = root(&mut parent, i as u32) as usize;
        if index[top] == u32::MAX {
            index[top] = sums.len() as u32;
            sums.push(Sum {
                pixels: 0,
                c: 0.0,
                r: 0.0,
                values: 0,
                sum: 0.0,
                edge: false,
            });
        }
        let s = &mut sums[index[top] as usize];
        let (c, r) = (i % w, i / w);
        s.pixels += 1;
        s.c += c as f64;
        s.r += r as f64;
        s.edge |= c == 0 || r == 0 || c + 1 == w || r + 1 == h;
        if present(of.data[i]) {
            s.values += 1;
            s.sum += of.data[i];
        }
    }
    let pixel = (of.step_x() * of.step_y()).abs();
    Ok(sums
        .into_iter()
        .filter(|s| s.pixels >= min_pixels)
        .map(|s| {
            let n = s.pixels as f64;
            let centre = (s.c / n, s.r / n);
            let area = n * pixel;
            Object {
                pixels: s.pixels,
                area,
                centre,
                position: (of.x_at(centre.0), of.y_at(centre.1)),
                diameter: 2.0 * (area / std::f64::consts::PI).sqrt(),
                mean: if s.values > 0 {
                    s.sum / s.values as f64
                } else {
                    crate::MISSING
                },
                sum: s.sum,
                touches_edge: s.edge,
            }
        })
        .collect())
}
