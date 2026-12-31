//! `exodus --compare FILE OUTDIR [--pictures]`: every graph drawn by Exodus beside the
//! thumbnail Origin stored of it, scored by how much they differ. It finds graphs that are
//! drawn wrong without any warning. `docs/testing.md`, "Comparing with Origin's thumbnails".
//!
//! A thumbnail is at most 200 px, resampled and set in another font, so pixels are not
//! compared one to one. Our drawing is shifted and scaled by a few pixels onto theirs, then
//! two things are asked: how much ink of each hue, of grey and of filled area each cell of a
//! coarse grid holds (amounts survive resampling: a thin line spread over two pixels weighs
//! what it did on one), and which coloured, dark or shaded pixels have no counterpart within
//! two pixels, over the page and in the worst of twelve tiles.

use crate::platform::{CoreTextMetrics, render_png, render_rgba};
use crate::rows;
use exodus_model::{Graph, Severity};
use exodus_opj::fidelity::decode_preview;
use exodus_plot::{ProjectData, layout_with_warnings};
use exodus_scene::{Color, Item, Rect, Scene};
use std::path::Path;
use std::sync::Arc;

/// Larger thumbnails do not occur; one of them is not compared.
const MAX_SIDE: usize = 1024;
/// Our drawing is rendered at this many pixels per thumbnail pixel and then averaged.
const OVERSAMPLE: usize = 4;
/// Ink channels: six hues and grey.
const HUES: usize = 6;
const CHANNELS: usize = HUES + 1;

/// An opaque picture, three bytes a pixel.
#[derive(Clone)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl Picture {
    /// `rgba` set on white.
    pub fn from_rgba(rgba: &[u8], w: usize, h: usize) -> Option<Picture> {
        if w == 0 || h == 0 || rgba.len() != 4 * w * h {
            return None;
        }
        let mut rgb = Vec::with_capacity(3 * w * h);
        for p in rgba.as_chunks::<4>().0 {
            let a = u32::from(p[3]);
            for &c in &p[..3] {
                rgb.push(((u32::from(c) * a + 255 * (255 - a)) / 255) as u8);
            }
        }
        Some(Picture { w, h, rgb })
    }

    fn at(&self, x: usize, y: usize) -> [f32; 3] {
        let i = 3 * (y * self.w + x);
        [0, 1, 2].map(|c| f32::from(self.rgb[i + c]) / 255.0)
    }

    /// Area average into `w` by `h`: the pixel `(x, y)` covers the source box that starts at
    /// `(x0 + x * sx, y0 + y * sy)` and is `sx` by `sy`. Outside the source is white.
    pub fn resample(&self, w: usize, h: usize, x0: f32, sx: f32, y0: f32, sy: f32) -> Picture {
        // Rows first, then columns.
        let spans = |n: usize, start: f32, step: f32, len: usize| -> Vec<Vec<(usize, f32)>> {
            (0..n)
                .map(|i| {
                    let a = start + i as f32 * step;
                    let b = a + step;
                    let mut out = Vec::new();
                    let mut k = a.floor().max(0.0) as usize;
                    while k < len && (k as f32) < b {
                        let cover = b.min(k as f32 + 1.0) - a.max(k as f32);
                        if cover > 0.0 {
                            out.push((k, cover / step));
                        }
                        k += 1;
                    }
                    out
                })
                .collect()
        };
        let xs = spans(w, x0, sx, self.w);
        let ys = spans(h, y0, sy, self.h);
        let mut wide = vec![0f32; 3 * w * self.h];
        for y in 0..self.h {
            for (x, span) in xs.iter().enumerate() {
                let mut sum = [0f32; 3];
                let mut covered = 0.0;
                for &(k, part) in span {
                    let i = 3 * (y * self.w + k);
                    for c in 0..3 {
                        sum[c] += f32::from(self.rgb[i + c]) * part;
                    }
                    covered += part;
                }
                for c in 0..3 {
                    wide[3 * (y * w + x) + c] = sum[c] + 255.0 * (1.0 - covered);
                }
            }
        }
        let mut rgb = vec![255u8; 3 * w * h];
        for (y, span) in ys.iter().enumerate() {
            for x in 0..w {
                let mut sum = [0f32; 3];
                let mut covered = 0.0;
                for &(k, part) in span {
                    for c in 0..3 {
                        sum[c] += wide[3 * (k * w + x) + c] * part;
                    }
                    covered += part;
                }
                for c in 0..3 {
                    rgb[3 * (y * w + x) + c] =
                        (sum[c] + 255.0 * (1.0 - covered)).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Picture { w, h, rgb }
    }

    /// The share of pixels darker than middle grey.
    fn dark_share(&self) -> f32 {
        let dark = self
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| p.iter().map(|&v| u32::from(v)).sum::<u32>() < 3 * 90)
            .count();
        dark as f32 / (self.w * self.h) as f32
    }

    /// The most common of the brightest channel: the paper.
    fn paper(&self) -> u8 {
        let mut seen = [0usize; 256];
        for p in self.rgb.as_chunks::<3>().0 {
            seen[usize::from(p[0].max(p[1]).max(p[2]))] += 1;
        }
        (0..=255u8)
            .max_by_key(|&v| seen[usize::from(v)])
            .unwrap_or(255)
    }

    /// Everything brightened so that `paper` becomes white.
    fn whitened(&self, paper: u8) -> Picture {
        let mut out = self.clone();
        for v in &mut out.rgb {
            *v = (u32::from(*v) * 255 / u32::from(paper.max(1))).min(255) as u8;
        }
        out
    }

    /// Lightness turned over, hue and chroma kept: Origin's dark mode back to paper.
    fn lightness_inverted(&self) -> Picture {
        let mut out = self.clone();
        for p in out.rgb.as_chunks_mut::<3>().0 {
            let max = i32::from(p[0].max(p[1]).max(p[2]));
            let min = i32::from(p[0].min(p[1]).min(p[2]));
            for v in p {
                *v = (255 - max - min + i32::from(*v)).clamp(0, 255) as u8;
            }
        }
        out
    }
}

/// How much one pixel is inked: by hue, and as grey.
fn ink(p: [f32; 3]) -> [f32; CHANNELS] {
    let [r, g, b] = p;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let chroma = max - min;
    let mut out = [0f32; CHANNELS];
    // Resampling tints the edges of black text; that is not colour.
    let colour = (chroma - 0.08).max(0.0);
    if colour > 0.0 {
        let hue = if max == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if max == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        };
        let k = hue.floor() as usize % HUES;
        let t = hue - hue.floor();
        out[k] += colour * (1.0 - t);
        out[(k + 1) % HUES] += colour * t;
    }
    let dark = 1.0 - (0.3 * r + 0.59 * g + 0.11 * b);
    out[HUES] = (dark - chroma).max(0.0);
    out
}

