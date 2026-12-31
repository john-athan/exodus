//! A bounded player for enhanced metafiles (EMF): the records the corpus's embedded pictures
//! use, turned into a scene of paths, texts and bitmaps in the metafile's own device pixels.
//! Records it does not know are skipped and named. Every EMF+ stream in the corpus is "dual":
//! it carries the plain records as well, so only those are played.
//! Layout and proof: `docs/format/graph-objects.md`, "Embedded pictures".

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use exodus_scene::{
    Color, FontFamily, HAlign, Item, LineCap, LineJoin, PathCommand, Point, Rect, Scene, Shift,
    Stroke, TextRun, VAlign,
};

/// Ceilings: a metafile past one of them is refused, not cut.
const MAX_ITEMS: usize = 100_000;
const MAX_POINTS: usize = 1_000_000;
const MAX_STATES: usize = 256;
const MAX_OBJECTS: usize = 4096;

/// A metafile played: the picture and what of it was left out.
pub(crate) struct Played {
    pub scene: Scene,
    pub missed: Vec<String>,
}

/// Whether these bytes are an enhanced metafile: `EMR_HEADER` and ` EMF` at 40.
pub(crate) fn is_emf(b: &[u8]) -> bool {
    b.len() >= 88 && b[..4] == [1, 0, 0, 0] && &b[40..44] == b" EMF"
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o.checked_add(4)?)
        .and_then(|x| x.try_into().ok())
        .map(u32::from_le_bytes)
}

fn i32_at(b: &[u8], o: usize) -> Option<i32> {
    u32_at(b, o).map(|v| v as i32)
}

fn i16_at(b: &[u8], o: usize) -> Option<i16> {
    b.get(o..o.checked_add(2)?)
        .and_then(|x| x.try_into().ok())
        .map(i16::from_le_bytes)
}

fn f32_at(b: &[u8], o: usize) -> Option<f64> {
    u32_at(b, o).map(|v| f64::from(f32::from_bits(v)))
}

/// A COLORREF: red, green, blue, unused.
fn colour_at(b: &[u8], o: usize) -> Option<Color> {
    b.get(o..o.checked_add(3)?).map(|c| Color {
        r: c[0],
        g: c[1],
        b: c[2],
        a: 255,
    })
}

