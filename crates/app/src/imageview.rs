//! A matrix shown as a picture: grey levels or colours over its range, the positions of its
//! rows and columns along the sides, and the line or box dragged on it for a profile or the
//! statistics of a region. Row 1 is at the top, as in the grid of numbers.
//!
//! The picture is only a view: the range and the colours change no value.

use crate::paint::{self, Painter, stroke, with_alpha};
use crate::view::{Drag, PaneView, Viewer};
use exodus_image::{Image, Region, present};
use exodus_model::{Window, WindowId};
use exodus_scene::{Color, HAlign, Item, Point, Rect};
use std::collections::HashSet;
use std::sync::Arc;

/// A picture wider or higher than this is shown from block means.
const MAX_SIDE: usize = 2048;
const BAR: f64 = 14.0;
const LEFT: f64 = 56.0;
const RIGHT: f64 = 84.0;
const TOP: f64 = 36.0;
const BOTTOM: f64 = 34.0;

/// What a drag on the picture draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragKind {
    #[default]
    Region,
    Line,
}

/// A line or box on one matrix, in pixels: `(column, row)` with pixel centres at whole numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub on: (WindowId, usize),
    pub kind: DragKind,
    pub from: (f64, f64),
    pub to: (f64, f64),
}

impl Mark {
    /// The pixels a box touches.
    pub fn region(&self) -> Region {
        let lo = |a: f64, b: f64| (a.min(b) + 0.5).floor().max(0.0) as usize;
        let hi = |a: f64, b: f64| (a.max(b) + 0.5).floor().max(0.0) as usize + 1;
        Region {
            left: lo(self.from.0, self.to.0),
            top: lo(self.from.1, self.to.1),
            right: hi(self.from.0, self.to.0),
            bottom: hi(self.from.1, self.to.1),
        }
    }
}

/// How the values are turned into colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Look {
    pub colour: bool,
    /// The range leaves out the lowest and highest half percent.
    pub clipped: bool,
}

/// A picture on screen: where it lies, its matrix window and sheet, its width and height.
pub type Shown = (Rect, (WindowId, usize), (usize, usize));

struct Pixels {
    key: u64,
    width: u32,
    height: u32,
    rgba: Arc<Vec<u8>>,
    range: (f64, f64),
}

#[derive(Default)]
pub struct Picture {
    /// Matrix windows shown as numbers instead.
    pub numbers: HashSet<WindowId>,
    pub look: Look,
    pub drag: DragKind,
    pub mark: Option<Mark>,
    /// Where the picture of the last frame lies, with its matrix, width and height.
    pub shown: Vec<Shown>,
    pixels: Vec<Pixels>,
}

/// Dark blue over green to yellow: even steps of lightness, readable in grey.
const RAMP: [[u8; 3]; 6] = [
    [68, 1, 84],
    [65, 68, 135],
    [42, 120, 142],
    [34, 168, 132],
    [122, 209, 81],
    [253, 231, 37],
];

pub fn shade(t: f64, colour: bool) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    if !colour {
        let g = (t * 255.0).round() as u8;
        return [g, g, g];
    }
    let at = t * (RAMP.len() - 1) as f64;
    let i = (at as usize).min(RAMP.len() - 2);
    let f = at - i as f64;
    std::array::from_fn(|k| {
        let (a, b) = (f64::from(RAMP[i][k]), f64::from(RAMP[i + 1][k]));
        (a + (b - a) * f).round() as u8
    })
}

fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color { r, g, b, a: 255 }
}

/// The range the colours run over.
fn colour_range(img: &Image, clipped: bool) -> (f64, f64) {
    let Some((lo, hi)) = img.range() else {
        return (0.0, 1.0);
    };
    if !clipped {
        return (lo, hi);
    }
    // Every n-th value is plenty to find the half percent.
    let step = (img.data.len() / 100_000).max(1);
    let mut v: Vec<f64> = img
        .data
        .iter()
        .step_by(step)
        .copied()
        .filter(|&v| present(v))
        .collect();
    if v.len() < 2 {
        return (lo, hi);
    }
    v.sort_by(f64::total_cmp);
    let cut = v.len() / 200;
    let (a, b) = (v[cut], v[v.len() - 1 - cut]);
    if b > a { (a, b) } else { (lo, hi) }
}

/// A value for a label beside values that run over `span`: what is nothing next to it is 0.
pub(crate) fn label(v: f64, span: f64) -> String {
    if v.abs() <= span.abs() * 1e-9 {
        "0".into()
    } else {
        number(v)
    }
}