/// A grid of cells, `CHANNELS` amounts in each.
struct Grid {
    w: usize,
    h: usize,
    v: Vec<f32>,
}

impl Grid {
    fn new(w: usize, h: usize) -> Grid {
        Grid {
            w,
            h,
            v: vec![0.0; w * h * CHANNELS],
        }
    }

    /// Spread over the neighbours (1 2 1 each way): a line on a cell's edge then weighs alike
    /// in both cells.
    fn blurred(&self) -> Grid {
        let pass = |from: &[f32], step: usize, len: usize| -> Vec<f32> {
            (0..from.len())
                .map(|i| {
                    let pos = (i / step) % len;
                    let before = if pos > 0 { from[i - step] } else { 0.0 };
                    let after = if pos + 1 < len { from[i + step] } else { 0.0 };
                    0.25 * before + 0.5 * from[i] + 0.25 * after
                })
                .collect()
        };
        let across = pass(&self.v, CHANNELS, self.w);
        Grid {
            w: self.w,
            h: self.h,
            v: pass(&across, CHANNELS * self.w, self.h),
        }
    }

    /// The largest amount of each channel within one cell.
    fn dilated(&self) -> Grid {
        let mut out = Grid::new(self.w, self.h);
        for y in 0..self.h {
            for x in 0..self.w {
                for yy in y.saturating_sub(1)..=(y + 1).min(self.h - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(self.w - 1) {
                        for c in 0..CHANNELS {
                            let v = self.v[(yy * self.w + xx) * CHANNELS + c];
                            let o = &mut out.v[(y * self.w + x) * CHANNELS + c];
                            *o = o.max(v);
                        }
                    }
                }
            }
        }
        out
    }
}

/// What is compared of one picture.
struct Features {
    ink: Grid,
    /// Ink of pixels inside a filled area only (a band, an area, a heat map, a header bar).
    fill: Grid,
    /// Dark pixels of each column and row, as a share of the other side.
    cols: Vec<f32>,
    rows: Vec<f32>,
}