/// `[m11, m12, m21, m22, dx, dy]`: `x' = x m11 + y m21 + dx`, `y' = x m12 + y m22 + dy`.
type Matrix = [f64; 6];

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// First `a`, then `b`.
fn then(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

#[derive(Clone, Copy)]
struct Pen {
    /// In logical units; 0 is one device pixel.
    width: f64,
    style: u32,
    color: Color,
}

#[derive(Clone)]
struct Font {
    height: f64,
    escapement: f64,
    bold: bool,
    italic: bool,
    underline: bool,
    family: FontFamily,
}

#[derive(Clone)]
enum Object {
    Pen(Option<Pen>),
    Brush(Option<Color>),
    Font(Font),
}

#[derive(Clone)]
struct State {
    pen: Option<Pen>,
    brush: Option<Color>,
    font: Font,
    text_color: Color,
    bk_color: Color,
    align: u32,
    /// `ALTERNATE` (1) or `WINDING` (2): the scene fills one way, so it is only remembered.
    map_mode: u32,
    win_org: (f64, f64),
    win_ext: (f64, f64),
    vp_org: (f64, f64),
    vp_ext: (f64, f64),
    world: Matrix,
    position: (f64, f64),
    /// In output units.
    clip: Option<Rect>,
}

/// Where two rectangles overlap.
fn overlap(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Rect {
        width: ((a.x + a.width).min(b.x + b.width) - x).max(0.0),
        height: ((a.y + a.height).min(b.y + b.height) - y).max(0.0),
        x,
        y,
    }
}

/// The character the Symbol font draws at a code: Greek letters and the signs beside them.
fn symbol(u: u16) -> Option<char> {
    // A symbol font's codes may be given in the private area at 0xF000.
    let u = if u & 0xFF00 == 0xF000 { u & 0xFF } else { u };
    const UPPER: &str = "ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ";
    const LOWER: &str = "αβχδεφγηιϕκλμνοπθρστυϖωξψζ";
    let c = u8::try_from(u).ok()?;
    match c {
        b'A'..=b'Z' => UPPER.chars().nth(usize::from(c - b'A')),
        b'a'..=b'z' => LOWER.chars().nth(usize::from(c - b'a')),
        b'-' => Some('\u{2212}'),
        b' '..=b'@' | b'[' | b']' | b'{' | b'|' | b'}' if c != b'"' && c != b'$' => {
            Some(char::from(c))
        }
        0xA2 => Some('′'),
        0xA3 => Some('≤'),
        0xAE => Some('→'),
        0xB0 => Some('°'),
        0xB1 => Some('±'),
        0xB2 => Some('″'),
        0xB3 => Some('≥'),
        0xB4 => Some('×'),
        0xB7 => Some('•'),
        0xB8 => Some('÷'),
        0xD7 => Some('⋅'),
        _ => None,
    }
}

struct Player {
    state: State,
    saved: Vec<State>,
    objects: HashMap<u32, Object>,
    items: Vec<Item>,
    points: usize,
    /// The clip the open `PushClip` holds.
    open_clip: Option<Rect>,
    /// The path bracket being built, and the finished one.
    path: Option<Vec<PathCommand>>,
    done_path: Vec<PathCommand>,
    /// Device pixel of the frame's top-left corner.
    origin: (f64, f64),
    /// Device pixels per millimetre.
    per_mm: (f64, f64),
    missed: BTreeSet<String>,
    pixels: u64,
}

impl Player {
    /// Logical to output units.
    fn matrix(&self) -> Matrix {
        let s = &self.state;
        let (sx, sy) = match s.map_mode {
            // Isotropic and anisotropic take the extents; the fixed modes are millimetres and
            // inches with y up.
            7 | 8 => {
                let sx = s.vp_ext.0 / s.win_ext.0;
                let sy = s.vp_ext.1 / s.win_ext.1;
                if s.map_mode == 7 {
                    let m = sx.abs().min(sy.abs());
                    (m.copysign(sx), m.copysign(sy))
                } else {
                    (sx, sy)
                }
            }
            2..=6 => {
                let mm = match s.map_mode {
                    2 => 0.1,
                    3 => 0.01,
                    4 => 0.254,
                    5 => 0.0254,
                    _ => 25.4 / 1440.0,
                };
                (mm * self.per_mm.0, -mm * self.per_mm.1)
            }
            _ => (1.0, 1.0),
        };
        let page = [
            sx,
            0.0,
            0.0,
            sy,
            s.vp_org.0 - s.win_org.0 * sx - self.origin.0,
            s.vp_org.1 - s.win_org.1 * sy - self.origin.1,
        ];
        then(s.world, page)
    }

    fn at(&self, p: (f64, f64)) -> Point {
        let m = self.matrix();
        Point {
            x: p.0 * m[0] + p.1 * m[2] + m[4],
            y: p.0 * m[1] + p.1 * m[3] + m[5],
        }
    }

    /// The length one logical unit has in output units.
    fn unit(&self) -> f64 {
        let m = self.matrix();
        (m[0] * m[3] - m[1] * m[2]).abs().sqrt()
    }

    fn push(&mut self, item: Item) -> Result<(), String> {
        if self.open_clip != self.state.clip {
            if self.open_clip.is_some() {
                self.items.push(Item::PopClip);
            }
            if let Some(r) = self.state.clip {
                self.items.push(Item::PushClip(r));
            }
            self.open_clip = self.state.clip;
        }
        if self.items.len() >= MAX_ITEMS {
            return Err("it draws too much".into());
        }
        self.items.push(item);
        Ok(())
    }

    fn stroke(&self) -> Option<Stroke> {
        let pen = self.state.pen?;
        let width = if pen.width > 0.0 {
            (pen.width * self.unit()).max(1.0)
        } else {
            1.0
        };
        // `PS_GEOMETRIC` pens carry caps and joins; cosmetic ones are round.
        let dash = match pen.style & 0x0F {
            1 => vec![18.0, 6.0],
            2 => vec![3.0, 3.0],
            3 => vec![9.0, 6.0, 3.0, 6.0],
            4 => vec![9.0, 3.0, 3.0, 3.0, 3.0, 3.0],
            _ => Vec::new(),
        };
        let unit = if pen.style & 0x1_0000 != 0 {
            width
        } else {
            1.0
        };
        Some(Stroke {
            color: pen.color,
            width,
            dash: dash.into_iter().map(|d| d * unit / 3.0).collect(),
            cap: match pen.style & 0x0F00 {
                0x100 => LineCap::Square,
                0x200 => LineCap::Butt,
                _ => LineCap::Round,
            },
            join: match pen.style & 0xF000 {
                0x1000 => LineJoin::Bevel,
                0x2000 => LineJoin::Miter,
                _ => LineJoin::Round,
            },
        })
    }

    /// Draws a finished figure, or adds it to the path bracket that is open.
    fn figure(
        &mut self,
        commands: Vec<PathCommand>,
        stroke: bool,
        fill: bool,
    ) -> Result<(), String> {
        self.points = self.points.saturating_add(commands.len());
        if self.points > MAX_POINTS {
            return Err("it draws too much".into());
        }
        if let Some(path) = &mut self.path {
            path.extend(commands);
            return Ok(());
        }
        let stroke = if stroke { self.stroke() } else { None };
        let fill = if fill { self.state.brush } else { None };
        if commands.is_empty() || (stroke.is_none() && fill.is_none()) {
            return Ok(());
        }
        self.push(Item::Path {
            commands,
            stroke,
            fill,
        })
    }

    /// `n` points at `o`, 16 or 32 bits each, bounded by the record.
    fn read_points(b: &[u8], o: usize, n: u32, wide: bool) -> Option<Vec<(f64, f64)>> {
        let size = if wide { 8 } else { 4 };
        let n = n as usize;
        if n > b.len().saturating_sub(o) / size {
            return None;
        }
        (0..n)
            .map(|i| {
                let at = o + i * size;
                Some(if wide {
                    (f64::from(i32_at(b, at)?), f64::from(i32_at(b, at + 4)?))
                } else {
                    (f64::from(i16_at(b, at)?), f64::from(i16_at(b, at + 2)?))
                })
            })
            .collect()
    }

    /// Polygons (`close`), polylines and beziers; `from` starts at the current position.
    fn poly(
        &mut self,
        points: &[(f64, f64)],
        close: bool,
        bezier: bool,
        from: bool,
    ) -> Result<(), String> {
        if points.is_empty() {
            return Ok(());
        }
        let mut c = Vec::with_capacity(points.len() + 2);
        let mut rest = points;
        if from {
            // Inside a path bracket a `…To` record continues the open figure.
            let open = self
                .path
                .as_ref()
                .is_some_and(|p| !matches!(p.last(), None | Some(PathCommand::Close)));
            if !open {
                c.push(PathCommand::MoveTo(self.at(self.state.position)));
            }
        } else {
            c.push(PathCommand::MoveTo(self.at(points[0])));
            rest = &points[1..];
        }
        if bezier {
            for t in rest.as_chunks::<3>().0 {
                c.push(PathCommand::CubicTo(
                    self.at(t[0]),
                    self.at(t[1]),
                    self.at(t[2]),
                ));
            }
        } else {
            c.extend(rest.iter().map(|&p| PathCommand::LineTo(self.at(p))));
        }
        if close {
            c.push(PathCommand::Close);
        }
        if from {
            self.state.position = points[points.len() - 1];
        }
        self.figure(c, true, close)
    }

    /// The rectangle of four logical coordinates, as a closed figure.
    fn rectangle(&self, l: f64, t: f64, r: f64, b: f64) -> Vec<PathCommand> {
        vec![
            PathCommand::MoveTo(self.at((l, t))),
            PathCommand::LineTo(self.at((r, t))),
            PathCommand::LineTo(self.at((r, b))),
            PathCommand::LineTo(self.at((l, b))),
            PathCommand::Close,
        ]
    }

    fn ellipse(&self, l: f64, t: f64, r: f64, b: f64) -> Vec<PathCommand> {
        let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
        let k = 0.552_284_75;
        let p = |x: f64, y: f64| self.at((cx + rx * x, cy + ry * y));
        vec![
            PathCommand::MoveTo(p(1.0, 0.0)),
            PathCommand::CubicTo(p(1.0, k), p(k, 1.0), p(0.0, 1.0)),
            PathCommand::CubicTo(p(-k, 1.0), p(-1.0, k), p(-1.0, 0.0)),
            PathCommand::CubicTo(p(-1.0, -k), p(-k, -1.0), p(0.0, -1.0)),
            PathCommand::CubicTo(p(k, -1.0), p(1.0, -k), p(1.0, 0.0)),
            PathCommand::Close,
        ]
    }

    /// The output rectangle of logical coordinates.
    fn area(&self, l: f64, t: f64, r: f64, b: f64) -> Rect {
        let (a, c) = (self.at((l, t)), self.at((r, b)));
        Rect {
            x: a.x.min(c.x),
            y: a.y.min(c.y),
            width: (c.x - a.x).abs(),
            height: (c.y - a.y).abs(),
        }
    }

    fn select(&mut self, handle: u32) {
        let black = Pen {
            width: 0.0,
            style: 0,
            color: Color::BLACK,
        };
        let grey = |v| Color {
            r: v,
            g: v,
            b: v,
            a: 255,
        };
        if handle & 0x8000_0000 != 0 {
            match handle & 0x7FFF_FFFF {
                0 => self.state.brush = Some(Color::WHITE),
                1 => self.state.brush = Some(grey(192)),
                2 => self.state.brush = Some(grey(128)),
                3 => self.state.brush = Some(grey(64)),
                4 => self.state.brush = Some(Color::BLACK),
                5 => self.state.brush = None,
                6 => {
                    self.state.pen = Some(Pen {
                        color: Color::WHITE,
                        ..black
                    });
                }
                7 => self.state.pen = Some(black),
                8 => self.state.pen = None,
                _ => {}
            }
            return;
        }
        match self.objects.get(&handle) {
            Some(Object::Pen(p)) => self.state.pen = *p,
            Some(Object::Brush(b)) => self.state.brush = *b,
            Some(Object::Font(f)) => self.state.font = f.clone(),
            None => {}
        }
    }

    fn create(&mut self, handle: u32, o: Object) {
        if self.objects.len() < MAX_OBJECTS || self.objects.contains_key(&handle) {
            self.objects.insert(handle, o);
        }
    }

    /// `EMR_EXTTEXTOUTW`: one string at its reference point. With the per-character advances
    /// the record carries, each word starts where Windows put it, whatever the font here is.
    fn text(&mut self, r: &[u8]) -> Result<(), String> {
        let bad = || "a text record is cut short".to_string();
        let origin = (
            f64::from(i32_at(r, 36).ok_or_else(bad)?),
            f64::from(i32_at(r, 40).ok_or_else(bad)?),
        );
        let n = u32_at(r, 44).ok_or_else(bad)? as usize;
        let start = u32_at(r, 48).ok_or_else(bad)? as usize;
        let options = u32_at(r, 52).ok_or_else(bad)?;
        // `ETO_OPAQUE` paints its rectangle with the background colour first.
        if options & 2 != 0 {
            let [l, t, rr, b] = [56, 60, 64, 68].map(|o| f64::from(i32_at(r, o).unwrap_or(0)));
            let commands = self.rectangle(l, t, rr, b);
            let fill = self.state.bk_color;
            if rr > l && b > t {
                self.push(Item::Path {
                    commands,
                    stroke: None,
                    fill: Some(fill),
                })?;
            }
        }
        if options & 0x10 != 0 {
            if n > 0 {
                self.missed.insert("text stored as glyph numbers".into());
            }
            return Ok(());
        }
        let mut units: Vec<u16> = r
            .get(start..start.saturating_add(n.saturating_mul(2)))
            .ok_or_else(bad)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        if units.is_empty() {
            return Ok(());
        }
        if self.state.font.family == FontFamily::Symbol {
            for u in &mut units {
                match symbol(*u).and_then(|c| u16::try_from(u32::from(c)).ok()) {
                    Some(c) => *u = c,
                    None => {
                        self.missed.insert("some signs of the Symbol font".into());
                    }
                }
            }
        }
        let step = if options & 0x2000 != 0 { 2 } else { 1 };
        let dx_at = u32_at(r, 72).unwrap_or(0) as usize;
        let advances: Option<Vec<f64>> = (dx_at > 0)
            .then(|| {
                (0..units.len())
                    .map(|i| u32_at(r, dx_at + 4 * i * step).map(|v| f64::from(v as i32)))
                    .collect()
            })
            .flatten();
        let font = self.state.font.clone();
        let origin = if self.state.align & 1 != 0 {
            self.state.position
        } else {
            origin
        };
        // A positive height is the cell's, a negative one the em's.
        let em = if font.height < 0.0 {
            -font.height
        } else if font.height > 0.0 {
            font.height * 0.87
        } else {
            16.0
        };
        let size = em * self.unit();
        if !size.is_finite() || size <= 0.0 {
            return Ok(());
        }
        let color = self.state.text_color;
        let run = |text: String| TextRun {
            text,
            family: font.family,
            size,
            bold: font.bold,
            italic: font.italic,
            underline: font.underline,
            shift: Shift::None,
            color,
        };
        let v = match self.state.align & 24 {
            24 => VAlign::Baseline,
            8 => VAlign::Bottom,
            _ => VAlign::Top,
        };
        let h = match self.state.align & 6 {
            6 => HAlign::Center,
            2 => HAlign::Right,
            _ => HAlign::Left,
        };
        let rotation = font.escapement / 10.0;
        let anchor = self.at(origin);
        let decoded = |u: &[u16]| {
            char::decode_utf16(u.iter().copied())
                .map(|c| c.unwrap_or('\u{FFFD}'))
                .filter(|c| !c.is_control())
                .collect::<String>()
        };
        let Some(advances) = advances else {
            return self.push(Item::Text {
                at: anchor,
                runs: vec![run(decoded(&units))],
                h,
                v,
                rotation,
            });
        };
        let unit = self.unit();
        let total: f64 = advances.iter().sum::<f64>() * unit;
        let mut along = match h {
            HAlign::Left => 0.0,
            HAlign::Center => -total / 2.0,
            HAlign::Right => -total,
        };
        let (sin, cos) = rotation.to_radians().sin_cos();
        let mut i = 0;
        while i < units.len() {
            // A word and the spaces after it: each word is placed on its own.
            let mut end = i;
            while end < units.len() && units[end] != u16::from(b' ') {
                end += 1;
            }
            while end < units.len() && units[end] == u16::from(b' ') {
                end += 1;
            }
            let word = decoded(&units[i..end]).trim_end().to_string();
            if !word.is_empty() {
                let at = Point {
                    x: anchor.x + along * cos,
                    y: anchor.y - along * sin,
                };
                self.push(Item::Text {
                    at,
                    runs: vec![run(word)],
                    h: HAlign::Left,
                    v,
                    rotation,
                })?;
            }
            along += advances[i..end].iter().sum::<f64>() * unit;
            i = end;
        }
        Ok(())
    }

    /// A bitmap record: `dest` in logical units, the DIB's header and bits at the offsets the
    /// record gives, `src` the part of it to show.
    #[allow(clippy::too_many_arguments)]
    fn bitmap(
        &mut self,
        r: &[u8],
        dest: [f64; 4],
        src: Option<[i64; 4]>,
        header: (usize, usize),
        bits: (usize, usize),
        rop: u32,
    ) -> Result<(), String> {
        let [x, y, w, h] = dest;
        if header.1 == 0 {
            // No source: a pattern or a plain colour painted over the rectangle.
            let fill = match rop {
                0x00F0_0021 => self.state.brush,
                0x0000_0042 => Some(Color::BLACK),
                0x00FF_0062 => Some(Color::WHITE),
                _ => None,
            };
            if let Some(fill) = fill {
                let commands = self.rectangle(x, y, x + w, y + h);
                self.push(Item::Path {
                    commands,
                    stroke: None,
                    fill: Some(fill),
                })?;
            }
            return Ok(());
        }
        // Windows draws a picture with a clear ground as a mask and the picture over it:
        // `SRCPAINT` whitens where its source is white, `SRCAND` then leaves the ground where
        // its source is white. Over a white ground that is a copy that lets white through.
        const COPY: u32 = 0x00CC_0020;
        const AND: u32 = 0x0088_00C6;
        const PAINT: u32 = 0x00EE_0086;
        if !matches!(rop, COPY | AND | PAINT) {
            self.missed
                .insert(format!("a bitmap combined by raster operation {rop:#x}"));
            return Ok(());
        }
        let part = |(at, len): (usize, usize)| r.get(at..at.checked_add(len)?);
        let (Some(head), Some(data)) = (part(header), part(bits)) else {
            return Err("a bitmap record is cut short".into());
        };
        let mut dib = head.to_vec();
        dib.extend_from_slice(data);
        let img = match crate::layout::dib(&dib) {
            Ok(img) => img,
            Err(why) => {
                self.missed.insert(format!("a bitmap ({why})"));
                return Ok(());
            }
        };
        let (mut iw, mut ih, mut rgba) = (img.width, img.height, img.rgba);
        if rop != COPY {
            for p in rgba.as_chunks_mut::<4>().0 {
                let white = p[..3] == [255; 3];
                if white == (rop == AND) {
                    p[3] = 0;
                }
            }
        }
        if let Some([sx, sy, sw, sh]) = src {
            let whole = sx == 0 && sy == 0 && sw == i64::from(iw) && sh == i64::from(ih);
            if !whole
                && sx >= 0
                && sy >= 0
                && sw > 0
                && sh > 0
                && sx + sw <= i64::from(iw)
                && sy + sh <= i64::from(ih)
            {
                let mut out = Vec::with_capacity((sw * sh * 4) as usize);
                for row in sy..sy + sh {
                    let at = ((row * i64::from(iw) + sx) * 4) as usize;
                    out.extend_from_slice(&rgba[at..at + (sw * 4) as usize]);
                }
                (iw, ih, rgba) = (sw as u32, sh as u32, out);
            }
        }
        let img = crate::png::reduce(
            crate::png::Image {
                width: iw,
                height: ih,
                rgba,
            },
            crate::png::KEEP_PIXELS,
        );
        self.pixels += u64::from(img.width) * u64::from(img.height);
        if self.pixels > 2 * crate::png::KEEP_PIXELS {
            return Err("its bitmaps hold too many pixels".into());
        }
        let rect = self.area(x, y, x + w, y + h);
        self.push(Item::Image {
            rect,
            width: img.width,
            height: img.height,
            rgba: Arc::new(img.rgba),
        })
    }

    fn record(&mut self, kind: u32, r: &[u8]) -> Result<(), String> {
        let u = |o: usize| u32_at(r, o).unwrap_or(0);
        let i = |o: usize| f64::from(i32_at(r, o).unwrap_or(0));
        let bad = || format!("record {kind} is cut short");
        match kind {
            // Header, EOF, palettes, brush origin, mapper flags, stretch and drawing modes,
            // background and polygon fill modes, mitre limit, colour management, comments
            // (EMF+ among them), layout: nothing drawn here depends on them.
            1 | 13 | 14 | 16 | 18 | 19 | 20 | 21 | 23 | 28 | 48..=52 | 58 | 70 | 98 | 115 => {}
            9 => self.state.win_ext = (i(8), i(12)),
            10 => self.state.win_org = (i(8), i(12)),
            11 => self.state.vp_ext = (i(8), i(12)),
            12 => self.state.vp_org = (i(8), i(12)),
            17 => self.state.map_mode = u(8),
            22 => self.state.align = u(8),
            24 => self.state.text_color = colour_at(r, 8).ok_or_else(bad)?,
            25 => self.state.bk_color = colour_at(r, 8).ok_or_else(bad)?,
            27 => {
                self.state.position = (i(8), i(12));
                let at = self.at(self.state.position);
                if let Some(path) = &mut self.path {
                    path.push(PathCommand::MoveTo(at));
                }
            }
            30 => {
                let to = self.area(i(8), i(12), i(16), i(20));
                self.state.clip = Some(self.state.clip.map_or(to, |c| overlap(c, to)));
            }
            33 => {
                if self.saved.len() >= MAX_STATES {
                    return Err("it saves too many states".into());
                }
                self.saved.push(self.state.clone());
            }
            34 => {
                // -1 is the last saved; a positive number is that save's place.
                let n = i32_at(r, 8).ok_or_else(bad)?;
                let keep = if n < 0 {
                    self.saved.len().checked_sub(n.unsigned_abs() as usize)
                } else {
                    (n as usize).checked_sub(1)
                };
                if let Some(k) = keep.filter(|&k| k < self.saved.len()) {
                    self.saved.truncate(k + 1);
                    if let Some(s) = self.saved.pop() {
                        self.state = s;
                    }
                }
            }
            35 | 36 => {
                let mut m = [0.0; 6];
                for (k, v) in m.iter_mut().enumerate() {
                    *v = f32_at(r, 8 + 4 * k)
                        .filter(|v| v.is_finite())
                        .ok_or_else(bad)?;
                }
                self.state.world = match (kind, u(32)) {
                    (35, _) | (_, 4) => m,
                    (_, 1) => IDENTITY,
                    (_, 2) => then(m, self.state.world),
                    _ => then(self.state.world, m),
                };
            }
            37 => self.select(u(8)),
            38 => {
                let style = u(12);
                let pen = (style & 0x0F != 5).then(|| Pen {
                    width: i(16),
                    style,
                    color: colour_at(r, 24).unwrap_or(Color::BLACK),
                });
                self.create(u(8), Object::Pen(pen));
            }
            95 => {
                let style = u(28);
                // A brush style of 1 is the null brush: nothing is stroked.
                let pen = (style & 0x0F != 5 && u(36) != 1).then(|| Pen {
                    width: f64::from(u(32)),
                    style,
                    color: colour_at(r, 40).unwrap_or(Color::BLACK),
                });
                self.create(u(8), Object::Pen(pen));
            }
            39 => {
                let brush = (u(12) != 1).then(|| colour_at(r, 16).unwrap_or(Color::BLACK));
                if u(12) > 1 {
                    self.missed.insert("hatched or patterned brushes".into());
                }
                self.create(u(8), Object::Brush(brush));
            }
            40 => {
                self.objects.remove(&u(8));
            }
            42 => {
                let c = self.ellipse(i(8), i(12), i(16), i(20));
                self.figure(c, true, true)?;
            }
            43 => {
                let c = self.rectangle(i(8), i(12), i(16), i(20));
                self.figure(c, true, true)?;
            }
            // Poly records: bounds, count, points; 32-bit below 80, 16-bit from 85.
            2..=6 | 85..=89 => {
                let wide = kind < 80;
                let which = if wide { kind } else { kind - 83 };
                let points = Self::read_points(r, 28, u(24), wide).ok_or_else(bad)?;
                match which {
                    2 => self.poly(&points, false, true, false)?,
                    3 => self.poly(&points, true, false, false)?,
                    4 => self.poly(&points, false, false, false)?,
                    5 => self.poly(&points, false, true, true)?,
                    _ => self.poly(&points, false, false, true)?,
                }
            }
            7 | 8 | 90 | 91 => {
                let wide = kind < 80;
                let n = u(24) as usize;
                let close = matches!(kind, 8 | 91);
                if n > r.len() / 4 {
                    return Err(bad());
                }
                let mut at = 32 + 4 * n;
                let mut commands = Vec::new();
                for k in 0..n {
                    let count = u(32 + 4 * k);
                    let points = Self::read_points(r, at, count, wide).ok_or_else(bad)?;
                    at += points.len() * if wide { 8 } else { 4 };
                    for (j, &p) in points.iter().enumerate() {
                        let p = self.at(p);
                        commands.push(if j == 0 {
                            PathCommand::MoveTo(p)
                        } else {
                            PathCommand::LineTo(p)
                        });
                    }
                    if close && !points.is_empty() {
                        commands.push(PathCommand::Close);
                    }
                }
                self.figure(commands, true, close)?;
            }
            54 => {
                let to = (i(8), i(12));
                self.poly(&[to], false, false, true)?;
            }
            59 => self.path = Some(Vec::new()),
            60 => self.done_path = self.path.take().unwrap_or_default(),
            61 => {
                if let Some(p) = &mut self.path {
                    p.push(PathCommand::Close);
                }
            }
            62..=64 => {
                let commands = std::mem::take(&mut self.done_path);
                self.figure(commands, kind != 62, kind != 64)?;
            }
            68 => {
                self.path = None;
                self.done_path.clear();
            }
            75 => {
                // `RGN_COPY` without a region resets the clip.
                if u(8) == 0 && u(12) == 5 {
                    self.state.clip = None;
                } else if (u(8) >= 32 && u(24) == 1) && matches!(u(12), 1 | 5) {
                    // A region of one rectangle (its bounds, at 32), in device pixels; mode 1
                    // intersects it with the clip, mode 5 replaces the clip.
                    let [l, t, rr, b] = [32, 36, 40, 44].map(i);
                    let new = Rect {
                        x: l - self.origin.0,
                        y: t - self.origin.1,
                        width: (rr - l).max(0.0),
                        height: (b - t).max(0.0),
                    };
                    self.state.clip = Some(match self.state.clip {
                        Some(old) if u(12) == 1 => overlap(old, new),
                        _ => new,
                    });
                } else {
                    self.missed.insert("a clip region".into());
                }
            }
            76 | 77 | 114 => {
                let dest = [i(24), i(28), i(32), i(36)];
                let src = (kind != 76).then(|| [i(44), i(48), i(100), i(104)].map(|v| v as i64));
                let rop = if kind == 114 { 0x00CC_0020 } else { u(40) };
                self.bitmap(
                    r,
                    dest,
                    src,
                    (u(84) as usize, u(88) as usize),
                    (u(92) as usize, u(96) as usize),
                    rop,
                )?;
            }
            81 => {
                let dest = [i(24), i(28), i(72), i(76)];
                let src = [i(32), i(36), i(40), i(44)].map(|v| v as i64);
                self.bitmap(
                    r,
                    dest,
                    Some(src),
                    (u(48) as usize, u(52) as usize),
                    (u(56) as usize, u(60) as usize),
                    u(68),
                )?;
            }
            82 => {
                let height = f64::from(i32_at(r, 12).ok_or_else(bad)?);
                let face: Vec<u16> = r
                    .get(40..104)
                    .ok_or_else(bad)?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .take_while(|&c| c != 0)
                    .collect();
                let face = String::from_utf16_lossy(&face).to_ascii_lowercase();
                let family = if face == "symbol" {
                    FontFamily::Symbol
                } else if ["times", "roman", "cambria", "georgia", "serif"]
                    .iter()
                    .any(|n| face.contains(n) && !face.contains("sans"))
                {
                    FontFamily::Serif
                } else if face.contains("courier") || face.contains("consol") {
                    FontFamily::Mono
                } else {
                    FontFamily::Sans
                };
                let flag = |o: usize| r.get(o).is_some_and(|&b| b != 0);
                let font = Font {
                    height,
                    escapement: i(20),
                    bold: i32_at(r, 28).is_some_and(|w| w >= 600),
                    italic: flag(32),
                    underline: flag(33),
                    family,
                };
                self.create(u(8), Object::Font(font));
            }
            84 => self.text(r)?,
            other => {
                self.missed.insert(format!("metafile record {other}"));
            }
        }
        Ok(())
    }
}

/// Plays a metafile. The picture is its frame (`rclFrame`, what Windows stretches into the
/// place it is drawn at), in device pixels.
pub(crate) fn play(b: &[u8]) -> Result<Played, String> {
    if !is_emf(b) {
        return Err("it is not an enhanced metafile".into());
    }
    let i = |o: usize| f64::from(i32_at(b, o).unwrap_or(0));
    let (device, mm) = ((i(72), i(76)), (i(80), i(84)));
    if device.0 <= 0.0 || device.1 <= 0.0 || mm.0 <= 0.0 || mm.1 <= 0.0 {
        return Err("its header names no device size".into());
    }
    let per_mm = (device.0 / mm.0, device.1 / mm.1);
    let origin = (i(24) / 100.0 * per_mm.0, i(28) / 100.0 * per_mm.1);
    let size = (
        i(32) / 100.0 * per_mm.0 - origin.0,
        i(36) / 100.0 * per_mm.1 - origin.1,
    );
    if !(size.0 > 0.0 && size.1 > 0.0) {
        return Err("its frame is empty".into());
    }
    let mut p = Player {
        state: State {
            pen: Some(Pen {
                width: 0.0,
                style: 0,
                color: Color::BLACK,
            }),
            brush: Some(Color::WHITE),
            font: Font {
                height: 0.0,
                escapement: 0.0,
                bold: false,
                italic: false,
                underline: false,
                family: FontFamily::Sans,
            },
            text_color: Color::BLACK,
            bk_color: Color::WHITE,
            align: 0,
            map_mode: 1,
            win_org: (0.0, 0.0),
            win_ext: (1.0, 1.0),
            vp_org: (0.0, 0.0),
            vp_ext: (1.0, 1.0),
            world: IDENTITY,
            position: (0.0, 0.0),
            clip: None,
        },
        saved: Vec::new(),
        objects: HashMap::new(),
        items: Vec::new(),
        points: 0,
        open_clip: None,
        path: None,
        done_path: Vec::new(),
        origin,
        per_mm,
        missed: BTreeSet::new(),
        pixels: 0,
    };
    let mut at = 0usize;
    loop {
        let (Some(kind), Some(len)) = (u32_at(b, at), u32_at(b, at.saturating_add(4))) else {
            return Err("it ends before its last record".into());
        };
        let len = len as usize;
        let record = at
            .checked_add(len)
            .filter(|_| len >= 8 && len.is_multiple_of(4))
            .and_then(|end| b.get(at..end))
            .ok_or("a record's size does not fit")?;
        if kind == 14 {
            break;
        }
        p.record(kind, record)?;
        at += len;
    }
    if p.open_clip.is_some() {
        p.items.push(Item::PopClip);
    }
    if p.items.is_empty() {
        return Err("nothing of it is drawn".into());
    }
    Ok(Played {
        scene: Scene {
            width: size.0,
            height: size.1,
            background: None,
            items: p.items,
        },
        missed: p.missed.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: u32, words: &[i32]) -> Vec<u8> {
        let mut r = kind.to_le_bytes().to_vec();
        r.extend((8 + 4 * words.len() as u32).to_le_bytes());
        words.iter().for_each(|w| r.extend(w.to_le_bytes()));
        r
    }

    fn file(records: &[Vec<u8>]) -> Vec<u8> {
        let mut h = [0i32; 20];
        // Frame 0..100 x 0..50 hundredths of a mm on a device of 10 pixels per mm.
        (h[6], h[7]) = (1000, 500);
        h[8] = i32::from_le_bytes(*b" EMF");
        (h[16], h[17], h[18], h[19]) = (1000, 1000, 100, 100);
        let mut b = record(1, &h);
        records.iter().for_each(|r| b.extend(r));
        b.extend(record(14, &[0, 0, 0]));
        b
    }

    #[test]
    fn a_rectangle_is_placed_in_the_frame() {
        let played = play(&file(&[record(43, &[10, 5, 90, 45]), record(999, &[0])])).unwrap();
        assert_eq!((played.scene.width, played.scene.height), (100.0, 50.0));
        assert_eq!(played.missed, ["metafile record 999"]);
        let Item::Path { commands, .. } = &played.scene.items[0] else {
            panic!("{:?}", played.scene.items);
        };
        assert_eq!(commands[0], PathCommand::MoveTo(Point { x: 10.0, y: 5.0 }));
    }

    #[test]
    fn hostile_sizes_and_counts_are_errors() {
        // A record that says it is longer than the file, and counts past their records.
        let mut b = file(&[record(43, &[0, 0, 1, 1])]);
        b[92..96].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(play(&b).is_err());
        assert!(play(&file(&[record(87, &[0, 0, 0, 0, -1])])).is_err());
        assert!(play(&file(&[record(91, &[0, 0, 0, 0, -1, -1])])).is_err());
        assert!(play(&file(&[])).is_err());
        assert!(play(&[1, 0, 0, 0]).is_err());
        // Every truncation is refused or played, never a panic.
        let whole = file(&[record(82, &[1; 30]), record(84, &[2; 20])]);
        for n in 0..whole.len() {
            let _ = play(&whole[..n]);
        }
        let _ = play(&whole);
    }
}