/// Round values from `from` to `to` (either order), about `count` of them.
fn round_values(from: f64, to: f64, count: usize) -> Vec<f64> {
    let (lo, hi) = (from.min(to), from.max(to));
    let slack = (hi - lo) * 1e-9;
    exodus_plot::ticks(exodus_model::Scale::Linear, lo, hi, None, 0, count)
        .map(|t| {
            t.majors
                .iter()
                .map(|m| m.value)
                .filter(|&v| v >= lo - slack && v <= hi + slack)
                .collect()
        })
        .unwrap_or_else(|_| vec![from])
}

/// A position or a value for a label: four digits are enough to read off a picture.
fn number(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return crate::table::number(v);
    }
    let unit = 10f64.powi(v.abs().log10().floor() as i32 - 3);
    crate::table::number(
        format!("{:.3e}", (v / unit).round() * unit)
            .parse()
            .unwrap_or(v),
    )
}

/// The picture of `img` as pixels, small pictures repeated so that their pixels stay sharp.
fn pixels(img: &Image, look: Look, key: u64) -> Pixels {
    let small;
    let mut shown = img;
    let over = img.width.max(img.height).div_ceil(MAX_SIDE);
    if over > 1
        && let Ok(b) = exodus_image::bin(img, over, false)
    {
        small = b;
        shown = &small;
    }
    let range = colour_range(shown, look.clipped);
    let span = if range.1 > range.0 {
        range.1 - range.0
    } else {
        1.0
    };
    let k = (1024 / shown.width.max(shown.height)).max(1);
    let (w, h) = (shown.width * k, shown.height * k);
    let mut rgba = vec![0u8; w * h * 4];
    for (y, row) in rgba.chunks_mut(w * 4).enumerate() {
        for (x, px) in row.chunks_mut(4).enumerate() {
            let v = shown.at(x / k, y / k);
            if present(v) {
                let [r, g, b] = shade((v - range.0) / span, look.colour);
                px.copy_from_slice(&[r, g, b, 255]);
            }
        }
    }
    Pixels {
        key,
        width: w as u32,
        height: h as u32,
        rgba: Arc::new(rgba),
        range,
    }
}

/// Where the picture goes: square pixels, or filling the body when it is very long and thin
/// (a map of many rows and few columns).
fn fit(body: Rect, width: usize, height: usize) -> Rect {
    let w = (body.width - LEFT - RIGHT).max(16.0);
    let h = (body.height - TOP - BOTTOM).max(16.0);
    let ratio = width as f64 / height as f64;
    let (pw, ph) = if !(0.25..=4.0).contains(&ratio) {
        (w, h)
    } else {
        let s = (w / width as f64).min(h / height as f64);
        (width as f64 * s, height as f64 * s)
    };
    Rect {
        x: body.x + LEFT + (w - pw) / 2.0,
        y: body.y + TOP + (h - ph) / 2.0,
        width: pw,
        height: ph,
    }
}

fn to_screen(r: Rect, size: (usize, usize), p: (f64, f64)) -> Point {
    Point {
        x: r.x + (p.0 + 0.5) / size.0 as f64 * r.width,
        y: r.y + (p.1 + 0.5) / size.1 as f64 * r.height,
    }
}

/// The place in pixels under a screen point, kept on the picture.
fn to_pixel(r: Rect, size: (usize, usize), p: Point) -> (f64, f64) {
    let at = |v: f64, from: f64, len: f64, n: usize| {
        ((v - from) / len * n as f64 - 0.5).clamp(0.0, (n - 1) as f64)
    };
    (
        at(p.x, r.x, r.width, size.0),
        at(p.y, r.y, r.height, size.1),
    )
}

impl Viewer {
    /// The matrix window and sheet a tree row shows.
    pub fn matrix_of(&self, row: usize) -> Option<(WindowId, usize)> {
        let Some(Window::Matrix(m)) = self.window(row) else {
            return None;
        };
        let sheet = self.sheet_for(row).min(m.sheets.len().saturating_sub(1));
        Some((m.id, sheet))
    }

    /// Whether the pane of this tree row shows a picture (not the grid of numbers).
    pub(crate) fn shows_picture(&self, row: usize) -> bool {
        matches!(self.window(row), Some(Window::Matrix(m))
            if !m.sheets.is_empty() && !self.images.picture.numbers.contains(&m.id))
    }