#[allow(clippy::needless_range_loop)] // `x` and `y` index more than the two profiles
fn features(p: &Picture, cell: usize) -> Features {
    let (gw, gh) = (p.w.div_ceil(cell), p.h.div_ceil(cell));
    let mut all = Grid::new(gw, gh);
    let mut fill = Grid::new(gw, gh);
    let mut cols = vec![0f32; p.w];
    let mut rows = vec![0f32; p.h];
    let inked: Vec<bool> = (0..p.w * p.h)
        .map(|i| {
            let q = &p.rgb[3 * i..3 * i + 3];
            let max = q[0].max(q[1]).max(q[2]);
            let min = q[0].min(q[1]).min(q[2]);
            min < 248 || max - min > 6
        })
        .collect();
    for y in 0..p.h {
        for x in 0..p.w {
            let px = p.at(x, y);
            let k = ink(px);
            let at = ((y / cell) * gw + x / cell) * CHANNELS;
            for c in 0..CHANNELS {
                all.v[at + c] += k[c];
            }
            let inside = x > 0
                && y > 0
                && x + 1 < p.w
                && y + 1 < p.h
                && (y - 1..=y + 1).all(|yy| (x - 1..=x + 1).all(|xx| inked[yy * p.w + xx]));
            if inside {
                // A pale fill has little ink: what counts is its area.
                for c in 0..CHANNELS {
                    let base = k.iter().sum::<f32>();
                    if base > 0.02 {
                        fill.v[at + c] += k[c] / base;
                    }
                }
            }
            let [r, g, b] = px;
            if r.max(g).max(b) - r.min(g).min(b) < 0.25 && (r + g + b) / 3.0 < 0.75 {
                cols[x] += 1.0 / p.h as f32;
                rows[y] += 1.0 / p.w as f32;
            }
        }
    }
    Features {
        ink: all.blurred(),
        fill: fill.blurred(),
        cols,
        rows,
    }
}

/// The kinds of ink that must be found again nearby.
#[derive(Clone, Copy)]
enum Kind {
    /// Lines and symbols in colour.
    Colour,
    /// Black and dark grey: frames, text, black curves.
    Dark,
    /// Pale colour over an area: a band, a shade.
    Pale,
}

/// The pixels of `p` that are of `kind`; `loose` also takes faint ones, to be found by.
fn mask(p: &Picture, kind: Kind, loose: bool) -> Vec<bool> {
    let own: Vec<bool> = (0..p.w * p.h)
        .map(|i| {
            let [r, g, b] = p.at(i % p.w, i / p.w);
            let chroma = r.max(g).max(b) - r.min(g).min(b);
            let lum = 0.3 * r + 0.59 * g + 0.11 * b;
            match kind {
                Kind::Colour => chroma > if loose { 0.12 } else { 0.3 },
                Kind::Dark if loose => lum < 0.82,
                Kind::Dark => lum < 0.5 && chroma <= 0.3,
                Kind::Pale if loose => chroma > 0.05,
                Kind::Pale => chroma > 0.07 && chroma < 0.4 && lum > 0.6,
            }
        })
        .collect();
    if loose || !matches!(kind, Kind::Pale) {
        return own;
    }
    // Pale only counts over an area: the edge of a line is pale too.
    (0..p.w * p.h)
        .map(|i| {
            let (x, y) = (i % p.w, i / p.w);
            x > 1
                && y > 1
                && x + 2 < p.w
                && y + 2 < p.h
                && own[i]
                && (y - 1..=y + 1)
                    .flat_map(|yy| (x - 1..=x + 1).map(move |xx| (xx, yy)))
                    .filter(|&(xx, yy)| own[yy * p.w + xx])
                    .count()
                    >= 8
        })
        .collect()
}

/// Every pixel within `r` of a set one.
fn grown(m: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    let across: Vec<bool> = (0..w * h)
        .map(|i| {
            let (x, row) = (i % w, i - i % w);
            (x.saturating_sub(r)..=(x + r).min(w - 1)).any(|k| m[row + k])
        })
        .collect();
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            (y.saturating_sub(r)..=(y + r).min(h - 1)).any(|k| across[k * w + x])
        })
        .collect()
}

/// The page is cut into this many tiles across and down.
const TILES: (usize, usize) = (4, 3);

