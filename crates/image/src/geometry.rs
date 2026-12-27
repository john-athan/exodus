//! Changes of the grid itself. Every value is moved or summed, never interpolated.

use crate::{Error, Image, MISSING, Region, present};

/// The pixels of a region, at their positions.
pub fn crop(img: &Image, region: Region) -> Result<Image, Error> {
    let r = region.within(img)?;
    let mut data = Vec::with_capacity(r.width() * r.height());
    for y in r.top..r.bottom {
        data.extend_from_slice(&img.data[y * img.width + r.left..y * img.width + r.right]);
    }
    let ends = |a: f64, b: f64, n: usize, of: (f64, f64)| {
        // One pixel keeps its position and the step of the picture it came from.
        if n > 1 { (a, b) } else { (a, a + of.1) }
    };
    Ok(Image {
        width: r.width(),
        height: r.height(),
        data,
        x: ends(
            img.x_at(r.left as f64),
            img.x_at((r.right - 1) as f64),
            r.width(),
            (0.0, img.step_x()),
        ),
        y: ends(
            img.y_at(r.top as f64),
            img.y_at((r.bottom - 1) as f64),
            r.height(),
            (0.0, img.step_y()),
        ),
    })
}

/// A quarter or half turn as seen with row 0 at the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Clockwise,
    Counterclockwise,
    Half,
}

/// The picture turned. A quarter turn exchanges the two axes with their positions; a half turn
/// leaves the positions and moves the values.
pub fn turn(img: &Image, how: Turn) -> Image {
    let (w, h) = (img.width, img.height);
    let (nw, nh) = if how == Turn::Half { (w, h) } else { (h, w) };
    let mut data = Vec::with_capacity(img.data.len());
    for r in 0..nh {
        for c in 0..nw {
            data.push(match how {
                Turn::Clockwise => img.at(r, h - 1 - c),
                Turn::Counterclockwise => img.at(w - 1 - r, c),
                Turn::Half => img.at(w - 1 - c, h - 1 - r),
            });
        }
    }
    let (x, y) = match how {
        Turn::Clockwise => ((img.y.1, img.y.0), img.x),
        Turn::Counterclockwise => (img.y, (img.x.1, img.x.0)),
        Turn::Half => (img.x, img.y),
    };
    Image {
        width: nw,
        height: nh,
        data,
        x,
        y,
    }
}

/// Mirrors the values left to right (`horizontal`) or top to bottom; the positions stay.
pub fn flip(img: &Image, horizontal: bool) -> Image {
    let w = img.width;
    let mut data = img.data.clone();
    if horizontal {
        data.chunks_mut(w).for_each(<[f64]>::reverse);
    } else {
        data = img.data.chunks(w).rev().flatten().copied().collect();
    }
    img.with_data(data)
}

/// Blocks of `n` by `n` pixels as one pixel: their mean (over the pixels that have a value), or
/// their sum, which is missing when any pixel of the block is. Columns and rows left over at the
/// right and bottom edge do not fill a block and are left out. A new pixel stands in the middle
/// of its block.
pub fn bin(img: &Image, n: usize, sum: bool) -> Result<Image, Error> {
    if n < 2 {
        return Err(Error::Parameter("a bin is at least 2 x 2 pixels"));
    }
    let (w, h) = (img.width / n, img.height / n);
    if w == 0 || h == 0 {
        return Err(Error::Parameter("the picture is smaller than one bin"));
    }
    let mut data = Vec::with_capacity(w * h);
    for r in 0..h {
        for c in 0..w {
            let (mut total, mut count) = (0.0, 0usize);
            for y in r * n..(r + 1) * n {
                for &v in &img.data[y * img.width + c * n..y * img.width + (c + 1) * n] {
                    if present(v) {
                        total += v;
                        count += 1;
                    }
                }
            }
            data.push(match (sum, count) {
                (_, 0) => MISSING,
                (true, k) if k < n * n => MISSING,
                (true, _) => total,
                (false, k) => total / k as f64,
            });
        }
    }
    let half = (n - 1) as f64 / 2.0;
    let span = |at: &dyn Fn(f64) -> f64, count: usize, step: f64| {
        let first = at(half);
        if count > 1 {
            (first, at(((count - 1) * n) as f64 + half))
        } else {
            (first, first + step * n as f64)
        }
    };
    Ok(Image {
        width: w,
        height: h,
        data,
        x: span(&|c| img.x_at(c), w, img.step_x()),
        y: span(&|r| img.y_at(r), h, img.step_y()),
    })
}