    pub(crate) fn draw_picture(&mut self, p: &mut Painter<'_>, v: &PaneView, row: usize) {
        let body = v.parts.body;
        let Some(on) = self.matrix_of(row) else {
            return;
        };
        let th = p.th;
        let Some((img, caption)) = self.picture_of(on) else {
            if let Some(shown) = self.stored_view(on) {
                let at = fit(body, shown.full.0, shown.full.1);
                p.items.push(Item::Image {
                    rect: at,
                    width: shown.width,
                    height: shown.height,
                    rgba: shown.rgba,
                });
                p.round(at, 0.0, None, Some(th.line));
                let title = format!("Stored picture, {} x {}", shown.full.0, shown.full.1);
                p.text(
                    at.x,
                    at.y - 12.0,
                    &title,
                    11.5,
                    false,
                    th.text,
                    HAlign::Left,
                );
                return;
            }
            let why = self.no_picture_text(on);
            let mut y = body.y + body.height / 2.0;
            for line in paint::wrap_width(&why, (body.width - 40.0).max(80.0), &|t| {
                p.text_width(t, 12.0, false)
            }) {
                let x = body.x + body.width / 2.0;
                p.text(x, y, &line, 12.0, false, th.muted, HAlign::Center);
                y += 17.0;
            }
            return;
        };
        // A preview of another size has other pixels: no line, box or drag on it.
        let other_size = self
            .source(on)
            .is_some_and(|s| (s.width, s.height) != (img.width, img.height));
        let look = self.images.picture.look;
        let key = crate::processview::hash((on, self.picture_key(), look.colour, look.clipped));
        let cache = &mut self.images.picture.pixels;
        if !cache.iter().any(|c| c.key == key) {
            // One picture per pane on screen, and no more than a few kept.
            if cache.len() >= 4 {
                cache.remove(0);
            }
            cache.push(pixels(&img, look, key));
        }
        let Some(px) = self.images.picture.pixels.iter().find(|c| c.key == key) else {
            return;
        };
        let at = fit(body, img.width, img.height);
        p.fill(at, th.well);
        p.items.push(Item::Image {
            rect: at,
            width: px.width,
            height: px.height,
            rgba: Arc::clone(&px.rgba),
        });
        p.round(at, 0.0, None, Some(th.line));
        // Round positions under and beside the picture, as many as fit.
        let size = (img.width, img.height);
        let along = |v: f64, ends: (f64, f64), n: usize| {
            if ends.1 == ends.0 {
                0.0
            } else {
                (v - ends.0) / (ends.1 - ends.0) * (n.max(2) - 1) as f64
            }
        };
        let under = at.y + at.height + 12.0;
        let span = img.x.1 - img.x.0;
        for count in [6, 4, 3, 2] {
            let ticks = round_values(img.x.0, img.x.1, count);
            let labels: Vec<String> = ticks.iter().map(|&v| label(v, span)).collect();
            let wide: f64 = labels
                .iter()
                .map(|l| p.text_width(l, 11.0, false) + 14.0)
                .sum();
            if wide > at.width + 40.0 && count > 2 {
                continue;
            }
            for (v, text) in ticks.iter().zip(&labels) {
                let c = along(*v, img.x, img.width);
                let x = to_screen(at, size, (c, 0.0)).x;
                p.text(x, under, text, 11.0, false, th.muted, HAlign::Center);
                p.line(
                    Point {
                        x,
                        y: at.y + at.height,
                    },
                    Point {
                        x,
                        y: at.y + at.height + 3.0,
                    },
                    stroke(th.muted, 1.0),
                );
            }
            break;
        }
        let count = ((at.height / 34.0) as usize).clamp(2, 6);
        let span = img.y.1 - img.y.0;
        for v in round_values(img.y.0, img.y.1, count) {
            let r = along(v, img.y, img.height);
            let y = to_screen(at, size, (0.0, r)).y;
            p.text(
                at.x - 7.0,
                y,
                &label(v, span),
                11.0,
                false,
                th.muted,
                HAlign::Right,
            );
            p.line(
                Point { x: at.x - 3.0, y },
                Point { x: at.x, y },
                stroke(th.muted, 1.0),
            );
        }
        // The scale of the colours.
        let bar = Rect {
            x: at.x + at.width + 12.0,
            y: at.y,
            width: BAR,
            height: at.height,
        };
        let steps = 64;
        for i in 0..steps {
            let c = shade(1.0 - (f64::from(i) + 0.5) / f64::from(steps), look.colour);
            let h = bar.height / f64::from(steps);
            p.fill(
                Rect {
                    y: bar.y + h * f64::from(i),
                    height: h + 0.5,
                    ..bar
                },
                rgb(c),
            );
        }
        p.round(bar, 0.0, None, Some(th.line));
        // Round values along the scale.
        let (lo, hi) = px.range;
        let x = bar.x + BAR + 3.0;
        let count = ((bar.height / 30.0) as usize).clamp(2, 6);
        for v in round_values(lo, hi, count) {
            let t = if hi > lo { (v - lo) / (hi - lo) } else { 0.0 };
            let y = bar.y + bar.height * (1.0 - t);
            p.line(
                Point { x: x - 3.0, y },
                Point { x, y },
                stroke(th.muted, 1.0),
            );
            let text = label(v, hi - lo);
            p.text(x + 3.0, y, &text, 11.0, false, th.muted, HAlign::Left);
        }
        let mut title = format!("{} x {} pixels", img.width, img.height);
        if let Some(c) = caption {
            // In a narrow pane the size goes, not the name of the operation.
            let both = format!("{c}. {title}");
            title = if p.text_width(&both, 11.5, false) <= body.x + body.width - at.x {
                both
            } else {
                c.to_string()
            };
        }
        p.text(
            at.x,
            at.y - 12.0,
            &title,
            11.5,
            false,
            th.text,
            HAlign::Left,
        );
        // The line or box, black under white so that it shows on any picture.
        if let Some(m) = self
            .images
            .picture
            .mark
            .filter(|m| m.on == on && !other_size)
        {
            let (a, b) = (to_screen(at, size, m.from), to_screen(at, size, m.to));
            for (color, width) in [
                (with_alpha(rgb([0, 0, 0]), 0.7), 3.5),
                (rgb([255, 255, 255]), 1.5),
            ] {
                match m.kind {
                    DragKind::Line => p.line(a, b, stroke(color, width)),
                    DragKind::Region => {
                        let r = m.region();
                        let edge = |c: usize, r: usize| {
                            to_screen(at, size, (c as f64 - 0.5, r as f64 - 0.5))
                        };
                        let a = edge(r.left, r.top);
                        let b = edge(r.right.min(size.0), r.bottom.min(size.1));
                        for (from, to) in [
                            ((a.x, a.y), (b.x, a.y)),
                            ((b.x, a.y), (b.x, b.y)),
                            ((b.x, b.y), (a.x, b.y)),
                            ((a.x, b.y), (a.x, a.y)),
                        ] {
                            p.line(
                                Point {
                                    x: from.0,
                                    y: from.1,
                                },
                                Point { x: to.0, y: to.1 },
                                stroke(color, width),
                            );
                        }
                    }
                }
            }
        }
        for o in self.picture_objects(on) {
            let c = to_screen(at, size, o);
            p.circle(c, 3.0, None, Some(stroke(th.accent, 1.5)));
        }
        if !other_size {
            self.images.picture.shown.push((at, on, size));
        }
    }

    /// A press on a picture starts a line or a box.
    /// Only the picture of the pane under the pointer counts: windows of the desk overlap.
    pub(crate) fn press_picture(&mut self, row: usize, pos: Point) -> bool {
        let Some(on) = self.matrix_of(row) else {
            return false;
        };
        let Some(&(at, on, size)) = self
            .images
            .picture
            .shown
            .iter()
            .find(|s| s.1 == on && crate::layout::contains(s.0, pos))
        else {
            return false;
        };
        let p = to_pixel(at, size, pos);
        self.images.picture.mark = Some(Mark {
            on,
            kind: self.images.picture.drag,
            from: p,
            to: p,
        });
        self.drag = Drag::Picture;
        true
    }

    pub(crate) fn drag_picture(&mut self, pos: Point) {
        let Some(m) = self.images.picture.mark.as_mut() else {
            return;
        };
        if let Some(&(at, _, size)) = self.images.picture.shown.iter().find(|s| s.1 == m.on) {
            m.to = to_pixel(at, size, pos);
        }
    }

    /// A press without a drag takes the mark away.
    pub(crate) fn finish_picture(&mut self) {
        if self.images.picture.mark.is_some_and(|m| m.from == m.to) {
            self.images.picture.mark = None;
        }
    }
}