/// For each kind of ink, both ways: the share of it that has no counterpart within two
/// pixels, over the whole page and in the worst tile.
fn unfound(ours: &Picture, theirs: &Picture) -> ([f32; 3], [f32; 3]) {
    let (w, h) = (theirs.w, theirs.h);
    let pixels = (w * h) as f32;
    let tile = pixels / (TILES.0 * TILES.1) as f32;
    let mut whole = [0f32; 3];
    let mut worst = [0f32; 3];
    for (k, kind) in [Kind::Colour, Kind::Dark, Kind::Pale]
        .into_iter()
        .enumerate()
    {
        let mut lone = [0f32; TILES.0 * TILES.1];
        let mut ink = [0f32; TILES.0 * TILES.1];
        for (a, b) in [(theirs, ours), (ours, theirs)] {
            let from = mask(a, kind, false);
            // A shade must be there, not merely near.
            let reach = if matches!(kind, Kind::Pale) { 0 } else { 2 };
            let to = grown(&mask(b, kind, true), w, h, reach);
            for i in 0..w * h {
                if from[i] {
                    let at = (i / w) * TILES.1 / h * TILES.0 + (i % w) * TILES.0 / w;
                    ink[at] += 1.0;
                    if !to[i] {
                        lone[at] += 1.0;
                    }
                }
            }
        }
        let (l, n): (f32, f32) = (lone.iter().sum(), ink.iter().sum());
        whole[k] = l / n.max(0.01 * pixels);
        worst[k] = lone
            .iter()
            .zip(&ink)
            .map(|(l, n)| {
                let floor = if matches!(kind, Kind::Pale) {
                    0.02
                } else {
                    0.06
                };
                l / n.max(floor * tile)
            })
            .fold(0.0, f32::max);
    }
    (whole, worst)
}

/// The sub-scores, each from 0 (alike) to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scores {
    /// Coloured ink in the wrong place.
    pub colour: f32,
    /// Grey ink in the wrong place.
    pub grey: f32,
    /// More or less of some colour anywhere on the page.
    pub hues: f32,
    /// Filled areas that differ.
    pub fill: f32,
    /// Long dark lines (frames, axes) that differ.
    pub lines: f32,
    /// Origin's ink that we do not have nearby.
    pub lost: f32,
    /// Our ink that Origin does not have nearby.
    pub extra: f32,
    /// Coloured, dark and pale ink without a counterpart within two pixels, either way.
    pub unfound: [f32; 3],
    /// The same in the worst of twelve tiles: one wrong panel on an otherwise right page.
    pub tile: [f32; 3],
}

impl Scores {
    /// One number from 0 (alike) to about 100, made to rank graphs: half the page as a whole,
    /// half the one part of it that is most wrong.
    pub fn total(&self) -> f32 {
        let page = 25.0 * self.colour
            + 10.0 * self.grey
            + 15.0 * self.hues
            + 10.0 * self.fill
            + 10.0 * self.lines
            + 18.0 * self.lost
            + 12.0 * self.extra;
        let near = 25.0 * self.unfound[0] + 20.0 * self.unfound[1];
        let [colour, dark, pale] = self.tile;
        let tile = (80.0 * colour).max(50.0 * dark).max(100.0 * pale);
        0.5 * (0.5 * page + near + tile)
    }
}

/// Where our drawing lies on theirs: shift in thumbnail pixels and scale, each way.
#[derive(Clone, Copy, Debug)]
pub struct Offset {
    pub dx: i32,
    pub dy: i32,
    pub sx: f32,
    pub sy: f32,
}

pub struct Comparison {
    pub scores: Scores,
    pub offset: Offset,
    /// `dark` (Origin's dark mode, turned over), `blank-thumb`, `data-moved` (frame and text
    /// alike, the coloured ink elsewhere in the same amounts: often a thumbnail older than
    /// the data).
    pub flags: Vec<&'static str>,
}

/// The shift and scale of `ours` (thumbnail sized) that best overlays the profile of
/// `theirs`.
fn align(theirs: &[f32], ours: &[f32]) -> (i32, f32) {
    let soft = |p: &[f32]| -> Vec<f32> {
        (0..p.len())
            .map(|i| {
                let a = if i > 0 { p[i - 1] } else { 0.0 };
                let b = p.get(i + 1).copied().unwrap_or(0.0);
                0.25 * a + 0.5 * p[i] + 0.25 * b
            })
            .collect()
    };
    let (t, o) = (soft(theirs), soft(ours));
    let mut best = (f32::MAX, 0, 1.0);
    for scale in [1.0f32, 0.99, 1.01, 0.98, 1.02, 0.96, 1.04] {
        for shift in [0i32, -1, 1, -2, 2, -3, 3, -4, 4, -5, 5, -6, 6] {
            let mut d = 0.0;
            for (i, &v) in t.iter().enumerate() {
                let from = (i as f32 + 0.5 - shift as f32) / scale - 0.5;
                let k = from.floor();
                let get = |k: f32| {
                    if k < 0.0 {
                        0.0
                    } else {
                        o.get(k as usize).copied().unwrap_or(0.0)
                    }
                };
                let w = from - k;
                d += (v - get(k) * (1.0 - w) - get(k + 1.0) * w).powi(2);
            }
            // A small price for moving at all, so ties stay in place.
            d *= 1.0 + 0.004 * shift.abs() as f32 + 0.5 * (scale - 1.0).abs();
            if d < best.0 {
                best = (d, shift, scale);
            }
        }
    }
    (best.1, best.2)
}

/// Ink per column and per row, for the alignment.
#[allow(clippy::needless_range_loop)]
fn profiles(p: &Picture) -> (Vec<f32>, Vec<f32>) {
    let mut cols = vec![0f32; p.w];
    let mut rows = vec![0f32; p.h];
    for y in 0..p.h {
        for x in 0..p.w {
            let v: f32 = ink(p.at(x, y)).iter().sum();
            cols[x] += v / p.h as f32;
            rows[y] += v / p.w as f32;
        }
    }
    (cols, rows)
}

fn line_difference(a: &[f32], b: &[f32]) -> (f32, f32) {
    let near = |p: &[f32], i: usize| {
        (i.saturating_sub(1)..=(i + 1).min(p.len() - 1))
            .map(|k| p[k])
            .fold(0.0f32, f32::max)
    };
    let (mut d, mut n) = (0.0, 0.0);
    for i in 0..a.len() {
        // Squares, so that a long line weighs far more than letters.
        d += (a[i].powi(2) - near(b, i).powi(2)).max(0.0);
        d += (b[i].powi(2) - near(a, i).powi(2)).max(0.0);
        n += a[i].powi(2) + b[i].powi(2);
    }
    (d, n)
}

/// Origin sets thumbnails in a heavier hand than we render (hinted text, whole-pixel lines),
/// by the same factor all over the page. Our grey ink and our coloured ink are each brought
/// to theirs, within limits that a missing part cannot hide in.
fn match_weight(ours: &mut Grid, theirs: &Grid) {
    for (from, to) in [(0, HUES), (HUES, CHANNELS)] {
        let sum = |g: &Grid| -> f32 {
            g.v.as_chunks::<CHANNELS>()
                .0
                .iter()
                .map(|p| p[from..to].iter().sum::<f32>())
                .sum()
        };
        let (a, b) = (sum(ours), sum(theirs));
        if a <= 0.0 {
            continue;
        }
        let gain = (b / a).clamp(0.65, 1.4);
        for p in ours.v.as_chunks_mut::<CHANNELS>().0 {
            for v in &mut p[from..to] {
                *v *= gain;
            }
        }
    }
}

fn score(ours: &Features, theirs: &Features, pixels: usize) -> Scores {
    // Below this much ink a difference is noise.
    let floor = 0.004 * pixels as f32;
    let spatial = |a: &Grid, b: &Grid, from: usize, to: usize| {
        let (mut d, mut n) = (0.0, 0.0);
        for (p, q) in
            a.v.as_chunks::<CHANNELS>()
                .0
                .iter()
                .zip(b.v.as_chunks::<CHANNELS>().0)
        {
            for c in from..to {
                d += ((p[c] - q[c]).abs() - 0.2 * (p[c] + q[c])).max(0.0);
                n += p[c] + q[c];
            }
        }
        (d / (n + floor)).min(1.0)
    };
    let totals = |g: &Grid| {
        let mut t = [0f32; CHANNELS];
        for p in g.v.as_chunks::<CHANNELS>().0 {
            for c in 0..CHANNELS {
                t[c] += p[c];
            }
        }
        t
    };
    let (ta, tb) = (totals(&ours.ink), totals(&theirs.ink));
    let mut hd = 0.0;
    let mut hn = 0.0;
    for c in 0..HUES {
        hd += ((ta[c] - tb[c]).abs() - 0.15 * (ta[c] + tb[c])).max(0.0);
        hn += ta[c] + tb[c];
    }
    // Ink of one side that the other has none of nearby.
    let unmatched = |a: &Grid, b: &Grid| {
        let b = b.dilated();
        let (mut d, mut n) = (0.0, 0.0);
        for (p, q) in
            a.v.as_chunks::<CHANNELS>()
                .0
                .iter()
                .zip(b.v.as_chunks::<CHANNELS>().0)
        {
            // Any hue will do for colour here: resampling shifts hues of thin lines.
            let (pc, qc): (f32, f32) = (p[..HUES].iter().sum(), q[..HUES].iter().sum());
            d += (pc - 1.2 * qc).max(0.0) + 0.5 * (p[HUES] - 1.5 * (q[HUES] + 0.5 * qc)).max(0.0);
            n += pc + 0.5 * p[HUES];
        }
        (d / (n + floor)).min(1.0)
    };
    let (cd, cn) = line_difference(&ours.cols, &theirs.cols);
    let (rd, rn) = line_difference(&ours.rows, &theirs.rows);
    Scores {
        colour: spatial(&ours.ink, &theirs.ink, 0, HUES),
        grey: spatial(&ours.ink, &theirs.ink, HUES, CHANNELS),
        hues: (hd / (hn + floor)).min(1.0),
        fill: spatial(&ours.fill, &theirs.fill, 0, CHANNELS),
        lines: ((cd + rd) / (cn + rn + 0.2)).min(1.0),
        lost: unmatched(&theirs.ink, &ours.ink),
        extra: unmatched(&ours.ink, &theirs.ink),
        ..Scores::default()
    }
}

/// Compares our drawing, any size, with Origin's thumbnail of the same page. Also gives the
/// drawing as laid over the thumbnail.
pub fn compare(ours: &Picture, theirs: &Picture) -> Comparison {
    let (w, h) = (theirs.w, theirs.h);
    let (kx, ky) = (ours.w as f32 / w as f32, ours.h as f32 / h as f32);
    let plain = ours.resample(w, h, 0.0, kx, 0.0, ky);
    let mut flags = Vec::new();
    let turned;
    let theirs = if theirs.dark_share() > 0.55 && plain.dark_share() < 0.3 {
        flags.push("dark");
        let inverted = theirs.lightness_inverted();
        turned = inverted.whitened(inverted.paper());
        &turned
    } else {
        theirs
    };
    let (tc, tr) = profiles(theirs);
    let (oc, or) = profiles(&plain);
    let (dx, sx) = align(&tc, &oc);
    let (dy, sy) = align(&tr, &or);
    // Destination x shows source (x - dx) / sx.
    let moved = ours.resample(
        w,
        h,
        -dx as f32 / sx * kx,
        kx / sx,
        -dy as f32 / sy * ky,
        ky / sy,
    );
    let cell = (w.max(h) / 32).max(3);
    let mut a = features(&moved, cell);
    let b = features(theirs, cell);
    match_weight(&mut a.ink, &b.ink);
    let mut scores = score(&a, &b, w * h);
    (scores.unfound, scores.tile) = unfound(&moved, theirs);
    let amount: f32 = b.ink.v.iter().sum();
    if amount < 0.002 * (w * h) as f32 {
        flags.push("blank-thumb");
    } else if scores.colour > 0.35 && scores.hues < 0.1 && scores.lines < 0.15 {
        flags.push("data-moved");
    }
    Comparison {
        scores,
        offset: Offset { dx, dy, sx, sy },
        flags,
    }
}

/// Where in `scene` the lines of `graph`'s contour levels are. Those keep their width:
/// Origin's previews draw them faint, as their width in thumbnail pixels says (0.13 of one for
/// 0.5 pt on `22685540` 211-3), not as whole pixels. They are the paths that are missing when
/// the graph is laid out with no line width at any level.
fn contour_strokes(
    graph: &Graph,
    scene: &Scene,
    data: &ProjectData,
    metrics: &CoreTextMetrics,
) -> Vec<usize> {
    let mut bare = graph.clone();
    let mut found = false;
    for plot in bare.layers.iter_mut().flat_map(|l| &mut l.plots) {
        let lines = plot.style.color_map.as_mut().and_then(|m| m.lines.as_mut());
        for stroke in lines.into_iter().flat_map(|l| &mut l.strokes) {
            found |= stroke.1 > 0.0;
            stroke.1 = 0.0;
        }
    }
    if !found {
        return Vec::new();
    }
    let Ok(bare) = layout_with_warnings(&bare, data, metrics) else {
        return Vec::new();
    };
    let stroked = |item: &Item| {
        matches!(
            item,
            Item::Path {
                stroke: Some(_),
                ..
            }
        )
    };
    (0..scene.items.len())
        .filter(|&i| stroked(&scene.items[i]) && !bare.scene.items.contains(&scene.items[i]))
        .collect()
}

/// Origin draws no other line of a thumbnail thinner than a pixel; neither do we for the
/// comparison. `pixel` is one thumbnail pixel in points.
fn widen_hairlines(scene: &mut Scene, pixel: f64, keep: &[usize]) {
    for (i, item) in scene.items.iter_mut().enumerate() {
        if keep.contains(&i) {
            continue;
        }
        if let Item::Path {
            stroke: Some(s), ..
        } = item
        {
            s.width = s.width.max(0.8 * pixel);
        }
    }
}

/// Ours left, Origin right, both enlarged to the same size.
fn side_by_side(ours: &Picture, theirs: &Picture) -> Scene {
    let k = (600 / theirs.w.max(theirs.h)).clamp(1, 6);
    let (w, h) = ((theirs.w * k) as f64, (theirs.h * k) as f64);
    let rgba = |p: &Picture| -> Vec<u8> {
        p.rgb
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect()
    };
    let big = ours.resample(
        theirs.w * k,
        theirs.h * k,
        0.0,
        ours.w as f32 / w as f32,
        0.0,
        ours.h as f32 / h as f32,
    );
    let image = |x: f64, width: u32, height: u32, rgba: Vec<u8>| Item::Image {
        rect: Rect {
            x,
            y: 0.0,
            width: w,
            height: h,
        },
        width,
        height,
        rgba: Arc::new(rgba),
    };
    Scene {
        width: 2.0 * w + 16.0,
        height: h,
        background: Some(Color {
            r: 255,
            g: 0,
            b: 255,
            a: 255,
        }),
        items: vec![
            image(0.0, big.w as u32, big.h as u32, rgba(&big)),
            image(w + 16.0, theirs.w as u32, theirs.h as u32, rgba(theirs)),
        ],
    }
}

fn file_stem(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect()
}

fn field(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

/// A picture is written for a graph that scores at least this, without `--pictures`.
const PICTURE_FROM: f32 = 12.0;

pub fn run(file: &str, dir: &str, pictures: bool) -> i32 {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("exodus: cannot read {file}: {e}");
            return 1;
        }
    };
    let read = match exodus_opj::read_project_file(&bytes) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("exodus: cannot read {file}: {e}");
            return 1;
        }
    };
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("exodus: cannot create {dir}: {e}");
        return 1;
    }
    let project = &read.decoded.project;
    let data = ProjectData::from_project(project);
    let metrics = CoreTextMetrics::new();
    let name = Path::new(file)
        .file_name()
        .map_or_else(|| file.to_owned(), |n| n.to_string_lossy().into_owned());
    let mut failed = 0;
    for (n, g) in rows::graphs(project).iter().enumerate() {
        let Some(preview) = read.previews.iter().find(|p| p.id == g.id) else {
            continue;
        };
        let Some(theirs) = preview
            .png
            .as_deref()
            .and_then(decode_preview)
            .and_then(|(w, h, rgba)| Picture::from_rgba(&rgba, w as usize, h as usize))
            .filter(|p| p.w <= MAX_SIDE && p.h <= MAX_SIDE)
        else {
            continue;
        };
        let level = format!("{:?}", preview.assessment.level);
        let mut reason = preview.assessment.reason();
        let drawn = layout_with_warnings(g, &data, &metrics)
            .map_err(|e| e.to_string())
            .and_then(|mut layout| {
                let gaps: Vec<String> = layout
                    .warnings
                    .iter()
                    .filter(|w| w.severity == Severity::Gap)
                    .map(|w| format!("{}: {}", w.context, w.message))
                    .collect();
                if let Some(first) = gaps.first() {
                    reason.push_str(&format!(" [layout {}: {first}]", gaps.len()));
                }
                let scene = &mut layout.scene;
                scene.background.get_or_insert(Color::WHITE);
                let longest = scene.width.max(scene.height);
                if !(longest > 0.0 && longest.is_finite()) {
                    return Err("empty page".to_owned());
                }
                let scale = (OVERSAMPLE * theirs.w.max(theirs.h)) as f64 / longest;
                let thin = contour_strokes(g, scene, &data, &metrics);
                widen_hairlines(scene, OVERSAMPLE as f64 / scale, &thin);
                let image = render_rgba(scene, scale).map_err(|e| e.to_string())?;
                Picture::from_rgba(&image.rgba, image.width as usize, image.height as usize)
                    .ok_or_else(|| "empty picture".to_owned())
            });
        let ours = match drawn {
            Ok(p) => p,
            Err(e) => {
                println!(
                    "{}\t{}\t100.0\t\t\t\t\t\t\t\t\t{level}\t{}\t\tfailed: {}\t",
                    field(&name),
                    field(&g.name),
                    field(&reason),
                    field(&e)
                );
                failed += 1;
                continue;
            }
        };
        let c = compare(&ours, &theirs);
        let s = c.scores;
        let total = s.total();
        let mut picture = String::new();
        if pictures || total >= PICTURE_FROM {
            let path = Path::new(dir).join(format!("{:03}_{}.png", n + 1, file_stem(&g.name)));
            let out = render_png(&side_by_side(&ours, &theirs), 1.0)
                .map_err(|e| e.to_string())
                .and_then(|png| std::fs::write(&path, png).map_err(|e| e.to_string()));
            match out {
                Ok(()) => picture = path.to_string_lossy().into_owned(),
                Err(e) => eprintln!("FAILED {}: {e}", path.display()),
            }
        }
        println!(
            "{}\t{}\t{total:.1}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}\t{level}\t{}\t{},{},{:.2},{:.2}\t{}\t{}",
            field(&name),
            field(&g.name),
            s.colour,
            s.grey,
            s.hues,
            s.fill,
            s.lines,
            s.lost,
            s.extra,
            s.unfound[0],
            s.unfound[1],
            s.unfound[2],
            s.tile[0],
            s.tile[1],
            s.tile[2],
            field(&reason),
            c.offset.dx,
            c.offset.dy,
            c.offset.sx,
            c.offset.sy,
            c.flags.join(","),
            picture,
        );
    }
    i32::from(failed > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 200;
    const H: usize = 150;

    fn blank(w: usize, h: usize) -> Picture {
        Picture {
            w,
            h,
            rgb: vec![255; 3 * w * h],
        }
    }

    fn dot(p: &mut Picture, x: usize, y: usize, c: [u8; 3]) {
        if x < p.w && y < p.h {
            p.rgb[3 * (y * p.w + x)..3 * (y * p.w + x) + 3].copy_from_slice(&c);
        }
    }

    /// Two panels, each a black frame; a red wave on the left, a blue ramp on the right.
    fn page(k: usize, shift: usize, red: bool, exchanged: bool) -> Picture {
        let mut p = blank(W * k, H * k);
        let mut put = |x: usize, y: usize, c: [u8; 3]| {
            for i in 0..k {
                for j in 0..k {
                    dot(&mut p, (x + shift) * k + i, (y + shift) * k + j, c);
                }
            }
        };
        for x0 in [10, 110] {
            for i in 0..80 {
                put(x0 + i, 10, [0; 3]);
                put(x0 + i, 130, [0; 3]);
            }
            for j in 0..121 {
                put(x0, 10 + j, [0; 3]);
                put(x0 + 80, 10 + j, [0; 3]);
            }
        }
        let (a, b) = if exchanged { (110, 10) } else { (10, 110) };
        for i in 2..78 {
            if red {
                let y = 70.0 + 40.0 * (i as f32 / 8.0).sin();
                put(a + i, y as usize, [220, 0, 0]);
                put(a + i, y as usize + 1, [220, 0, 0]);
            }
            put(b + i, 120 - i, [0, 0, 220]);
            put(b + i, 121 - i, [0, 0, 220]);
        }
        p
    }

    fn total(ours: &Picture, theirs: &Picture) -> f32 {
        compare(ours, theirs).scores.total()
    }

    #[test]
    fn equal_pictures_score_nothing() {
        let t = page(1, 0, true, false);
        assert!(total(&t, &t) < 0.5, "{}", total(&t, &t));
        // and the same drawn four times as large
        let big = page(4, 0, true, false);
        assert!(total(&big, &t) < 2.0, "{}", total(&big, &t));
    }

    #[test]
    fn a_shifted_drawing_is_aligned() {
        let c = compare(&page(4, 3, true, false), &page(1, 0, true, false));
        assert_eq!((c.offset.dx, c.offset.dy), (-3, -3));
        assert!(c.scores.total() < 5.0, "{}", c.scores.total());
    }

    #[test]
    fn a_missing_curve_scores_high() {
        let c = compare(&page(4, 0, false, false), &page(1, 0, true, false));
        assert!(c.scores.total() > 15.0, "{:?}", c.scores);
        assert!(
            c.scores.lost > 0.1 && c.scores.extra < 0.1,
            "{:?}",
            c.scores
        );
        assert!(c.scores.unfound[0] > 0.25, "{:?}", c.scores);
    }

    #[test]
    fn exchanged_panels_score_high() {
        let c = compare(&page(4, 0, true, true), &page(1, 0, true, false));
        assert!(c.scores.total() > 20.0, "{:?}", c.scores);
        assert!(c.scores.hues < 0.1, "{:?}", c.scores);
    }

    #[test]
    fn a_missing_shade_scores_in_its_tile() {
        let mut t = page(1, 0, true, false);
        for y in 60..90 {
            for x in 130..170 {
                if t.at(x, y) == [1.0; 3] {
                    dot(&mut t, x, y, [240, 190, 210]);
                }
            }
        }
        let c = compare(&page(4, 0, true, false), &t);
        assert!(c.scores.tile[2] > 0.5, "{:?}", c.scores);
        assert!(c.scores.total() > 10.0, "{:?}", c.scores);
    }

    #[test]
    fn a_dark_thumbnail_is_turned_over_and_a_blank_one_flagged() {
        let light = page(1, 0, true, false);
        let dark = light.lightness_inverted();
        let c = compare(&light, &dark);
        assert_eq!(c.flags, ["dark"]);
        assert!(c.scores.total() < 2.0, "{:?}", c.scores);
        let c = compare(&light, &blank(W, H));
        assert_eq!(c.flags, ["blank-thumb"]);
    }
}
